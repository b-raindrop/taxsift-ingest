//! SQLite 캐시: 저장소, 원천 간격 예약, 클라이언트 통합. 가짜 전송·시계·대기만 쓰고 네트워크와 실제 대기가 없다.

mod support;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use rusqlite::Connection;
use serde_json::json;
use support::{FakeClock, FakeTransport, RecordingSleeper, response, sample};
use taxsift_ingest_core::cache::{
    CACHE_APPLICATION_ID, CACHE_FILE_NAME, CacheOptions, CacheStore, ClientCache, StoreHandle,
    ThrottleTransport, cache_key, canonical_json, clear, recover,
};
use taxsift_ingest_core::diagnostics::{CacheState, Diagnostics};
use taxsift_ingest_core::http::{Request, RunBudget, Transport, TransportError};
use taxsift_ingest_core::model::Source;
use taxsift_ingest_core::nts::{
    BASE_URL, Group, NtsClient, NtsType, RelatedPage, SearchRequest, Sort,
};
use taxsift_ingest_core::runtime::Sleeper;
use taxsift_ingest_core::{Error, FormatReason};

const T0: i64 = 1_800_000_000_000;
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

fn options() -> CacheOptions {
    CacheOptions {
        busy_timeout: Duration::ZERO,
        ..CacheOptions::default()
    }
}

struct Env {
    dir: tempfile::TempDir,
    clock: FakeClock,
    diagnostics: Rc<Diagnostics>,
}

impl Env {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            clock: FakeClock::at(T0),
            diagnostics: Rc::new(Diagnostics::new()),
        }
    }

    fn path(&self) -> PathBuf {
        self.dir.path().join(CACHE_FILE_NAME)
    }

    /// 새 실행처럼 진단을 비우고 같은 파일을 연다.
    fn next_run(&mut self) {
        self.diagnostics = Rc::new(Diagnostics::new());
    }

    fn handle(&self) -> Rc<StoreHandle> {
        Rc::new(StoreHandle::new(
            Some(self.path()),
            options(),
            Rc::new(self.clock.clone()),
            Rc::clone(&self.diagnostics),
        ))
    }

    fn cache(&self, bypass: bool) -> Rc<ClientCache> {
        Rc::new(ClientCache::new(
            self.handle(),
            Rc::new(self.clock.clone()),
            Rc::clone(&self.diagnostics),
            bypass,
        ))
    }

    fn state(&self) -> CacheState {
        self.diagnostics.snapshot().cache
    }
}

fn budget(env: &Env) -> Rc<RunBudget> {
    Rc::new(RunBudget::standard(Rc::new(env.clock.clone())))
}

fn store(env: &Env) -> CacheStore {
    CacheStore::open(&env.path(), &options(), &env.clock).unwrap()
}

/// 이 캐시가 만든 파일을 망가뜨린다. 헤더(첫 쪽)는 멀쩡해서 우리 파일임은 알아보지만, 데이터 쪽이 깨져
/// 점검(`quick_check`)에 걸린다. 망가뜨린 뒤의 파일 바이트를 돌려준다.
fn corrupt_our_cache(env: &Env) -> Vec<u8> {
    {
        let store = store(env);
        for i in 0..200 {
            store
                .put(&format!("key-{i}"), &[b'x'; 2000], None, T0, HOUR)
                .unwrap();
        }
    }
    let mut bytes = std::fs::read(env.path()).unwrap();
    assert!(bytes.len() > 20_000, "{}", bytes.len());
    for byte in bytes.iter_mut().skip(8192).take(8192) {
        *byte = 0xFF;
    }
    // WAL에 남은 내용이 덮어쓰지 않도록 본 파일에 모두 반영된 상태에서 시험한다.
    for suffix in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", env.path().display()));
    }
    std::fs::write(env.path(), &bytes).unwrap();
    bytes
}

/// `corrupt_our_cache`로 망가뜨린 그 파일인지(길이와 망가뜨린 쪽). 머리말의 변경 횟수는 SQLite가 열 때 바꿀 수 있어 보지 않는다.
fn assert_same_corrupt_file(actual: &[u8], corrupted: &[u8]) {
    assert_eq!(actual.len(), corrupted.len());
    assert_eq!(actual[8192..16384], corrupted[8192..16384]);
}

/// 다른 프로그램의 SQLite 파일(우리 표시 없음, 표 하나).
fn write_foreign_database(path: &Path, rows: usize) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch("CREATE TABLE theirs (x BLOB);").unwrap();
    for _ in 0..rows {
        conn.execute("INSERT INTO theirs VALUES (?1)", [vec![7_u8; 4096]])
            .unwrap();
    }
}

// ---------- 저장소 ----------

#[test]
fn put_then_get_returns_body_content_type_and_stored_time() {
    let env = Env::new();
    let store = store(&env);

    store
        .put("k", b"body", Some("application/json"), T0, HOUR)
        .unwrap();

    let entry = store.get("k", T0 + 1).unwrap().unwrap();
    assert_eq!(entry.body, b"body");
    assert_eq!(entry.content_type.as_deref(), Some("application/json"));
    assert_eq!(entry.stored_at_ms, T0);
}

#[test]
fn missing_key_is_a_miss() {
    let env = Env::new();
    assert_eq!(store(&env).get("nope", T0).unwrap(), None);
}

#[test]
fn entry_is_served_until_its_ttl_and_never_after() {
    let env = Env::new();
    let store = store(&env);
    store.put("k", b"v", None, T0, HOUR).unwrap();

    assert!(store.get("k", T0 + HOUR - 1).unwrap().is_some());
    assert!(
        store.get("k", T0 + HOUR).unwrap().is_none(),
        "만료 시각 정각에는 쓰지 않는다"
    );
    assert!(
        store.get("k", T0 + 30 * DAY).unwrap().is_none(),
        "낡은 값을 쓰지 않는다"
    );
}

#[test]
fn put_replaces_the_entry_for_the_same_key() {
    let env = Env::new();
    let store = store(&env);
    store.put("k", b"old", None, T0, HOUR).unwrap();
    store.put("k", b"new", None, T0 + 5, HOUR).unwrap();

    let entry = store.get("k", T0 + 6).unwrap().unwrap();
    assert_eq!(entry.body, b"new");
    assert_eq!(entry.stored_at_ms, T0 + 5);
}

#[test]
fn open_creates_missing_directories_and_uses_wal_mode() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a/b").join(CACHE_FILE_NAME);

    let _store = CacheStore::open(&path, &options(), &FakeClock::at(T0)).unwrap();

    let conn = Connection::open(&path).unwrap();
    let mode: String = conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
}

#[test]
fn state_persists_across_opens_of_the_same_file() {
    let env = Env::new();
    store(&env).put("k", b"v", None, T0, HOUR).unwrap();

    let again = store(&env);

    assert_eq!(again.get("k", T0 + 1).unwrap().unwrap().body, b"v");
}

#[test]
fn a_file_that_is_not_our_database_is_left_alone_and_the_cache_is_unavailable() {
    let env = Env::new();
    std::fs::write(env.path(), b"this is not a sqlite database at all").unwrap();

    // 우리가 만든 파일인지 알 수 없으면 옮기거나 지우지 않는다(다른 프로그램의 파일일 수 있다).
    assert!(CacheStore::open(&env.path(), &options(), &env.clock).is_err());

    assert_eq!(
        std::fs::read(env.path()).unwrap(),
        b"this is not a sqlite database at all"
    );
    assert!(corrupt_files(env.dir.path()).is_empty());
}

#[test]
fn our_database_that_fails_quick_check_is_moved_aside() {
    let env = Env::new();
    let corrupted = corrupt_our_cache(&env);

    let store = CacheStore::open(&env.path(), &options(), &env.clock).unwrap();

    let moved = env
        .dir
        .path()
        .join(format!("{CACHE_FILE_NAME}.corrupt-{T0}"));
    // 원본은 지우지 않고 옮겨 둔다.
    assert_same_corrupt_file(&std::fs::read(&moved).unwrap(), &corrupted);
    assert_eq!(store.get("key-0", T0 + 1).unwrap(), None);
}

#[test]
fn a_foreign_sqlite_database_is_never_modified() {
    let env = Env::new();
    write_foreign_database(&env.path(), 3);
    let before = std::fs::read(env.path()).unwrap();

    assert!(CacheStore::open(&env.path(), &options(), &env.clock).is_err());

    assert_eq!(std::fs::read(env.path()).unwrap(), before);
}

#[test]
fn a_foreign_sqlite_database_over_the_cap_is_not_deleted() {
    let env = Env::new();
    write_foreign_database(&env.path(), 40);
    let before = std::fs::read(env.path()).unwrap();
    let small = CacheOptions {
        cap_bytes: 64 * 1024,
        ..options()
    };
    assert!(before.len() as u64 > small.cap_bytes * 2);

    assert!(CacheStore::open(&env.path(), &small, &env.clock).is_err());

    assert_eq!(std::fs::read(env.path()).unwrap(), before);
}

#[test]
fn unopenable_path_is_an_error_not_a_panic() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("plain-file");
    std::fs::write(&file, b"x").unwrap();
    // 파일 밑에는 디렉터리를 만들 수 없다.
    let result = CacheStore::open(&file.join(CACHE_FILE_NAME), &options(), &FakeClock::at(T0));
    assert!(result.is_err());
}

#[test]
fn write_lock_held_elsewhere_makes_put_fail_fast_but_reads_still_work() {
    let env = Env::new();
    let store = store(&env);
    store.put("k", b"v", None, T0, HOUR).unwrap();
    let blocker = Connection::open(env.path()).unwrap();
    blocker.execute_batch("BEGIN IMMEDIATE").unwrap();

    assert!(store.put("k2", b"v", None, T0, HOUR).is_err());
    assert_eq!(store.get("k", T0 + 1).unwrap().unwrap().body, b"v");
}

// ---------- 간격 ----------

/// 원천별 간격 파일(캐시 폴더 안). 다른 프로세스가 적어 둔 다음 허용 시각을 흉내 낼 때 쓴다.
fn throttle_file(env: &Env, source: Source) -> PathBuf {
    env.dir
        .path()
        .join(format!("throttle-{}.lock", source.as_str()))
}

fn set_next_allowed(env: &Env, source: Source, ms: i64) {
    std::fs::write(throttle_file(env, source), ms.to_string()).unwrap();
}

fn next_allowed(env: &Env, source: Source) -> i64 {
    std::fs::read_to_string(throttle_file(env, source))
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

fn throttled(
    env: &Env,
    fake: FakeTransport,
    source: Source,
    interval: Duration,
    sleeper: &RecordingSleeper,
) -> ThrottleTransport<FakeTransport> {
    ThrottleTransport::new(
        fake,
        source,
        interval,
        env.handle(),
        Rc::new(env.clock.clone()),
        Rc::new(sleeper.clone()),
        Rc::clone(&env.diagnostics),
        budget(env),
    )
}

fn get_request() -> Request {
    Request::get("https://example.test/x")
}

fn ok() -> Result<taxsift_ingest_core::http::Response, TransportError> {
    Ok(response(200, Some("application/json"), "{}"))
}

#[test]
fn two_processes_sharing_the_file_sleep_the_source_interval_between_requests() {
    let env = Env::new();
    let sleeper = RecordingSleeper::new(&env.clock);
    let a = throttled(
        &env,
        FakeTransport::new(vec![ok(), ok()]),
        Source::Law,
        Duration::from_secs(2),
        &sleeper,
    );
    let b = throttled(
        &env,
        FakeTransport::new(vec![ok()]),
        Source::Law,
        Duration::from_secs(2),
        &sleeper,
    );

    a.send(&get_request()).unwrap();
    assert!(sleeper.millis().is_empty(), "첫 요청은 기다리지 않는다");
    b.send(&get_request()).unwrap();
    assert_eq!(sleeper.millis(), vec![2000], "다른 프로세스의 요청 뒤 2초");
    a.send(&get_request()).unwrap();
    assert_eq!(sleeper.millis(), vec![2000, 2000]);
}

#[test]
fn nts_requests_are_spaced_three_seconds_and_law_two() {
    let env = Env::new();
    let nts_sleeper = RecordingSleeper::new(&env.clock);
    let nts = throttled(
        &env,
        FakeTransport::new(vec![ok(), ok()]),
        Source::Nts,
        Duration::from_secs(3),
        &nts_sleeper,
    );
    nts.send(&get_request()).unwrap();
    nts.send(&get_request()).unwrap();
    assert_eq!(nts_sleeper.millis(), vec![3000]);
}

#[test]
fn no_sleep_when_the_interval_already_passed() {
    let env = Env::new();
    let sleeper = RecordingSleeper::new(&env.clock);
    let t = throttled(
        &env,
        FakeTransport::new(vec![ok(), ok()]),
        Source::Law,
        Duration::from_secs(2),
        &sleeper,
    );
    t.send(&get_request()).unwrap();
    env.clock.advance(5000);
    t.send(&get_request()).unwrap();
    assert!(sleeper.millis().is_empty());
}

#[test]
fn unavailable_store_falls_back_to_in_process_spacing() {
    let env = Env::new();
    let sleeper = RecordingSleeper::new(&env.clock);
    let handle = Rc::new(StoreHandle::new(
        None,
        options(),
        Rc::new(env.clock.clone()),
        Rc::clone(&env.diagnostics),
    ));
    let t = ThrottleTransport::new(
        FakeTransport::new(vec![ok(), ok(), ok()]),
        Source::Nts,
        Duration::from_secs(3),
        handle,
        Rc::new(env.clock.clone()),
        Rc::new(sleeper.clone()),
        Rc::clone(&env.diagnostics),
        budget(&env),
    );
    t.send(&get_request()).unwrap();
    t.send(&get_request()).unwrap();
    t.send(&get_request()).unwrap();
    assert_eq!(sleeper.millis(), vec![3000, 3000]);
}

#[test]
fn an_unusable_throttle_file_falls_back_to_in_process_spacing_and_is_reported_unavailable() {
    let env = Env::new();
    // 간격 파일 자리에 폴더가 있어 파일로 열 수 없다.
    std::fs::create_dir_all(throttle_file(&env, Source::Law)).unwrap();
    let sleeper = RecordingSleeper::new(&env.clock);
    let t = throttled(
        &env,
        FakeTransport::new(vec![ok(), ok()]),
        Source::Law,
        Duration::from_secs(2),
        &sleeper,
    );

    t.send(&get_request()).unwrap();
    t.send(&get_request()).unwrap();

    assert_eq!(sleeper.millis(), vec![2000]);
    assert_eq!(env.state(), CacheState::Unavailable);
}

#[test]
fn a_throttle_lock_held_past_the_deadline_ends_as_budget_exceeded_without_sending() {
    let env = Env::new();
    std::fs::create_dir_all(env.dir.path()).unwrap();
    // 다른 프로세스가 간격 파일을 잡은 채 놓지 않는다.
    let held = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(throttle_file(&env, Source::Law))
        .unwrap();
    held.lock().unwrap();
    let sleeper = RecordingSleeper::new(&env.clock);
    let t = throttled(
        &env,
        FakeTransport::new(vec![]),
        Source::Law,
        Duration::from_secs(2),
        &sleeper,
    );

    assert_eq!(t.send(&get_request()), Err(TransportError::BudgetExceeded));
    // 잠금은 실행 마감(60초)까지만 기다린다.
    let waited: u128 = sleeper.millis().iter().sum();
    assert!((60_000..=60_050).contains(&waited), "{waited}");
}

// ---------- 지우기 ----------

#[test]
fn clear_removes_the_file_and_its_wal_and_shm() {
    let env = Env::new();
    let store = store(&env);
    store.put("k", b"v", None, T0, HOUR).unwrap();
    let wal = PathBuf::from(format!("{}-wal", env.path().display()));
    let shm = PathBuf::from(format!("{}-shm", env.path().display()));
    assert!(wal.exists() && shm.exists(), "WAL 모드면 둘 다 있다");
    drop(store);
    // 마지막 연결이 닫히면 SQLite가 WAL을 지울 수 있으므로 지우기 전에 다시 만든다.
    std::fs::write(&wal, b"leftover").unwrap();
    std::fs::write(&shm, b"leftover").unwrap();

    assert!(clear(&env.path()).unwrap());

    assert!(!env.path().exists());
    assert!(!wal.exists());
    assert!(!shm.exists());
}

#[test]
fn clear_reports_false_when_nothing_was_there() {
    let env = Env::new();
    assert!(!clear(&env.path()).unwrap());
}

// ---------- 키 ----------

#[test]
fn key_is_plain_text_with_format_version_crate_version_source_action_and_params() {
    let key = cache_key(Source::Nts, "ASIPDI002PR01", "{\"a\":1}");
    assert_eq!(
        key,
        format!(
            "1|{}|taxlaw.nts.go.kr|ASIPDI002PR01|{{\"a\":1}}",
            env!("CARGO_PKG_VERSION")
        )
    );
    assert!(cache_key(Source::Law, "lawSearch.do", "q").contains("|law.go.kr|lawSearch.do|q"));
}

#[test]
fn canonical_json_sorts_keys_at_every_depth() {
    let a = json!({"b": 1, "a": {"y": [{"q": 1, "p": 2}], "x": null}});
    let b = json!({"a": {"x": null, "y": [{"p": 2, "q": 1}]}, "b": 1});
    assert_eq!(canonical_json(&a), canonical_json(&b));
    assert_eq!(
        canonical_json(&a),
        r#"{"a":{"x":null,"y":[{"p":2,"q":1}]},"b":1}"#
    );
}

// ---------- 국세 클라이언트 ----------

fn nts_search_request(query: &str) -> SearchRequest {
    SearchRequest {
        group: Group::Ruling,
        nts_type: NtsType::Inquiry,
        query: query.to_string(),
        page: 1,
        limit: 2,
        from: None,
        to: None,
        exclude: vec![],
        tax: vec![],
        date_field: None,
        sort: Sort::ProducedDesc,
    }
}

fn nts_body() -> String {
    sample("source-samples/search-inquiry-page1.response.json")
}

/// 요청 기록을 들여다볼 수 있게 `FakeTransport`를 공유하는 전송.
struct Shared(Rc<FakeTransport>);

impl Transport for Shared {
    fn send(
        &self,
        request: &Request,
    ) -> Result<taxsift_ingest_core::http::Response, TransportError> {
        self.0.send(request)
    }
}

struct NtsRig {
    client: NtsClient<Shared>,
    fake: Rc<FakeTransport>,
}

impl std::ops::Deref for NtsRig {
    type Target = NtsClient<Shared>;

    fn deref(&self) -> &Self::Target {
        &self.client
    }
}

fn nts_client(env: &Env, bypass: bool, bodies: &[&str]) -> NtsRig {
    let responses = bodies
        .iter()
        .map(|b| Ok(response(200, Some("application/json"), b)))
        .collect();
    let fake = Rc::new(FakeTransport::new(responses));
    let client = NtsClient::new(Shared(Rc::clone(&fake)), BASE_URL).with_cache(env.cache(bypass));
    NtsRig { client, fake }
}

fn sent(rig: &NtsRig) -> usize {
    rig.fake.requests.borrow().len()
}

#[test]
fn nts_search_second_call_is_served_from_cache_with_the_same_result() {
    let mut env = Env::new();
    let body = nts_body();
    let first_client = nts_client(&env, false, &[&body]);
    let first = first_client
        .search(&nts_search_request("상속주택"))
        .unwrap();
    assert_eq!(env.state(), CacheState::Miss);

    env.next_run();
    env.clock.advance(5 * MINUTE);
    let second_client = nts_client(&env, false, &[]);
    let second = second_client
        .search(&nts_search_request("상속주택"))
        .unwrap();

    assert_eq!(second, first);
    assert_eq!(sent(&second_client), 0, "네트워크로 가지 않았다");
    assert_eq!(env.state(), CacheState::Hit);
    assert_eq!(
        env.diagnostics.snapshot().earliest_fetch_ms,
        Some(T0),
        "받은 시각은 처음 받은 때다"
    );
}

#[test]
fn nts_search_cache_expires_after_one_hour() {
    let mut env = Env::new();
    let body = nts_body();
    nts_client(&env, false, &[&body])
        .search(&nts_search_request("상속주택"))
        .unwrap();

    env.next_run();
    env.clock.advance(HOUR - 1);
    let just_before = nts_client(&env, false, &[]);
    just_before.search(&nts_search_request("상속주택")).unwrap();
    assert_eq!(env.state(), CacheState::Hit);

    env.next_run();
    env.clock.advance(1);
    let expired = nts_client(&env, false, &[&body]);
    expired.search(&nts_search_request("상속주택")).unwrap();
    assert_eq!(sent(&expired), 1, "한 시간이 지나면 다시 받는다");
    assert_eq!(env.state(), CacheState::Miss);
}

#[test]
fn nts_detail_cache_lives_seven_days() {
    let mut env = Env::new();
    let body = sample("source-samples/detail-advance-ruling.response.json");
    let id = "200000000000024111";
    nts_client(&env, false, &[&body])
        .get_by_id(id, 20_000, 0, RelatedPage::default())
        .unwrap();

    env.next_run();
    env.clock.advance(7 * DAY - 1);
    let still = nts_client(&env, false, &[]);
    still
        .get_by_id(id, 20_000, 0, RelatedPage::default())
        .unwrap();
    assert_eq!(env.state(), CacheState::Hit);

    env.next_run();
    env.clock.advance(1);
    let expired = nts_client(&env, false, &[&body]);
    expired
        .get_by_id(id, 20_000, 0, RelatedPage::default())
        .unwrap();
    assert_eq!(sent(&expired), 1);
}

#[test]
fn nts_detail_is_not_cached_under_the_one_hour_search_ttl() {
    let mut env = Env::new();
    let body = sample("source-samples/detail-advance-ruling.response.json");
    nts_client(&env, false, &[&body])
        .get_by_id("200000000000024111", 20_000, 0, RelatedPage::default())
        .unwrap();

    env.next_run();
    env.clock.advance(2 * HOUR);
    let later = nts_client(&env, false, &[]);
    later
        .get_by_id("200000000000024111", 20_000, 0, RelatedPage::default())
        .unwrap();
    assert_eq!(env.state(), CacheState::Hit, "상세는 7일");
}

#[test]
fn nts_keys_differ_by_type_page_limit_filters_sort_and_query() {
    let env = Env::new();
    let body = nts_body();
    let base = nts_search_request("상속주택");
    let variants: Vec<SearchRequest> = vec![
        base.clone(),
        SearchRequest {
            page: 2,
            ..base.clone()
        },
        SearchRequest {
            limit: 3,
            ..base.clone()
        },
        SearchRequest {
            query: "증여".to_string(),
            ..base.clone()
        },
        SearchRequest {
            sort: Sort::ProducedAsc,
            ..base.clone()
        },
        SearchRequest {
            from: Some("2025-01-01".to_string()),
            ..base.clone()
        },
        SearchRequest {
            to: Some("2025-12-31".to_string()),
            ..base.clone()
        },
        SearchRequest {
            exclude: vec!["증여".to_string()],
            ..base.clone()
        },
        SearchRequest {
            tax: vec![taxsift_ingest_core::nts::TaxCategory::Capital],
            ..base.clone()
        },
        SearchRequest {
            from: Some("2025-01-01".to_string()),
            date_field: Some(taxsift_ingest_core::nts::DateField::Registered),
            ..base.clone()
        },
    ];
    let bodies = vec![body.as_str(); variants.len()];
    let client = nts_client(&env, false, &bodies);
    for request in &variants {
        client.search(request).unwrap();
    }
    assert_eq!(sent(&client), variants.len(), "요청마다 따로 받는다");
    // 같은 요청을 다시 보내면 이번에는 저장된 것을 쓴다.
    for request in &variants {
        client.search(request).unwrap();
    }
    assert_eq!(sent(&client), variants.len());
}

#[test]
fn nts_source_failure_is_not_cached() {
    let mut env = Env::new();
    let fail = sample("source-samples/error-unknown-action.response.json");
    let first = nts_client(&env, false, &[&fail]).search(&nts_search_request("상속주택"));
    assert!(matches!(first, Err(Error::SourceError { .. })));

    env.next_run();
    let again = nts_client(&env, false, &[&fail]);
    assert!(again.search(&nts_search_request("상속주택")).is_err());
    assert_eq!(sent(&again), 1, "실패는 저장하지 않으므로 다시 요청한다");
    assert_eq!(entry_count(&env.path()), 0);
}

#[test]
fn nts_http_errors_and_non_json_are_not_cached() {
    let env = Env::new();
    for (status, content_type, body) in [
        (500, "application/json", "{}"),
        (503, "text/html", "<html></html>"),
        (200, "text/html; charset=UTF-8", "<html></html>"),
        (200, "application/json", "not json"),
        (200, "application/json", "{\"status\":\"SUCCESS\"}"),
    ] {
        let client = NtsClient::new(
            FakeTransport::new(vec![Ok(response(status, Some(content_type), body))]),
            BASE_URL,
        )
        .with_cache(env.cache(false));
        assert!(
            client.search(&nts_search_request("상속주택")).is_err(),
            "{status} {body}"
        );
    }
    assert_eq!(entry_count(&env.path()), 0);
}

#[test]
fn nts_transport_errors_are_not_cached() {
    let env = Env::new();
    let client = NtsClient::new(
        FakeTransport::new(vec![Err(TransportError::Timeout)]),
        BASE_URL,
    )
    .with_cache(env.cache(false));
    assert!(client.search(&nts_search_request("상속주택")).is_err());
    assert_eq!(entry_count(&env.path()), 0);
}

#[test]
fn nts_detail_for_a_missing_document_is_not_cached() {
    let mut env = Env::new();
    let missing = sample("source-samples/detail-missing-id.response.json");
    let id = "999999999999999999";
    let first =
        nts_client(&env, false, &[&missing]).get_by_id(id, 20_000, 0, RelatedPage::default());
    assert!(matches!(first, Err(Error::NotFound { .. })), "{first:?}");

    env.next_run();
    let again = nts_client(&env, false, &[&missing]);
    assert!(
        again
            .get_by_id(id, 20_000, 0, RelatedPage::default())
            .is_err()
    );
    assert_eq!(sent(&again), 1, "없다는 응답을 저장하지 않는다");
}

#[test]
fn bypass_skips_the_read_but_still_writes_the_fresh_result() {
    let mut env = Env::new();
    let body = nts_body();
    nts_client(&env, false, &[&body])
        .search(&nts_search_request("상속주택"))
        .unwrap();

    env.next_run();
    env.clock.advance(10 * MINUTE);
    let bypassed = nts_client(&env, true, &[&body]);
    bypassed.search(&nts_search_request("상속주택")).unwrap();
    assert_eq!(sent(&bypassed), 1, "읽지 않고 요청한다");
    assert_eq!(env.state(), CacheState::Bypass);

    env.next_run();
    env.clock.advance(HOUR - 5 * MINUTE);
    // 처음 저장은 70분 전이라 만료됐다. 우회가 쓴 것(60분 전 아님, 50분 전)이 보이면 쓴 것이다.
    let after = nts_client(&env, false, &[]);
    after.search(&nts_search_request("상속주택")).unwrap();
    assert_eq!(env.state(), CacheState::Hit);
    assert_eq!(
        env.diagnostics.snapshot().earliest_fetch_ms,
        Some(T0 + 10 * MINUTE),
        "우회가 새로 쓴 항목이다"
    );
}

#[test]
fn partial_when_some_reads_hit_and_some_go_to_the_network() {
    let mut env = Env::new();
    let body = nts_body();
    nts_client(&env, false, &[&body])
        .search(&nts_search_request("상속주택"))
        .unwrap();

    env.next_run();
    env.clock.advance(5 * MINUTE);
    let client = nts_client(&env, false, &[&body]);
    client.search(&nts_search_request("상속주택")).unwrap();
    client.search(&nts_search_request("증여")).unwrap();

    assert_eq!(env.state(), CacheState::Partial);
    assert_eq!(
        env.diagnostics.snapshot().earliest_fetch_ms,
        Some(T0),
        "읽은 자료 가운데 가장 이른 받은 시각이다"
    );
}

#[test]
fn no_reads_means_cache_state_none() {
    let env = Env::new();
    assert_eq!(env.state(), CacheState::None);
}

#[test]
fn a_locked_cache_does_not_fail_the_command_and_is_reported_unavailable() {
    let env = Env::new();
    let _ = store(&env);
    let blocker = Connection::open(env.path()).unwrap();
    blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
    let body = nts_body();

    let client = nts_client(&env, false, &[&body]);
    let result = client.search(&nts_search_request("상속주택"));

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(env.state(), CacheState::Unavailable);
}

#[test]
fn a_foreign_cache_file_runs_without_cache_and_is_left_alone() {
    let env = Env::new();
    std::fs::write(env.path(), b"garbage").unwrap();
    let body = nts_body();
    nts_client(&env, false, &[&body])
        .search(&nts_search_request("상속주택"))
        .unwrap();
    assert_eq!(env.state(), CacheState::Unavailable);
    assert_eq!(std::fs::read(env.path()).unwrap(), b"garbage");
}

#[test]
fn our_corrupt_cache_is_recovered_and_the_command_still_caches() {
    let mut env = Env::new();
    corrupt_our_cache(&env);
    let body = nts_body();
    nts_client(&env, false, &[&body])
        .search(&nts_search_request("상속주택"))
        .unwrap();
    assert_eq!(env.state(), CacheState::Miss);

    env.next_run();
    let again = nts_client(&env, false, &[]);
    again.search(&nts_search_request("상속주택")).unwrap();
    assert_eq!(env.state(), CacheState::Hit);
}

#[test]
fn an_unopenable_cache_path_runs_without_cache_and_reports_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("plain-file");
    std::fs::write(&file, b"x").unwrap();
    let clock = FakeClock::at(T0);
    let diagnostics = Rc::new(Diagnostics::new());
    let handle = Rc::new(StoreHandle::new(
        Some(file.join(CACHE_FILE_NAME)),
        options(),
        Rc::new(clock.clone()),
        Rc::clone(&diagnostics),
    ));
    let cache = Rc::new(ClientCache::new(
        handle,
        Rc::new(clock),
        Rc::clone(&diagnostics),
        false,
    ));
    let body = nts_body();
    let client = NtsClient::new(
        FakeTransport::new(vec![Ok(response(200, Some("application/json"), &body))]),
        BASE_URL,
    )
    .with_cache(cache);

    client.search(&nts_search_request("상속주택")).unwrap();

    assert_eq!(diagnostics.snapshot().cache, CacheState::Unavailable);
}

#[test]
fn no_cache_directory_at_all_runs_without_cache_and_reports_unavailable() {
    let clock = FakeClock::at(T0);
    let diagnostics = Rc::new(Diagnostics::new());
    let handle = Rc::new(StoreHandle::new(
        None,
        options(),
        Rc::new(clock.clone()),
        Rc::clone(&diagnostics),
    ));
    let cache = Rc::new(ClientCache::new(
        handle,
        Rc::new(clock),
        Rc::clone(&diagnostics),
        false,
    ));
    let body = nts_body();
    let client = NtsClient::new(
        FakeTransport::new(vec![Ok(response(200, Some("application/json"), &body))]),
        BASE_URL,
    )
    .with_cache(cache);

    client.search(&nts_search_request("상속주택")).unwrap();

    assert_eq!(diagnostics.snapshot().cache, CacheState::Unavailable);
}

fn entry_count(path: &Path) -> i64 {
    if !path.exists() {
        return 0;
    }
    Connection::open(path)
        .unwrap()
        .query_row("SELECT COUNT(*) FROM entries", [], |r| r.get(0))
        .unwrap_or(0)
}

// ---------- 해석에 실패한 응답은 저장하지 않는다 ----------

#[test]
fn nts_response_with_an_unexpected_structure_is_not_cached() {
    let mut env = Env::new();
    // 봉투는 SUCCESS인데 `body`가 배열이 아니다.
    let bad = r#"{"status":"SUCCESS","data":{"ASIPDI002PR01":{"body":"not-an-array"}}}"#;
    let first = nts_client(&env, false, &[bad]).search(&nts_search_request("상속주택"));
    assert!(
        matches!(
            first,
            Err(Error::SourceFormat {
                reason: FormatReason::UnexpectedStructure,
                ..
            })
        ),
        "{first:?}"
    );

    env.next_run();
    let again = nts_client(&env, false, &[bad]);
    assert!(again.search(&nts_search_request("상속주택")).is_err());
    assert_eq!(
        sent(&again),
        1,
        "해석에 실패한 응답은 캐시에서 되풀이하지 않는다"
    );
    assert_eq!(env.state(), CacheState::Miss);
    assert_eq!(entry_count(&env.path()), 0);
}

#[test]
fn nts_detail_that_fails_to_parse_is_not_cached() {
    let mut env = Env::new();
    let bad = r#"{"status":"SUCCESS","data":{"ASIQTB002PR01":{"dcmDVO":{"ntstDcmId":"1"}}}}"#;
    assert!(
        nts_client(&env, false, &[bad])
            .get_by_id("1", 20_000, 0, RelatedPage::default())
            .is_err()
    );
    env.next_run();
    let again = nts_client(&env, false, &[bad]);
    assert!(
        again
            .get_by_id("1", 20_000, 0, RelatedPage::default())
            .is_err()
    );
    assert_eq!(sent(&again), 1);
}

// ====================================================================
// 리뷰 반영: 예산·간격, 확정 시점, 인증키, 파일 처리
// ====================================================================

fn throttled_with(
    env: &Env,
    inner: impl Transport,
    source: Source,
    interval: Duration,
    sleeper: Rc<dyn Sleeper>,
    budget: Rc<RunBudget>,
) -> ThrottleTransport<impl Transport> {
    ThrottleTransport::new(
        inner,
        source,
        interval,
        env.handle(),
        Rc::new(env.clock.clone()),
        sleeper,
        Rc::clone(&env.diagnostics),
        budget,
    )
}

// ---------- A1: 슬롯이 마감보다 늦으면 기다리지 않는다 ----------

#[test]
fn a_slot_past_the_run_deadline_ends_as_budget_exceeded_without_waiting_or_moving_it() {
    let env = Env::new();
    std::fs::create_dir_all(env.dir.path()).unwrap();
    // 다른 프로세스가 다음 허용 시각을 61초 뒤로 적어 두었다. 이번 실행의 마감(60초) 뒤지만 있을 수 있는 값이다.
    set_next_allowed(&env, Source::Law, T0 + 61_000);
    let sleeper = RecordingSleeper::new(&env.clock);
    let t = throttled_with(
        &env,
        FakeTransport::new(vec![ok()]),
        Source::Law,
        Duration::from_secs(2),
        Rc::new(sleeper.clone()),
        budget(&env),
    );

    assert_eq!(t.send(&get_request()), Err(TransportError::BudgetExceeded));

    assert!(
        sleeper.millis().is_empty(),
        "마감 뒤의 슬롯을 기다리지 않는다"
    );
    assert_eq!(
        next_allowed(&env, Source::Law),
        T0 + 61_000,
        "쓰지 않을 슬롯으로 다음 허용 시각을 더 밀지 않는다"
    );
}

#[test]
fn an_in_process_slot_past_the_deadline_is_refused_too() {
    let env = Env::new();
    let sleeper = RecordingSleeper::new(&env.clock);
    let handle = Rc::new(StoreHandle::new(
        None,
        options(),
        Rc::new(env.clock.clone()),
        Rc::clone(&env.diagnostics),
    ));
    // 남은 시간이 1초뿐인데 간격이 3초라 둘째 요청의 슬롯이 마감 뒤다.
    let budget = Rc::new(RunBudget::new(Rc::new(env.clock.clone()), 30, 1_000));
    let t = ThrottleTransport::new(
        FakeTransport::new(vec![ok(), ok()]),
        Source::Nts,
        Duration::from_secs(3),
        handle,
        Rc::new(env.clock.clone()),
        Rc::new(sleeper.clone()),
        Rc::clone(&env.diagnostics),
        budget,
    );
    t.send(&get_request()).unwrap();
    assert_eq!(t.send(&get_request()), Err(TransportError::BudgetExceeded));
    assert!(sleeper.millis().is_empty());
}

/// 요청받은 시간의 100배가 지나 버리는 대기. 기다리는 동안 마감이 지날 수 있다.
struct SlowSleeper(FakeClock);

impl Sleeper for SlowSleeper {
    fn sleep(&self, duration: Duration) {
        self.0
            .advance(i64::try_from(duration.as_millis()).unwrap() * 100);
    }
}

#[test]
fn the_budget_is_checked_again_right_before_sending() {
    let env = Env::new();
    std::fs::create_dir_all(env.dir.path()).unwrap();
    set_next_allowed(&env, Source::Law, T0 + 2000);
    let t = throttled_with(
        &env,
        FakeTransport::new(vec![]),
        Source::Law,
        Duration::from_secs(2),
        Rc::new(SlowSleeper(env.clock.clone())),
        budget(&env),
    );

    // 슬롯은 2초 뒤라 마감 안이지만, 기다리는 사이 마감이 지났다. 전송하지 않는다(전송하면 FakeTransport가 패닉한다).
    assert_eq!(t.send(&get_request()), Err(TransportError::BudgetExceeded));
}

#[test]
fn the_send_timeout_is_capped_by_the_remaining_run_time() {
    let env = Env::new();
    let fake = Rc::new(FakeTransport::new(vec![ok(), ok()]));
    let sleeper = RecordingSleeper::new(&env.clock);
    let t = throttled_with(
        &env,
        Shared(Rc::clone(&fake)),
        Source::Law,
        Duration::ZERO,
        Rc::new(sleeper),
        budget(&env),
    );

    t.send(&get_request()).unwrap();
    env.clock.advance(50_000);
    t.send(&get_request()).unwrap();

    let sent = fake.requests.borrow();
    assert_eq!(
        sent[0].timeout, None,
        "남은 시간이 넉넉하면 전송 기본값을 쓴다"
    );
    assert_eq!(sent[1].timeout, Some(Duration::from_secs(10)));
}

fn stored_content_type(path: &Path) -> Option<String> {
    Connection::open(path)
        .unwrap()
        .query_row("SELECT content_type FROM entries", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn only_known_content_types_are_stored() {
    let long_param = format!("application/json; charset=UTF-8; x={}", "a".repeat(120));
    let cases: Vec<(String, Option<&str>)> = vec![
        (
            "application/json;charset=UTF-8".into(),
            Some("application/json;charset=UTF-8"),
        ),
        ("application/json".into(), Some("application/json")),
        ("application/vnd.evil+json".into(), None),
        ("application/json; x=1".into(), None),
        (long_param, None),
        ("application/json; charset=UTF-8; foo=bar".into(), None),
    ];
    for (content_type, expected) in cases {
        let env = Env::new();
        let client = NtsClient::new(
            FakeTransport::new(vec![Ok(response(200, Some(&content_type), &nts_body()))]),
            BASE_URL,
        )
        .with_cache(env.cache(false));
        client.search(&nts_search_request("상속주택")).unwrap();
        assert_eq!(
            stored_content_type(&env.path()).as_deref(),
            expected,
            "{content_type}"
        );
    }
}

// ---------- A3: 저장 시각은 성공한 시도를 보낸 시각 ----------
// (core/tests/session.rs)

// ---------- E1: 손상 복구는 프로세스 사이에서 직렬화한다 ----------

fn corrupt_files(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("cache.sqlite3.corrupt-")
        })
        .collect();
    found.sort();
    found
}

#[test]
fn a_late_recovery_keeps_the_database_another_process_already_recreated() {
    let env = Env::new();
    corrupt_our_cache(&env);
    let first = store(&env); // 이 프로세스가 복구한다.
    first.put("k", b"v", None, T0, DAY).unwrap();

    // 다른 프로세스는 앞서 손상을 보고 복구에 들어왔다. 잠금 안에서 다시 확인하면 멀쩡하므로 옮기지 않는다.
    let second = recover(&env.path(), &options(), &env.clock).unwrap();

    assert_eq!(second.get("k", T0 + 1).unwrap().unwrap().body, b"v");
    assert_eq!(corrupt_files(env.dir.path()).len(), 1);
}

#[test]
fn a_corrupt_file_name_that_already_exists_is_not_overwritten() {
    let env = Env::new();
    let taken = env
        .dir
        .path()
        .join(format!("{CACHE_FILE_NAME}.corrupt-{T0}"));
    std::fs::write(&taken, b"keep me").unwrap();
    let corrupted = corrupt_our_cache(&env);

    let _store = store(&env);

    assert_eq!(std::fs::read(&taken).unwrap(), b"keep me");
    let others: Vec<_> = corrupt_files(env.dir.path())
        .into_iter()
        .filter(|p| *p != taken)
        .collect();
    assert_eq!(others.len(), 1, "{others:?}");
    assert_same_corrupt_file(&std::fs::read(&others[0]).unwrap(), &corrupted);
}

#[test]
fn recovery_takes_the_lock_file_in_the_cache_directory() {
    let env = Env::new();
    corrupt_our_cache(&env);
    let _store = store(&env);
    assert!(env.dir.path().join("cache.lock").exists());
}

// ---------- E2: 심볼릭 링크는 따라가지 않는다 ----------

#[cfg(unix)]
mod symlinks {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn a_symlinked_cache_directory_is_not_used() {
        let env = Env::new();
        let real = env.dir.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let link = env.dir.path().join("link");
        symlink(&real, &link).unwrap();

        let result = CacheStore::open(&link.join(CACHE_FILE_NAME), &options(), &env.clock);

        assert!(result.is_err());
        assert!(
            !real.join(CACHE_FILE_NAME).exists(),
            "링크 너머에 만들지 않는다"
        );
    }

    #[test]
    fn a_symlinked_cache_file_or_sidecar_is_not_used() {
        for suffix in ["", "-wal", "-shm"] {
            let env = Env::new();
            drop(store(&env));
            let target = env.dir.path().join("elsewhere");
            std::fs::write(&target, b"precious").unwrap();
            let link = PathBuf::from(format!("{}{suffix}", env.path().display()));
            let _ = std::fs::remove_file(&link);
            symlink(&target, &link).unwrap();

            let result = CacheStore::open(&env.path(), &options(), &env.clock);

            assert!(result.is_err(), "{suffix:?}");
            assert_eq!(std::fs::read(&target).unwrap(), b"precious", "{suffix:?}");
        }
    }

    #[test]
    fn a_symlinked_cache_is_reported_unavailable_and_the_command_still_works() {
        let env = Env::new();
        let target = env.dir.path().join("elsewhere");
        std::fs::write(&target, b"precious").unwrap();
        symlink(&target, env.path()).unwrap();
        let body = nts_body();

        nts_client(&env, false, &[&body])
            .search(&nts_search_request("상속주택"))
            .unwrap();

        assert_eq!(env.state(), CacheState::Unavailable);
        assert_eq!(std::fs::read(&target).unwrap(), b"precious");
    }

    #[test]
    fn clear_refuses_symlinks_and_removes_nothing() {
        for suffix in ["", "-wal", "-shm"] {
            let env = Env::new();
            let target = env.dir.path().join("elsewhere");
            std::fs::write(&target, b"precious").unwrap();
            let link = PathBuf::from(format!("{}{suffix}", env.path().display()));
            symlink(&target, &link).unwrap();

            assert!(clear(&env.path()).is_err(), "{suffix:?}");

            assert!(
                std::fs::symlink_metadata(&link)
                    .unwrap()
                    .file_type()
                    .is_symlink(),
                "링크 자체도 지우지 않는다 {suffix:?}"
            );
            assert_eq!(std::fs::read(&target).unwrap(), b"precious");
        }
    }

    #[test]
    fn clear_refuses_a_symlinked_directory() {
        let env = Env::new();
        let real = env.dir.path().join("real");
        std::fs::create_dir(&real).unwrap();
        std::fs::write(real.join(CACHE_FILE_NAME), b"keep").unwrap();
        let link = env.dir.path().join("link");
        symlink(&real, &link).unwrap();

        assert!(clear(&link.join(CACHE_FILE_NAME)).is_err());
        assert_eq!(std::fs::read(real.join(CACHE_FILE_NAME)).unwrap(), b"keep");
    }

    #[test]
    fn a_newly_created_cache_directory_is_private() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a/b").join(CACHE_FILE_NAME);

        let _store = CacheStore::open(&path, &options(), &FakeClock::at(T0)).unwrap();

        let mode = std::fs::metadata(path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
    }
}

// ---------- E3: 용량 상한은 실제 파일 크기 ----------

fn file_bytes(path: &Path) -> u64 {
    let len = |p: PathBuf| std::fs::metadata(p).map_or(0, |m| m.len());
    len(path.to_path_buf()) + len(PathBuf::from(format!("{}-wal", path.display())))
}

#[test]
fn size_includes_the_content_type() {
    let env = Env::new();
    let store = store(&env);
    store
        .put("k", &[b'x'; 10], Some("text/plain"), T0, DAY)
        .unwrap();
    let size: i64 = Connection::open(env.path())
        .unwrap()
        .query_row("SELECT size FROM entries", [], |r| r.get(0))
        .unwrap();
    assert_eq!(size, 1 + 10 + 10);
}

#[test]
fn new_databases_use_incremental_auto_vacuum() {
    let env = Env::new();
    let _store = store(&env);
    let mode: i64 = Connection::open(env.path())
        .unwrap()
        .query_row("PRAGMA auto_vacuum", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode, 2);
}

#[test]
fn the_real_file_size_stays_under_the_cap_and_the_oldest_entries_go_first() {
    let env = Env::new();
    let cap: u64 = 256 * 1024;
    let small = CacheOptions {
        cap_bytes: cap,
        busy_timeout: Duration::ZERO,
    };
    let store = CacheStore::open(&env.path(), &small, &env.clock).unwrap();
    let mut evicted_once = false;
    let mut previous = 0;
    for i in 0..200_i64 {
        let body = vec![u8::try_from(i % 251).unwrap(); 8 * 1024];
        store
            .put(&format!("k{i:03}"), &body, None, T0 + i, DAY)
            .unwrap();
        let size = file_bytes(&env.path());
        assert!(
            size <= cap,
            "{i}번째 쓰기 뒤 파일 {size}바이트가 상한 {cap}을 넘는다"
        );
        if size < previous {
            evicted_once = true;
            assert!(size <= cap / 10 * 9, "정리 뒤에는 상한의 90 % 이하: {size}");
        }
        previous = size;
    }
    assert!(evicted_once, "정리가 한 번도 일어나지 않았다");
    assert!(
        store.get("k199", T0 + 300).unwrap().is_some(),
        "가장 새 항목은 남는다"
    );
    assert!(
        store.get("k000", T0 + 300).unwrap().is_none(),
        "가장 오래된 항목은 지워진다"
    );
    // 남은 항목은 가장 새 쪽에서 이어진 구간이다.
    let kept: Vec<bool> = (0..200)
        .map(|i| store.get(&format!("k{i:03}"), T0 + 300).unwrap().is_some())
        .collect();
    let first = kept.iter().position(|k| *k).unwrap();
    assert!(kept[first..].iter().all(|k| *k), "{kept:?}");
}

// ---------- B1: 간격은 전송 시작 시각 기준으로 지켜진다 ----------

/// 전송이 시작된 시각(가짜 시계)을 기록하는 전송. 요청 하나가 `latency_ms`만큼 걸린다.
struct StartRecorder {
    clock: FakeClock,
    starts: Rc<RefCell<Vec<i64>>>,
    latency_ms: i64,
}

impl Transport for StartRecorder {
    fn send(
        &self,
        _request: &Request,
    ) -> Result<taxsift_ingest_core::http::Response, TransportError> {
        self.starts.borrow_mut().push(self.clock.0.get());
        self.clock.advance(self.latency_ms);
        ok()
    }
}

#[test]
fn recorded_start_times_of_two_processes_keep_the_minimum_interval() {
    let env = Env::new();
    let starts = Rc::new(RefCell::new(Vec::new()));
    let sleeper: Rc<dyn Sleeper> = Rc::new(RecordingSleeper::new(&env.clock));
    let process = || {
        throttled_with(
            &env,
            StartRecorder {
                clock: env.clock.clone(),
                starts: Rc::clone(&starts),
                latency_ms: 700,
            },
            Source::Nts,
            Duration::from_secs(3),
            Rc::clone(&sleeper),
            budget(&env),
        )
    };
    let (a, b) = (process(), process());

    for _ in 0..3 {
        a.send(&get_request()).unwrap();
        b.send(&get_request()).unwrap();
    }

    let starts = starts.borrow();
    assert_eq!(starts.len(), 6);
    for pair in starts.windows(2) {
        assert!(
            pair[1] - pair[0] >= 3000,
            "시작 간격이 3초보다 짧다: {starts:?}"
        );
    }
    // 다음 허용 시각은 앞 요청이 끝난 때부터 센다(요청 0.7초 + 간격 3초). 보내기 직전에 멈춰도 간격이 줄지 않는다.
    assert!(
        starts.windows(2).all(|p| p[1] - p[0] == 3_700),
        "{starts:?}"
    );
}

// ========== 2회차 리뷰 ==========

#[test]
fn a_reservation_beyond_any_possible_run_is_treated_as_a_clock_rollback() {
    let env = Env::new();
    std::fs::create_dir_all(env.dir.path()).unwrap();
    // 시계가 하루 뒤로 돌아갔다: 앞서 적은 다음 허용 시각이 지금보다 하루 뒤에 남았다.
    set_next_allowed(&env, Source::Law, T0 + DAY + 2000);
    let sleeper = RecordingSleeper::new(&env.clock);
    let t = throttled_with(
        &env,
        FakeTransport::new(vec![ok()]),
        Source::Law,
        Duration::from_secs(2),
        Rc::new(sleeper.clone()),
        budget(&env),
    );

    // 어떤 실행도 60초 예산 + 간격보다 먼 슬롯을 예약하지 않으므로, 그런 값은 버리고 지금부터 다시 센다.
    assert!(t.send(&get_request()).is_ok());
    assert!(sleeper.millis().is_empty(), "{:?}", sleeper.millis());
    assert_eq!(next_allowed(&env, Source::Law), T0 + 2000);
}

#[test]
fn a_held_recovery_lock_makes_the_cache_unavailable_instead_of_waiting() {
    let env = Env::new();
    let corrupted = corrupt_our_cache(&env);
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(env.dir.path().join("cache.lock"))
        .unwrap();
    lock.lock().unwrap(); // 다른 프로세스가 복구 중이라 잠금을 잡고 있다.
    let path = env.path();
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let clock = support::FakeClock::at(T0);
        let result = CacheStore::open(&path, &options(), &clock);
        let _ = done.send(result.is_err());
    });

    let failed = wait
        .recv_timeout(Duration::from_secs(20))
        .expect("복구 잠금을 기다리며 멈췄다");
    assert!(failed, "잠금을 못 잡으면 이번 실행은 캐시 없이 간다");
    // 남의 복구를 건드리지 않는다: 망가진 파일이 그 자리에 그대로 있고 옮긴 파일도 없다.
    assert_same_corrupt_file(&std::fs::read(env.path()).unwrap(), &corrupted);
    assert!(corrupt_files(env.dir.path()).is_empty());
}

#[test]
fn writes_stop_while_the_file_stays_over_the_cap() {
    let env = Env::new();
    let cap: u64 = 64 * 1024;
    let small = CacheOptions {
        cap_bytes: cap,
        ..options()
    };
    let store = CacheStore::open(&env.path(), &small, &env.clock).unwrap();
    // 다른 프로세스가 읽기 트랜잭션을 오래 열어 두어 WAL을 비우지(체크포인트) 못한다.
    let reader = Connection::open(env.path()).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let _: i64 = reader
        .query_row("SELECT COUNT(*) FROM entries", [], |r| r.get(0))
        .unwrap();

    let body = vec![b'x'; 8 * 1024];
    let mut refused = 0;
    for i in 0..40 {
        if store.put(&format!("k{i}"), &body, None, T0, DAY).is_err() {
            refused += 1;
        }
    }

    let wal = std::fs::metadata(format!("{}-wal", env.path().display())).map_or(0, |m| m.len());
    let db = std::fs::metadata(env.path()).unwrap().len();
    assert!(refused > 0, "상한을 넘은 동안은 쓰기를 거절한다");
    assert!(
        db + wal <= cap + 64 * 1024,
        "파일이 상한을 크게 넘었다: db {db} + wal {wal}"
    );
}

#[test]
fn our_database_without_incremental_vacuum_is_replaced_on_open() {
    let env = Env::new();
    {
        let old = Connection::open(env.path()).unwrap();
        old.execute_batch(&format!(
            "PRAGMA application_id = {CACHE_APPLICATION_ID};
             CREATE TABLE placeholder (x INTEGER); INSERT INTO placeholder VALUES (1);"
        ))
        .unwrap();
        let mode: i64 = old
            .query_row("PRAGMA auto_vacuum", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, 0);
    }

    let _store = store(&env);

    // 버려도 되는 캐시라 파일 전체를 다시 쓰는(VACUUM, 크기에 비례해 오래 걸림) 대신 새로 만든다.
    let conn = Connection::open(env.path()).unwrap();
    let mode: i64 = conn
        .query_row("PRAGMA auto_vacuum", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode, 2, "INCREMENTAL");
    let old_tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 'placeholder'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(old_tables, 0);
}

#[test]
fn a_file_far_over_the_cap_is_replaced_on_open_instead_of_checked() {
    let env = Env::new();
    {
        let big = CacheStore::open(&env.path(), &options(), &env.clock).unwrap();
        let body = vec![b'x'; 16 * 1024];
        for i in 0..20 {
            big.put(&format!("k{i}"), &body, None, T0, DAY).unwrap();
        }
    }
    let small = CacheOptions {
        cap_bytes: 64 * 1024,
        ..options()
    };

    // 상한을 크게 넘은 파일은 점검(`quick_check`, 파일 크기에 비례)하지 않고 새로 만든다. 열기 시간이 파일 크기에 묶인다.
    let store = CacheStore::open(&env.path(), &small, &env.clock).unwrap();

    assert_eq!(store.get("k0", T0 + 1).unwrap(), None);
    assert_eq!(entry_count(&env.path()), 0);
}

/// 처음 한 번만 요청보다 `extra_ms` 더 자는 대기(OS가 늦게 깨운 것과 같다).
struct OversleepOnce {
    clock: FakeClock,
    extra_ms: std::cell::Cell<i64>,
}

impl Sleeper for OversleepOnce {
    fn sleep(&self, duration: Duration) {
        let extra = self.extra_ms.replace(0);
        self.clock
            .advance(i64::try_from(duration.as_millis()).unwrap() + extra);
    }
}

#[test]
fn the_next_slot_counts_from_the_actual_start_even_if_a_process_wakes_late() {
    let env = Env::new();
    let starts = Rc::new(RefCell::new(Vec::new()));
    let sleeper: Rc<dyn Sleeper> = Rc::new(OversleepOnce {
        clock: env.clock.clone(),
        extra_ms: std::cell::Cell::new(700),
    });
    let process = || {
        throttled_with(
            &env,
            StartRecorder {
                clock: env.clock.clone(),
                starts: Rc::clone(&starts),
                latency_ms: 0,
            },
            Source::Nts,
            Duration::from_secs(3),
            Rc::clone(&sleeper),
            budget(&env),
        )
    };
    let (a, b, c) = (process(), process(), process());

    a.send(&get_request()).unwrap(); // T0
    b.send(&get_request()).unwrap(); // 3초 슬롯인데 0.7초 늦게 깼다: T0+3.7초
    c.send(&get_request()).unwrap();

    let starts = starts.borrow();
    assert_eq!(starts[1] - starts[0], 3_700);
    // 다음 허용 시각은 예약한 슬롯이 아니라 실제 시작 시각부터 센다.
    assert!(starts[2] - starts[1] >= 3_000, "{starts:?}");
}

/// `-shm` 파일이 있는지(이 프로세스가 캐시 파일을 열었는지)로 읽은 때를 가리는 시계.
/// 열기 전에 읽으면 `before`, 연 뒤에 읽으면 `after`. 열기(점검·잠금 대기)에 시간이 걸린 것을 흉내 낸다.
struct OpenProbeClock {
    shm: PathBuf,
    before: i64,
    after: i64,
}

impl taxsift_ingest_core::runtime::Clock for OpenProbeClock {
    fn now_ms(&self) -> i64 {
        if self.shm.exists() {
            self.after
        } else {
            self.before
        }
    }
}

#[test]
fn expiry_is_judged_with_the_time_read_after_opening_the_cache() {
    let env = Env::new();
    {
        let first = store(&env);
        first.put("k", b"{}", None, T0, HOUR).unwrap();
    }
    assert!(!PathBuf::from(format!("{}-shm", env.path().display())).exists());
    let clock: Rc<dyn taxsift_ingest_core::runtime::Clock> = Rc::new(OpenProbeClock {
        shm: PathBuf::from(format!("{}-shm", env.path().display())),
        before: T0 + HOUR - 1,
        after: T0 + HOUR,
    });
    let cache = ClientCache::new(
        Rc::new(StoreHandle::new(
            Some(env.path()),
            options(),
            Rc::clone(&clock),
            Rc::clone(&env.diagnostics),
        )),
        clock,
        Rc::clone(&env.diagnostics),
        false,
    );

    // 여는 사이 만료 시각이 지났다. 열기 전의 시각으로 판정하면 만료된 항목을 내준다.
    assert!(matches!(
        cache.lookup("k"),
        taxsift_ingest_core::cache::Lookup::Miss
    ));
}

// ========== 4회차 리뷰 ==========

/// 보내기 전에 `stall_ms`만큼 멈췄다가(시계를 읽은 뒤 실제 전송까지의 지연) 시작 시각을 적고, `latency_ms` 걸리는 전송.
struct StallingRecorder {
    clock: FakeClock,
    starts: Rc<RefCell<Vec<i64>>>,
    stall_ms: i64,
    latency_ms: i64,
}

impl Transport for StallingRecorder {
    fn send(
        &self,
        _request: &Request,
    ) -> Result<taxsift_ingest_core::http::Response, TransportError> {
        self.clock.advance(self.stall_ms);
        self.starts.borrow_mut().push(self.clock.0.get());
        self.clock.advance(self.latency_ms);
        ok()
    }
}

#[test]
fn a_stall_between_reading_the_clock_and_sending_does_not_shrink_the_gap() {
    let env = Env::new();
    let starts = Rc::new(RefCell::new(Vec::new()));
    let sleeper: Rc<dyn Sleeper> = Rc::new(RecordingSleeper::new(&env.clock));
    let process = |stall_ms| {
        throttled_with(
            &env,
            StallingRecorder {
                clock: env.clock.clone(),
                starts: Rc::clone(&starts),
                stall_ms,
                latency_ms: 100,
            },
            Source::Nts,
            Duration::from_secs(3),
            Rc::clone(&sleeper),
            budget(&env),
        )
    };
    let (a, b) = (process(2_000), process(0));

    a.send(&get_request()).unwrap();
    b.send(&get_request()).unwrap();

    let starts = starts.borrow();
    assert!(starts[1] - starts[0] >= 3_000, "{starts:?}");
}

/// 기다릴 때마다 단조 시계는 앞으로, 벽시계는 같은 만큼 뒤로 보내는 대기. 끝없이 돌면 멈춘다.
struct WallGoesBack {
    wall: FakeClock,
    monotonic: FakeClock,
    calls: std::cell::Cell<u32>,
}

impl Sleeper for WallGoesBack {
    fn sleep(&self, duration: Duration) {
        let ms = i64::try_from(duration.as_millis()).unwrap();
        self.monotonic.advance(ms);
        self.wall.advance(-ms);
        self.calls.set(self.calls.get() + 1);
        assert!(self.calls.get() < 5_000, "간격 파일 잠금을 끝없이 기다린다");
    }
}

#[test]
fn waiting_for_the_throttle_lock_ends_on_the_monotonic_budget_even_if_the_wall_clock_goes_back() {
    let env = Env::new();
    std::fs::create_dir_all(env.dir.path()).unwrap();
    let held = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(throttle_file(&env, Source::Law))
        .unwrap();
    held.lock().unwrap();
    let monotonic = FakeClock::at(0);
    let sleeper = WallGoesBack {
        wall: env.clock.clone(),
        monotonic: monotonic.clone(),
        calls: std::cell::Cell::new(0),
    };
    let t = throttled_with(
        &env,
        FakeTransport::new(vec![]),
        Source::Law,
        Duration::from_secs(2),
        Rc::new(sleeper),
        Rc::new(RunBudget::standard(Rc::new(monotonic.clone()))),
    );

    assert_eq!(t.send(&get_request()), Err(TransportError::BudgetExceeded));
    assert!(
        (60_000..=60_050).contains(&monotonic.0.get()),
        "{}",
        monotonic.0.get()
    );
}

#[test]
fn the_throttle_lock_is_held_until_the_request_returns() {
    let env = Env::new();
    let path = env.path();
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    // 다른 프로세스: 간격 0으로 보내고, 응답이 오기 전에 멈춰 있다.
    let other = std::thread::spawn(move || {
        struct Blocking {
            started: std::sync::mpsc::Sender<()>,
            release: std::sync::mpsc::Receiver<()>,
        }
        impl Transport for Blocking {
            fn send(
                &self,
                _request: &Request,
            ) -> Result<taxsift_ingest_core::http::Response, TransportError> {
                self.started.send(()).unwrap();
                self.release.recv().unwrap();
                ok()
            }
        }
        let clock = FakeClock::at(T0);
        let diagnostics = Rc::new(Diagnostics::new());
        let t = ThrottleTransport::new(
            Blocking {
                started: started_tx,
                release: release_rx,
            },
            Source::Nts,
            Duration::ZERO,
            Rc::new(StoreHandle::new(
                Some(path),
                options(),
                Rc::new(clock.clone()),
                Rc::clone(&diagnostics),
            )),
            Rc::new(clock.clone()),
            Rc::new(RecordingSleeper::new(&clock)),
            diagnostics,
            Rc::new(RunBudget::standard(Rc::new(clock))),
        );
        t.send(&get_request()).unwrap();
    });
    started_rx.recv().unwrap();

    // 이 프로세스는 다른 프로세스의 요청이 끝날 때까지 보내지 못한다(실행 마감까지 기다린 뒤 끝낸다).
    let sleeper = RecordingSleeper::new(&env.clock);
    let t = throttled(
        &env,
        FakeTransport::new(vec![ok()]),
        Source::Nts,
        Duration::ZERO,
        &sleeper,
    );
    let result = t.send(&get_request());

    release_tx.send(()).unwrap();
    other.join().unwrap();
    assert_eq!(result, Err(TransportError::BudgetExceeded));
}

#[cfg(unix)]
mod special_files {
    use super::*;

    #[test]
    fn a_fifo_in_place_of_the_recovery_lock_is_not_opened() {
        let env = Env::new();
        corrupt_our_cache(&env);
        let lock = env.dir.path().join("cache.lock");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&lock)
                .status()
                .unwrap()
                .success()
        );
        let path = env.path();
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = CacheStore::open(&path, &options(), &FakeClock::at(T0));
            let _ = done.send(result.is_err());
        });

        let failed = wait
            .recv_timeout(Duration::from_secs(20))
            .expect("FIFO 잠금 파일을 열다 멈췄다");
        assert!(failed, "특수 파일은 쓰지 않고 캐시 없이 간다");
    }
}

// Windows에서도 링크 수가 1이 아닌 간격 파일은 쓰지 않는다(#39).
#[test]
fn a_hard_linked_throttle_file_is_not_written_and_spacing_stays_in_process() {
    let env = Env::new();
    std::fs::create_dir_all(env.dir.path()).unwrap();
    let victim = env.dir.path().join("victim.txt");
    std::fs::write(&victim, b"keep me").unwrap();
    std::fs::hard_link(&victim, throttle_file(&env, Source::Law)).unwrap();
    let sleeper = RecordingSleeper::new(&env.clock);
    let t = throttled(
        &env,
        FakeTransport::new(vec![ok(), ok()]),
        Source::Law,
        Duration::from_secs(2),
        &sleeper,
    );

    t.send(&get_request()).unwrap();
    t.send(&get_request()).unwrap();

    assert_eq!(std::fs::read(&victim).unwrap(), b"keep me");
    assert_eq!(
        sleeper.millis(),
        vec![2000],
        "간격은 프로세스 안에서 지킨다"
    );
    assert_eq!(env.state(), CacheState::Unavailable);
}

/// Windows의 심볼릭 링크(재분석 지점) 간격 파일은 따라가지 않는다(#39). 링크를 만들려면 관리자 권한이나 개발자
/// 모드가 필요하다. 그 권한이 없는 개발 PC에서는 건너뛰고, CI(`CI` 환경 변수가 있음)에서는 반드시 실행한다.
#[cfg(windows)]
#[test]
fn a_symlinked_throttle_file_is_not_followed_on_windows() {
    /// `ERROR_PRIVILEGE_NOT_HELD`
    const PRIVILEGE_NOT_HELD: i32 = 1314;
    let env = Env::new();
    std::fs::create_dir_all(env.dir.path()).unwrap();
    let victim = env.dir.path().join("victim.txt");
    std::fs::write(&victim, b"keep me").unwrap();
    match std::os::windows::fs::symlink_file(&victim, throttle_file(&env, Source::Law)) {
        Ok(()) => {}
        Err(e)
            if e.raw_os_error() == Some(PRIVILEGE_NOT_HELD) && std::env::var_os("CI").is_none() =>
        {
            eprintln!("심볼릭 링크를 만들 권한이 없어 건너뛴다");
            return;
        }
        Err(e) => panic!("심볼릭 링크를 만들지 못했다: {e}"),
    }
    let sleeper = RecordingSleeper::new(&env.clock);
    let t = throttled(
        &env,
        FakeTransport::new(vec![ok()]),
        Source::Law,
        Duration::from_secs(2),
        &sleeper,
    );

    t.send(&get_request()).unwrap();

    assert_eq!(std::fs::read(&victim).unwrap(), b"keep me");
    assert_eq!(env.state(), CacheState::Unavailable);
}

// ========== 5회차 리뷰 ==========

#[test]
fn clear_does_not_delete_a_file_that_is_not_our_cache() {
    for foreign in ["garbage", "database"] {
        let env = Env::new();
        std::fs::create_dir_all(env.dir.path()).unwrap();
        if foreign == "garbage" {
            std::fs::write(env.path(), b"someone else").unwrap();
        } else {
            write_foreign_database(&env.path(), 1);
        }
        let before = std::fs::read(env.path()).unwrap();

        assert!(clear(&env.path()).is_err(), "{foreign}");

        assert_eq!(std::fs::read(env.path()).unwrap(), before, "{foreign}");
    }
}

#[test]
fn clear_does_not_delete_wal_or_shm_without_our_cache_file() {
    let env = Env::new();
    std::fs::create_dir_all(env.dir.path()).unwrap();
    for suffix in ["-wal", "-shm"] {
        std::fs::write(format!("{}{suffix}", env.path().display()), b"theirs").unwrap();
    }

    assert!(!clear(&env.path()).unwrap());

    for suffix in ["-wal", "-shm"] {
        assert_eq!(
            std::fs::read(format!("{}{suffix}", env.path().display())).unwrap(),
            b"theirs"
        );
    }
}

#[test]
fn an_empty_foreign_sqlite_database_without_our_mark_is_not_replaced() {
    let env = Env::new();
    {
        // 표는 없지만 머리말이 있는(다른 프로그램이 만든) 데이터베이스.
        let conn = Connection::open(env.path()).unwrap();
        conn.execute_batch("PRAGMA user_version = 7;").unwrap();
    }
    let before = std::fs::read(env.path()).unwrap();
    assert!(!before.is_empty());

    assert!(CacheStore::open(&env.path(), &options(), &env.clock).is_err());

    assert_eq!(std::fs::read(env.path()).unwrap(), before);
}

#[test]
fn our_cache_with_a_corrupt_schema_page_is_recovered() {
    let env = Env::new();
    {
        let store = store(&env);
        store.put("k", b"v", None, T0, HOUR).unwrap();
    }
    for suffix in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", env.path().display()));
    }
    // 첫 쪽에서 머리말(100바이트, 우리 표시 포함) 뒤의 스키마 표를 망가뜨린다.
    let mut bytes = std::fs::read(env.path()).unwrap();
    for byte in bytes.iter_mut().skip(100).take(4096 - 100) {
        *byte = 0xFF;
    }
    std::fs::write(env.path(), &bytes).unwrap();

    let store = CacheStore::open(&env.path(), &options(), &env.clock).unwrap();

    assert_eq!(store.get("k", T0 + 1).unwrap(), None);
    assert_eq!(corrupt_files(env.dir.path()).len(), 1);
}

/// `stall_ms` 멈춘 뒤 시작 시각을 적고 응답 없이 죽는(패닉) 전송.
struct DiesWhileSending {
    clock: FakeClock,
    starts: Rc<RefCell<Vec<i64>>>,
    stall_ms: i64,
}

impl Transport for DiesWhileSending {
    fn send(
        &self,
        _request: &Request,
    ) -> Result<taxsift_ingest_core::http::Response, TransportError> {
        self.clock.advance(self.stall_ms);
        self.starts.borrow_mut().push(self.clock.0.get());
        panic!("전송 중에 프로세스가 죽었다");
    }
}

#[test]
fn a_process_that_dies_while_sending_still_holds_back_the_next_one() {
    let env = Env::new();
    let starts = Rc::new(RefCell::new(Vec::new()));
    let sleeper: Rc<dyn Sleeper> = Rc::new(RecordingSleeper::new(&env.clock));
    let dying = throttled_with(
        &env,
        DiesWhileSending {
            clock: env.clock.clone(),
            starts: Rc::clone(&starts),
            stall_ms: 5_000,
        },
        Source::Nts,
        Duration::from_secs(3),
        Rc::clone(&sleeper),
        budget(&env),
    );
    let died = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = dying.send(&get_request());
    }));
    assert!(died.is_err());
    let next = throttled_with(
        &env,
        StartRecorder {
            clock: env.clock.clone(),
            starts: Rc::clone(&starts),
            latency_ms: 0,
        },
        Source::Nts,
        Duration::from_secs(3),
        sleeper,
        budget(&env),
    );

    next.send(&get_request()).unwrap();

    // 죽은 프로세스는 끝난 시각을 적지 못했다. 보내기 전에 적은 값이 그 요청의 제한 시간까지 덮는다.
    let starts = starts.borrow();
    assert!(starts[1] - starts[0] >= 3_000, "{starts:?}");
}

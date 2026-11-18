//! SQLite 캐시: 저장소, 원천 간격 예약, 클라이언트 통합. 가짜 전송·시계·대기만 쓰고 네트워크와 실제 대기가 없다.

mod support;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use rusqlite::Connection;
use serde_json::{Value, json};
use support::{FakeClock, FakeTransport, RecordingSleeper, response, sample};
use taxsift_ingest_core::cache::{
    CACHE_FILE_NAME, CacheOptions, CacheStore, ClientCache, StoreHandle, ThrottleTransport,
    cache_key, canonical_json, canonical_query, clear, recover,
};
use taxsift_ingest_core::config::{LawOc, resolve_law_oc};
use taxsift_ingest_core::diagnostics::{CacheState, Diagnostics};
use taxsift_ingest_core::http::{Request, RunBudget, Transport, TransportError};
use taxsift_ingest_core::law::LawClient;
use taxsift_ingest_core::model::Source;
use taxsift_ingest_core::nts::{BASE_URL, Group, NtsClient, NtsType, SearchRequest, Sort};
use taxsift_ingest_core::runtime::Sleeper;
use taxsift_ingest_core::{Error, FormatReason};

const T0: i64 = 1_800_000_000_000;
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
const OC: &str = "TEST-OC-9f3a71";
const LAW_BASE: &str = "https://law.test";

fn oc() -> LawOc {
    resolve_law_oc(|k| (k == "LAW_OC").then(|| OC.to_string()), None).unwrap()
}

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
fn garbage_file_is_moved_aside_and_the_cache_is_recreated() {
    let env = Env::new();
    std::fs::write(env.path(), b"this is not a sqlite database at all").unwrap();

    let store = store(&env);

    let moved = env
        .dir
        .path()
        .join(format!("{CACHE_FILE_NAME}.corrupt-{T0}"));
    assert_eq!(
        std::fs::read(&moved).unwrap(),
        b"this is not a sqlite database at all",
        "원본은 지우지 않고 옮겨 둔다"
    );
    store.put("k", b"v", None, T0, HOUR).unwrap();
    assert_eq!(store.get("k", T0 + 1).unwrap().unwrap().body, b"v");
}

#[test]
fn a_database_that_fails_quick_check_is_moved_aside() {
    let env = Env::new();
    {
        let store = store(&env);
        for i in 0..200 {
            store
                .put(&format!("key-{i}"), &[b'x'; 2000], None, T0, HOUR)
                .unwrap();
        }
    }
    // 첫 쪽(헤더) 뒤의 데이터 쪽을 망가뜨린다. 헤더는 멀쩡해서 열리지만 검사에는 걸린다.
    let mut bytes = std::fs::read(env.path()).unwrap();
    assert!(bytes.len() > 20_000, "{}", bytes.len());
    for byte in bytes.iter_mut().skip(8192).take(8192) {
        *byte = 0xFF;
    }
    // WAL에 남은 내용이 덮어쓰지 않도록 본 파일에 모두 반영된 상태에서 시험한다.
    for suffix in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", env.path().display()));
    }
    std::fs::write(env.path(), bytes).unwrap();

    let store = CacheStore::open(&env.path(), &options(), &env.clock).unwrap();

    let moved = env
        .dir
        .path()
        .join(format!("{CACHE_FILE_NAME}.corrupt-{T0}"));
    assert!(moved.exists(), "손상된 파일을 옮기지 않았다");
    assert_eq!(store.get("key-0", T0 + 1).unwrap(), None);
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
    assert!(store.reserve_slot("law.go.kr", T0, 2000).is_err());
    assert_eq!(store.get("k", T0 + 1).unwrap().unwrap().body, b"v");
}

// ---------- 간격 예약 ----------

#[test]
fn two_stores_on_one_file_get_spaced_slots_per_source() {
    let env = Env::new();
    let process_a = store(&env);
    let process_b = store(&env);

    assert_eq!(process_a.reserve_slot("law.go.kr", T0, 2000).unwrap(), T0);
    assert_eq!(
        process_b.reserve_slot("law.go.kr", T0, 2000).unwrap(),
        T0 + 2000
    );
    assert_eq!(
        process_a.reserve_slot("law.go.kr", T0, 2000).unwrap(),
        T0 + 4000
    );
    // 다른 원천은 따로 센다.
    assert_eq!(
        process_b
            .reserve_slot("taxlaw.nts.go.kr", T0, 3000)
            .unwrap(),
        T0
    );
}

#[test]
fn a_slot_is_never_earlier_than_now() {
    let env = Env::new();
    let store = store(&env);
    store.reserve_slot("law.go.kr", T0, 2000).unwrap();

    assert_eq!(
        store.reserve_slot("law.go.kr", T0 + 10_000, 2000).unwrap(),
        T0 + 10_000
    );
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
fn a_locked_store_falls_back_to_in_process_spacing_and_is_reported_unavailable() {
    let env = Env::new();
    let _ = store(&env); // 파일과 표를 만들어 둔다.
    let blocker = Connection::open(env.path()).unwrap();
    blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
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

#[test]
fn canonical_query_sorts_pairs_and_escapes_separators() {
    assert_eq!(
        canonical_query(&[("z", "1"), ("a", "2")]),
        canonical_query(&[("a", "2"), ("z", "1")])
    );
    // 값 안의 `&`나 `=`가 다른 쌍처럼 읽히지 않는다.
    assert_ne!(
        canonical_query(&[("a", "1&b=2")]),
        canonical_query(&[("a", "1"), ("b", "2")])
    );
    assert_eq!(
        canonical_query(&[("q", "상속세 및")]),
        "q=%EC%83%81%EC%86%8D%EC%84%B8%20%EB%B0%8F"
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
        .get_by_id(id, 20_000, 0)
        .unwrap();

    env.next_run();
    env.clock.advance(7 * DAY - 1);
    let still = nts_client(&env, false, &[]);
    still.get_by_id(id, 20_000, 0).unwrap();
    assert_eq!(env.state(), CacheState::Hit);

    env.next_run();
    env.clock.advance(1);
    let expired = nts_client(&env, false, &[&body]);
    expired.get_by_id(id, 20_000, 0).unwrap();
    assert_eq!(sent(&expired), 1);
}

#[test]
fn nts_detail_is_not_cached_under_the_one_hour_search_ttl() {
    let mut env = Env::new();
    let body = sample("source-samples/detail-advance-ruling.response.json");
    nts_client(&env, false, &[&body])
        .get_by_id("200000000000024111", 20_000, 0)
        .unwrap();

    env.next_run();
    env.clock.advance(2 * HOUR);
    let later = nts_client(&env, false, &[]);
    later.get_by_id("200000000000024111", 20_000, 0).unwrap();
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
    let first = nts_client(&env, false, &[&missing]).get_by_id(id, 20_000, 0);
    assert!(matches!(first, Err(Error::NotFound { .. })), "{first:?}");

    env.next_run();
    let again = nts_client(&env, false, &[&missing]);
    assert!(again.get_by_id(id, 20_000, 0).is_err());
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
fn a_garbage_cache_file_is_recovered_and_the_command_still_caches() {
    let mut env = Env::new();
    std::fs::write(env.path(), b"garbage").unwrap();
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

// ---------- 법령 클라이언트 ----------

fn ok_json(body: &str) -> Result<taxsift_ingest_core::http::Response, TransportError> {
    Ok(response(200, Some("application/json;charset=UTF-8"), body))
}

fn law_client(env: &Env, bypass: bool, bodies: &[String]) -> LawClient<FakeTransport> {
    LawClient::new(
        FakeTransport::new(bodies.iter().map(|b| ok_json(b)).collect()),
        LAW_BASE,
        oc(),
    )
    .with_cache(env.cache(bypass))
}

fn law_sent(client: &LawClient<FakeTransport>) -> usize {
    client.transport().requests.borrow().len()
}

fn law_search_body() -> String {
    sample("law-samples/search-law.response.json")
}

/// 원천이 `법령상세링크`에 요청한 인증키를 되돌려 보낸 응답(law-interface.md 3절, 실측).
fn with_echoed_oc(body: &str) -> String {
    let echoed = body.replace("OC=***", &format!("OC={OC}"));
    assert!(echoed.contains(OC), "표본에 OC 링크가 있어야 한다");
    echoed
}

#[test]
fn law_search_second_call_is_a_cache_hit_and_lives_one_hour() {
    let mut env = Env::new();
    let body = law_search_body();
    let first = law_client(&env, false, std::slice::from_ref(&body))
        .search("상속세 및 증여세법", 1, 10)
        .unwrap();

    env.next_run();
    env.clock.advance(HOUR - 1);
    let hit = law_client(&env, false, &[]);
    assert_eq!(hit.search("상속세 및 증여세법", 1, 10).unwrap(), first);
    assert_eq!(law_sent(&hit), 0);
    assert_eq!(env.state(), CacheState::Hit);

    env.next_run();
    env.clock.advance(1);
    let expired = law_client(&env, false, &[body]);
    expired.search("상속세 및 증여세법", 1, 10).unwrap();
    assert_eq!(law_sent(&expired), 1);
}

#[test]
fn law_current_text_and_version_list_live_one_day_each() {
    let mut env = Env::new();
    let doc = sample("law-samples/get-eflaw-id.response.json");
    let list = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/law/eflaw-list-001561.json"),
    )
    .unwrap();
    law_client(&env, false, &[doc.clone(), list.clone()])
        .get("001561", None)
        .unwrap();

    env.next_run();
    env.clock.advance(DAY - 1);
    let hit = law_client(&env, false, &[]);
    hit.get("001561", None).unwrap();
    assert_eq!(law_sent(&hit), 0);
    assert_eq!(env.state(), CacheState::Hit);

    env.next_run();
    env.clock.advance(1);
    let expired = law_client(&env, false, &[doc, list]);
    expired.get("001561", None).unwrap();
    assert_eq!(
        law_sent(&expired),
        2,
        "본문과 시행본 목록 모두 하루 뒤 만료"
    );
}

#[test]
fn law_version_list_alone_expiring_makes_the_run_partial() {
    // 검색(1시간)과 전문(1일)의 TTL이 다르다는 것을 한 실행의 `partial`로 확인한다.
    let mut env = Env::new();
    let doc = sample("law-samples/get-eflaw-id.response.json");
    let list = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/law/eflaw-list-001561.json"),
    )
    .unwrap();
    law_client(&env, false, &[doc, list])
        .get("001561", None)
        .unwrap();
    law_client(&env, false, &[law_search_body()])
        .search("상속세 및 증여세법", 1, 10)
        .unwrap();

    env.next_run();
    env.clock.advance(2 * HOUR);
    let client = law_client(&env, false, &[law_search_body()]);
    client.get("001561", None).unwrap();
    assert_eq!(env.state(), CacheState::Hit, "전문은 하루");
    client.search("상속세 및 증여세법", 1, 10).unwrap();
    assert_eq!(env.state(), CacheState::Partial, "검색은 한 시간이라 만료");
}

#[test]
fn law_keys_differ_by_endpoint_and_every_query_parameter() {
    let env = Env::new();
    let body = law_search_body();
    let client = law_client(&env, false, &vec![body.clone(); 4]);
    client.search("상속세", 1, 10).unwrap();
    client.search("상속세", 2, 10).unwrap();
    client.search("상속세", 1, 20).unwrap();
    client.search("증여세", 1, 10).unwrap();
    assert_eq!(law_sent(&client), 4);
    client.search("상속세", 1, 10).unwrap();
    client.search("증여세", 1, 10).unwrap();
    assert_eq!(law_sent(&client), 4);
}

#[test]
fn law_key_ignores_the_oc_so_different_keys_share_the_cache() {
    let mut env = Env::new();
    let body = law_search_body();
    law_client(&env, false, &[body])
        .search("상속세", 1, 10)
        .unwrap();

    env.next_run();
    let other_oc = resolve_law_oc(
        |k| (k == "LAW_OC").then(|| "ANOTHER-OC-1".to_string()),
        None,
    )
    .unwrap();
    let other =
        LawClient::new(FakeTransport::new(vec![]), LAW_BASE, other_oc).with_cache(env.cache(false));
    other.search("상속세", 1, 10).unwrap();
    assert_eq!(env.state(), CacheState::Hit);
}

#[test]
fn law_failures_are_not_cached() {
    let env = Env::new();
    let cases: Vec<(u16, &str, String)> = vec![
        (
            200,
            "application/json",
            sample("law-samples/error-auth-failed.response.json"),
        ),
        (
            200,
            "application/json",
            sample("law-samples/error-oc-unknown.response.json"),
        ),
        (
            200,
            "text/html",
            sample("law-samples/error-html-page.response.html"),
        ),
        (503, "text/html", "busy".to_string()),
        (200, "application/json", "not json".to_string()),
    ];
    for (status, content_type, body) in cases {
        let client = LawClient::new(
            FakeTransport::new(vec![Ok(response(status, Some(content_type), &body))]),
            LAW_BASE,
            oc(),
        )
        .with_cache(env.cache(false));
        assert!(
            client.search("상속세", 1, 10).is_err(),
            "{status} {content_type}"
        );
    }
    assert_eq!(entry_count(&env.path()), 0);
}

#[test]
fn law_transport_errors_are_not_cached() {
    let env = Env::new();
    let client = LawClient::new(
        FakeTransport::new(vec![Err(TransportError::Connect)]),
        LAW_BASE,
        oc(),
    )
    .with_cache(env.cache(false));
    assert!(client.search("상속세", 1, 10).is_err());
    assert_eq!(entry_count(&env.path()), 0);
}

#[test]
fn law_oc_never_appears_in_any_stored_key_body_or_content_type() {
    let env = Env::new();
    let body = with_echoed_oc(&law_search_body());
    let list = echoed_version_list();
    let doc = sample("law-samples/get-eflaw-id.response.json");
    let client = LawClient::new(FakeTransport::new(vec![ok_json(&body)]), LAW_BASE, oc())
        .with_cache(env.cache(false));
    client.search("상속세 및 증여세법", 1, 10).unwrap();
    // 전문 조회가 시행본 목록까지 저장하게 한다.
    let get_client = LawClient::new(
        FakeTransport::new(vec![ok_json(&doc), ok_json(&list)]),
        LAW_BASE,
        oc(),
    )
    .with_cache(env.cache(false));
    get_client.get("001561", None).unwrap();

    assert_eq!(entry_count(&env.path()), 3);
    assert_oc_absent_from_storage(&env.path());
}

/// 시행본 목록 fixture의 모든 행 `법령상세링크`에 요청한 인증키가 되돌아온 응답.
fn echoed_version_list() -> String {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/law/eflaw-list-001561.json");
    let mut list: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    for row in list["LawSearch"]["law"].as_array_mut().unwrap() {
        row["법령상세링크"] = json!(format!("/DRF/lawService.do?OC={OC}&target=eflaw"));
    }
    let text = list.to_string();
    assert!(text.contains(OC));
    text
}

fn assert_oc_absent_from_storage(path: &Path) {
    let conn = Connection::open(path).unwrap();
    let mut stmt = conn
        .prepare("SELECT key, body, content_type FROM entries")
        .unwrap();
    let rows: Vec<(String, Vec<u8>, Option<String>)> = stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(!rows.is_empty());
    for (key, body, content_type) in &rows {
        assert!(!key.contains(OC), "키에 OC: {key}");
        assert!(!contains(body, OC.as_bytes()), "본문에 OC: {key}");
        assert!(
            !content_type.as_deref().unwrap_or_default().contains(OC),
            "Content-Type에 OC"
        );
    }
    // 표의 열만이 아니라 디스크의 파일 바이트에도 없어야 한다(WAL 포함).
    for suffix in ["", "-wal", "-shm"] {
        let file = PathBuf::from(format!("{}{suffix}", path.display()));
        if let Ok(bytes) = std::fs::read(&file) {
            assert!(!contains(&bytes, OC.as_bytes()), "{}에 OC", file.display());
        }
    }
    // 간격 표에도 원천 이름만 있다.
    let sources: Vec<String> = conn
        .prepare("SELECT source FROM throttle")
        .map(|mut s| {
            s.query_map([], |r| r.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect()
        })
        .unwrap_or_default();
    assert!(sources.iter().all(|s| !s.contains(OC)));
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn echoed_oc_links_are_redacted_in_the_stored_body_and_the_hit_still_works() {
    let mut env = Env::new();
    let body = with_echoed_oc(&law_search_body());
    let first = law_client(&env, false, &[body])
        .search("상속세 및 증여세법", 1, 10)
        .unwrap();

    let conn = Connection::open(env.path()).unwrap();
    let stored: Vec<u8> = conn
        .query_row("SELECT body FROM entries", [], |r| r.get(0))
        .unwrap();
    let stored = String::from_utf8(stored).unwrap();
    assert!(stored.contains("OC=***"), "링크의 키는 가린다");
    assert!(!stored.contains(OC));

    env.next_run();
    let hit = law_client(&env, false, &[]);
    assert_eq!(hit.search("상속세 및 증여세법", 1, 10).unwrap(), first);
    assert_eq!(env.state(), CacheState::Hit);
}

#[test]
fn a_body_that_carries_the_oc_outside_a_link_is_not_stored_and_stays_rejected() {
    let mut env = Env::new();
    let mut value: Value = serde_json::from_str(&law_search_body()).unwrap();
    value["LawSearch"]["law"][0]["법령명한글"] = json!(format!("상속세 {OC}"));
    let tainted = value.to_string();
    let first = law_client(&env, false, std::slice::from_ref(&tainted)).search("상속세", 1, 10);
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
    let again = law_client(&env, false, &[tainted]);
    assert!(again.search("상속세", 1, 10).is_err());
    assert_eq!(
        law_sent(&again),
        1,
        "OC가 든 본문은 저장하지 않으므로 다시 받아 같은 판정을 한다"
    );
    assert_eq!(entry_count(&env.path()), 0);
}

#[test]
fn law_bypass_still_writes() {
    let mut env = Env::new();
    let body = law_search_body();
    law_client(&env, true, std::slice::from_ref(&body))
        .search("상속세", 1, 10)
        .unwrap();
    assert_eq!(env.state(), CacheState::Bypass);

    env.next_run();
    let hit = law_client(&env, false, &[]);
    hit.search("상속세", 1, 10).unwrap();
    assert_eq!(env.state(), CacheState::Hit);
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
fn law_response_with_an_unexpected_structure_is_not_cached() {
    let mut env = Env::new();
    let mut value: Value = serde_json::from_str(&law_search_body()).unwrap();
    value["LawSearch"]["law"][0]
        .as_object_mut()
        .unwrap()
        .remove("법령ID");
    let bad = value.to_string();
    let first = law_client(&env, false, std::slice::from_ref(&bad)).search("상속세", 1, 10);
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
    let again = law_client(&env, false, std::slice::from_ref(&bad));
    assert!(again.search("상속세", 1, 10).is_err());
    assert_eq!(law_sent(&again), 1);
    assert_eq!(env.state(), CacheState::Miss);
    assert_eq!(entry_count(&env.path()), 0);
}

#[test]
fn nts_detail_that_fails_to_parse_is_not_cached() {
    let mut env = Env::new();
    let bad = r#"{"status":"SUCCESS","data":{"ASIQTB002PR01":{"dcmDVO":{"ntstDcmId":"1"}}}}"#;
    assert!(
        nts_client(&env, false, &[bad])
            .get_by_id("1", 20_000, 0)
            .is_err()
    );
    env.next_run();
    let again = nts_client(&env, false, &[bad]);
    assert!(again.get_by_id("1", 20_000, 0).is_err());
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
fn a_slot_past_the_run_deadline_ends_as_budget_exceeded_without_waiting_or_reserving() {
    let env = Env::new();
    // 다른 프로세스가 61초 뒤로 예약해 둔 상태. 이번 실행의 마감(60초) 뒤지만 있을 수 있는 예약이다.
    let other = store(&env);
    other.reserve_slot("law.go.kr", T0 + 59_000, 2000).unwrap();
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
        other.reserve_slot("law.go.kr", T0, 2000).unwrap(),
        T0 + 61_000,
        "쓰지 않을 슬롯으로 예약을 더 밀지 않는다"
    );
}

#[test]
fn reserve_slot_before_refuses_a_slot_past_the_deadline_and_leaves_the_row_alone() {
    let env = Env::new();
    let store = store(&env);
    store.reserve_slot("law.go.kr", T0 + 59_000, 2000).unwrap();

    assert_eq!(
        store
            .reserve_slot_before("law.go.kr", T0, 2000, T0 + 60_000)
            .unwrap(),
        None
    );
    assert_eq!(
        store
            .reserve_slot_before("law.go.kr", T0, 2000, T0 + 2 * MINUTE)
            .unwrap(),
        Some(T0 + 61_000)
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
    store(&env)
        .reserve_slot("law.go.kr", T0 + 2000, 2000)
        .unwrap();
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

// ---------- C1·C2: 해석을 끝까지 통과한 응답만 저장한다 ----------

fn eflaw_list(total: &str) -> String {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/law/eflaw-list-001561.json");
    let mut list: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    list["LawSearch"]["totalCnt"] = json!(total);
    list.to_string()
}

#[test]
fn a_repeated_version_list_page_is_not_cached() {
    let env = Env::new();
    let doc = sample("law-samples/get-eflaw-id.response.json");
    // 전체 10건이라 둘째 쪽을 요청하는데, 둘째 쪽이 첫 쪽의 반복이다.
    let list = eflaw_list("10");
    let client = law_client(&env, false, &[doc, list.clone(), list]);

    let result = client.get("001561", Some("2023-06-01"));

    assert!(
        matches!(
            result,
            Err(Error::SourceFormat {
                reason: FormatReason::UnexpectedStructure,
                ..
            })
        ),
        "{result:?}"
    );
    // 현행 전문만 저장된다. 목록은 전체 판정을 통과한 뒤에 한꺼번에 저장하므로, 반복 판정에 걸린
    // 목록은 앞쪽도 저장하지 않는다(다음 실행이 그 쪽을 캐시에서 읽고 같은 자리에서 다시 실패하지 않게).
    assert_eq!(entry_count(&env.path()), 1);
}

#[test]
fn a_current_document_for_another_law_is_not_cached_by_the_as_of_lookup() {
    let env = Env::new();
    let mut doc: Value =
        serde_json::from_str(&sample("law-samples/get-eflaw-id.response.json")).unwrap();
    doc["법령"]["기본정보"]["법령ID"] = json!("999999");
    let client = law_client(
        &env,
        false,
        &[
            doc.to_string(),
            eflaw_list("4"),
            sample("law-samples/get-eflaw-mst-efyd.response.json"),
        ],
    );

    let result = client.get("001561", Some("2023-06-01"));

    assert!(
        matches!(
            result,
            Err(Error::SourceFormat {
                reason: FormatReason::UnexpectedStructure,
                ..
            })
        ),
        "요청한 법령ID와 다른 전문은 거절한다: {result:?}"
    );
    assert_eq!(entry_count(&env.path()), 0);
}

// ---------- D: 인증키 ----------

/// 검색 표본에서 출력에 쓰이지 않는 칸(`비고`)에 값을 넣은 응답 본문 텍스트.
fn search_with_unused_field(raw_json_string: &str) -> String {
    let mut value: Value = serde_json::from_str(&law_search_body()).unwrap();
    value["LawSearch"]["비고"] = json!("@@");
    value
        .to_string()
        .replace("\"@@\"", &format!("\"{raw_json_string}\""))
}

#[test]
fn a_key_hidden_in_an_unused_field_by_any_encoding_is_never_stored() {
    let forms = [
        ("raw", OC.to_string()),
        ("json unicode escape", "\\u0054EST-OC-9f3a71".to_string()),
        ("percent upper", "TEST%2DOC%2D9f3a71".to_string()),
        ("percent lower", "TEST%2dOC%2d9f3a71".to_string()),
        (
            "percent in a link",
            "/x?a=1&b=%54EST%2DOC-9f3a71".to_string(),
        ),
    ];
    for (name, form) in forms {
        let env = Env::new();
        let body = search_with_unused_field(&form);
        let client = law_client(&env, false, std::slice::from_ref(&body));

        let result = client.search("상속세", 1, 10);

        assert!(
            result.is_ok(),
            "{name}: 출력과 무관한 칸이라 조회는 성공한다: {result:?}"
        );
        assert_eq!(
            entry_count(&env.path()),
            0,
            "{name}: 키가 든 본문은 저장하지 않는다"
        );
    }
}

#[test]
fn a_key_used_as_an_object_key_is_never_stored() {
    let env = Env::new();
    let mut value: Value = serde_json::from_str(&law_search_body()).unwrap();
    value["LawSearch"][format!("x{OC}")] = json!("y");
    let body = value.to_string();

    law_client(&env, false, &[body])
        .search("상속세", 1, 10)
        .unwrap();

    assert_eq!(entry_count(&env.path()), 0);
}

#[test]
fn an_encoded_key_in_an_output_field_is_rejected_like_a_raw_one() {
    for form in ["TEST%2DOC%2D9f3a71", "TEST%2dOC%2d9f3a71", "TEST-OC-9f3a71"] {
        let env = Env::new();
        let mut value: Value = serde_json::from_str(&law_search_body()).unwrap();
        value["LawSearch"]["law"][0]["법령명한글"] = json!(format!("상속세 {form}"));
        let result = law_client(&env, false, &[value.to_string()]).search("상속세", 1, 10);
        assert!(
            matches!(result, Err(Error::SourceFormat { .. })),
            "{form}: {result:?}"
        );
        assert_eq!(entry_count(&env.path()), 0, "{form}");
    }
}

#[test]
fn an_encoded_key_in_an_error_response_is_blanked_from_the_error() {
    let env = Env::new();
    let mut value: Value =
        serde_json::from_str(&sample("law-samples/error-auth-failed.response.json")).unwrap();
    value["result"] = json!("사용자 정보 검증에 실패 TEST%2DOC%2D9f3a71");
    value["msg"] = json!("TEST%2dOC%2d9f3a71 확인");
    let result = law_client(&env, false, &[value.to_string()]).search("상속세", 1, 10);

    let Err(error) = result else {
        panic!("인증 오류여야 한다")
    };
    let shown = format!("{error:?}");
    assert!(!shown.contains("%2D") && !shown.contains("%2d"), "{shown}");
    match error {
        Error::SourceAuth {
            source_result,
            source_message,
        } => {
            assert_eq!(source_result, "");
            assert_eq!(source_message, None);
        }
        other => panic!("{other:?}"),
    }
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
        ("application/json; secret=TEST-OC-9f3a71x".into(), None),
        (long_param, None),
        ("application/json; charset=UTF-8; foo=bar".into(), None),
    ];
    for (content_type, expected) in cases {
        let env = Env::new();
        let client = LawClient::new(
            FakeTransport::new(vec![Ok(response(
                200,
                Some(&content_type),
                &law_search_body(),
            ))]),
            LAW_BASE,
            oc(),
        )
        .with_cache(env.cache(false));
        client.search("상속세", 1, 10).unwrap();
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
    std::fs::write(env.path(), b"garbage").unwrap();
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
    std::fs::write(env.path(), b"garbage again").unwrap();

    let _store = store(&env);

    assert_eq!(std::fs::read(&taken).unwrap(), b"keep me");
    let others: Vec<_> = corrupt_files(env.dir.path())
        .into_iter()
        .filter(|p| *p != taken)
        .collect();
    assert_eq!(others.len(), 1, "{others:?}");
    assert_eq!(std::fs::read(&others[0]).unwrap(), b"garbage again");
}

#[test]
fn recovery_takes_the_lock_file_in_the_cache_directory() {
    let env = Env::new();
    std::fs::write(env.path(), b"garbage").unwrap();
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
    // 슬롯까지만 기다리고 바로 보낸다(이중 대기가 없다): 시작 간격이 정확히 3초다.
    assert!(starts.windows(2).all(|p| p[1] - p[0] == 3000), "{starts:?}");
}

// ========== 2회차 리뷰 ==========

/// 같은 파일에 쓰기 잠금이 걸려 있는지(다른 연결이 `BEGIN IMMEDIATE` 중인지)로 읽은 때를 가리는 시계.
/// 잠금 안에서 읽으면 `inside`, 밖에서 읽으면 `outside`를 돌려준다. 잠금을 기다리는 사이 시간이 흐른 것을 흉내 낸다.
struct LockProbeClock {
    path: PathBuf,
    inside: i64,
    outside: i64,
}

impl taxsift_ingest_core::runtime::Clock for LockProbeClock {
    fn now_ms(&self) -> i64 {
        if !self.path.exists() {
            return self.outside;
        }
        let probe = Connection::open(&self.path).unwrap();
        probe.busy_timeout(Duration::ZERO).unwrap();
        match probe.execute_batch("BEGIN IMMEDIATE") {
            Ok(()) => {
                probe.execute_batch("ROLLBACK").unwrap();
                self.outside
            }
            Err(_) => self.inside,
        }
    }
}

fn throttle_row(path: &Path, source: &str) -> i64 {
    Connection::open(path)
        .unwrap()
        .query_row(
            "SELECT next_allowed_ms FROM throttle WHERE source = ?1",
            [source],
            |r| r.get(0),
        )
        .unwrap()
}

#[test]
fn the_slot_is_reserved_with_the_time_read_after_taking_the_write_lock() {
    let env = Env::new();
    let _create = store(&env);
    // 잠금을 기다리는 동안 5초가 흘렀다: 잠금 밖에서 읽으면 T0, 잠금 안에서 읽으면 T0+5초.
    let clock: Rc<dyn taxsift_ingest_core::runtime::Clock> = Rc::new(LockProbeClock {
        path: env.path(),
        inside: T0 + 5_000,
        outside: T0,
    });
    let t = ThrottleTransport::new(
        FakeTransport::new(vec![ok()]),
        Source::Nts,
        Duration::from_secs(3),
        env.handle(),
        Rc::clone(&clock),
        Rc::new(RecordingSleeper::new(&env.clock)),
        Rc::clone(&env.diagnostics),
        Rc::new(RunBudget::standard(clock)),
    );

    t.send(&get_request()).unwrap();

    // 과거 시각(T0)으로 예약하면 다음 허용 시각이 T0+3초가 되어 다른 프로세스가 곧바로 보낼 수 있다.
    assert_eq!(
        throttle_row(&env.path(), "taxlaw.nts.go.kr"),
        T0 + 5_000 + 3_000
    );
}

#[test]
fn a_reservation_beyond_any_possible_run_is_treated_as_a_clock_rollback() {
    let env = Env::new();
    // 시계가 하루 뒤로 돌아갔다: 앞서 적은 다음 허용 시각이 지금보다 하루 뒤에 남았다.
    store(&env)
        .reserve_slot("law.go.kr", T0 + DAY, 2000)
        .unwrap();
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
    assert_eq!(throttle_row(&env.path(), "law.go.kr"), T0 + 2000);
}

#[test]
fn a_held_recovery_lock_makes_the_cache_unavailable_instead_of_waiting() {
    let env = Env::new();
    std::fs::write(env.path(), b"garbage").unwrap();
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
    assert_eq!(
        std::fs::read(env.path()).unwrap(),
        b"garbage",
        "남의 복구를 건드리지 않는다"
    );
}

#[test]
fn a_numeric_key_in_a_number_field_is_never_stored() {
    let numeric = "73519284";
    let env = Env::new();
    let mut body: Value = serde_json::from_str(&law_search_body()).unwrap();
    body["LawSearch"]["비고"] = json!(73_519_284_u64);
    let client = LawClient::new(
        FakeTransport::new(vec![ok_json(&body.to_string())]),
        LAW_BASE,
        resolve_law_oc(|k| (k == "LAW_OC").then(|| numeric.to_string()), None).unwrap(),
    )
    .with_cache(env.cache(false));

    let _ = client.search("상속세 및 증여세법", 1, 10);

    assert_eq!(entry_count(&env.path()), 0);
    let bytes = std::fs::read(env.path()).unwrap_or_default();
    assert!(!String::from_utf8_lossy(&bytes).contains(numeric));
}

#[test]
fn a_doubly_percent_encoded_key_is_never_stored() {
    let env = Env::new();
    let client = law_client(
        &env,
        false,
        &[search_with_unused_field("TEST%252DOC%252D9f3a71")],
    );

    let _ = client.search("상속세 및 증여세법", 1, 10);

    assert_eq!(entry_count(&env.path()), 0);
}

#[test]
fn the_as_of_lookup_stores_the_current_document_only_if_a_plain_get_could_use_it() {
    let env = Env::new();
    let mut doc: Value =
        serde_json::from_str(&sample("law-samples/get-eflaw-id.response.json")).unwrap();
    // 이름은 있지만 조문이 없는 현행 전문: 기준일 조회는 이름만 쓰므로 계속되지만, 같은 키를 읽는
    // 현행 `law get`은 이 본문으로 성공할 수 없다.
    doc["법령"].as_object_mut().unwrap().remove("조문");
    let client = law_client(
        &env,
        false,
        &[
            doc.to_string(),
            eflaw_list("4"),
            sample("law-samples/get-eflaw-mst-efyd.response.json"),
        ],
    );

    assert!(client.get("001561", Some("2023-06-01")).is_ok());

    // 시행본 목록과 기준일 전문만 저장한다.
    assert_eq!(entry_count(&env.path()), 2);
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
fn an_existing_database_without_incremental_vacuum_is_migrated_on_open() {
    let env = Env::new();
    {
        let old = Connection::open(env.path()).unwrap();
        old.execute_batch(
            "CREATE TABLE placeholder (x INTEGER); INSERT INTO placeholder VALUES (1);",
        )
        .unwrap();
        let mode: i64 = old
            .query_row("PRAGMA auto_vacuum", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, 0);
    }

    let _store = store(&env);

    let mode: i64 = Connection::open(env.path())
        .unwrap()
        .query_row("PRAGMA auto_vacuum", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode, 2, "INCREMENTAL");
}

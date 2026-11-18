//! SQLite 캐시: 저장소, 원천 간격 예약, 클라이언트 통합. 가짜 전송·시계·대기만 쓰고 네트워크와 실제 대기가 없다.

mod support;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use rusqlite::Connection;
use serde_json::{Value, json};
use support::{FakeClock, FakeTransport, RecordingSleeper, response, sample};
use taxsift_ingest_core::cache::{
    CACHE_FILE_NAME, CacheOptions, CacheStore, ClientCache, StoreHandle, ThrottleTransport,
    cache_key, canonical_json, canonical_query, clear,
};
use taxsift_ingest_core::config::{LawOc, resolve_law_oc};
use taxsift_ingest_core::diagnostics::{CacheState, Diagnostics};
use taxsift_ingest_core::http::{Request, Transport, TransportError};
use taxsift_ingest_core::law::LawClient;
use taxsift_ingest_core::model::Source;
use taxsift_ingest_core::nts::{BASE_URL, Group, NtsClient, NtsType, SearchRequest, Sort};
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

#[test]
fn oldest_entries_are_evicted_down_to_ninety_percent_of_the_cap() {
    let env = Env::new();
    let small = CacheOptions {
        cap_bytes: 1000,
        busy_timeout: Duration::ZERO,
    };
    let store = CacheStore::open(&env.path(), &small, &env.clock).unwrap();
    // 항목마다 키와 본문을 합쳐 약 290바이트다.
    let body = [b'x'; 280];
    for (i, key) in ["a", "b", "c"].iter().enumerate() {
        store.put(key, &body, None, T0 + i as i64, DAY).unwrap();
    }
    for key in ["a", "b", "c"] {
        assert!(
            store.get(key, T0 + 10).unwrap().is_some(),
            "{key}: 상한 이하라 그대로"
        );
    }

    store.put("d", &body, None, T0 + 3, DAY).unwrap();

    assert!(
        store.get("a", T0 + 10).unwrap().is_none(),
        "가장 오래된 항목이 지워진다"
    );
    for key in ["b", "c", "d"] {
        assert!(store.get(key, T0 + 10).unwrap().is_some(), "{key}");
    }
}

#[test]
fn eviction_goes_down_to_ninety_percent_not_just_under_the_cap() {
    let env = Env::new();
    let small = CacheOptions {
        cap_bytes: 1000,
        busy_timeout: Duration::ZERO,
    };
    let store = CacheStore::open(&env.path(), &small, &env.clock).unwrap();
    // 항목마다 약 320바이트라 넷이면 1280이다. 하나만 지우면 960으로 상한 아래지만 90 %(900)를 넘는다.
    for (i, key) in ["a", "b", "c", "d"].iter().enumerate() {
        store
            .put(key, &[b'x'; 319], None, T0 + i as i64, DAY)
            .unwrap();
    }

    assert!(store.get("a", T0 + 10).unwrap().is_none());
    assert!(
        store.get("b", T0 + 10).unwrap().is_none(),
        "90 % 이하가 될 때까지 더 지운다"
    );
    assert!(store.get("c", T0 + 10).unwrap().is_some());
    assert!(store.get("d", T0 + 10).unwrap().is_some());
}

#[test]
fn eviction_removes_as_many_oldest_entries_as_needed() {
    let env = Env::new();
    let small = CacheOptions {
        cap_bytes: 1000,
        busy_timeout: Duration::ZERO,
    };
    let store = CacheStore::open(&env.path(), &small, &env.clock).unwrap();
    for (i, key) in ["a", "b", "c", "d"].iter().enumerate() {
        store
            .put(key, &[b'x'; 200], None, T0 + i as i64, DAY)
            .unwrap();
    }
    // 큰 항목 하나가 들어와 합계가 상한을 크게 넘는다. 90%(900) 이하가 될 때까지 오래된 순으로 지운다.
    store.put("big", &[b'y'; 600], None, T0 + 10, DAY).unwrap();

    assert!(store.get("big", T0 + 20).unwrap().is_some());
    assert!(store.get("a", T0 + 20).unwrap().is_none());
    assert!(store.get("b", T0 + 20).unwrap().is_none());
    assert!(store.get("c", T0 + 20).unwrap().is_none());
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

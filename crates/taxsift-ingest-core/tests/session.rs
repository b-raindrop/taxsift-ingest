//! `Session`이 전송 wrapper를 예산 → 재시도 → 간격 순서로 조립하는지 확인한다. 실제로 자지 않는다.

mod support;

use std::rc::Rc;
use std::time::Duration;

use support::{FakeClock, FakeTransport, FixedJitter, RecordingSleeper, response};
use taxsift_ingest_core::cache::{CACHE_FILE_NAME, CacheOptions};
use taxsift_ingest_core::diagnostics::CacheState;
use taxsift_ingest_core::http::{Request, Response, Transport, TransportError};
use taxsift_ingest_core::model::Source;
use taxsift_ingest_core::session::Session;

const T0: i64 = 1_800_000_000_000;

fn ok() -> Result<Response, TransportError> {
    Ok(response(200, Some("application/json"), "{}"))
}

fn status(code: u16) -> Result<Response, TransportError> {
    Ok(response(code, Some("text/plain"), ""))
}

fn session(dir: &tempfile::TempDir, clock: &FakeClock, sleeper: &RecordingSleeper) -> Session {
    Session::new(
        Rc::new(clock.clone()),
        Rc::new(clock.clone()),
        Rc::new(sleeper.clone()),
        Rc::new(FixedJitter::new(1.0)),
        Some(dir.path().join(CACHE_FILE_NAME)),
        CacheOptions {
            busy_timeout: Duration::ZERO,
            ..CacheOptions::default()
        },
    )
}

fn req() -> Request {
    Request::get("https://example.test/x")
}

#[test]
fn every_retry_attempt_is_throttled_and_counted() {
    let dir = tempfile::tempdir().unwrap();
    let clock = FakeClock::at(T0);
    let sleeper = RecordingSleeper::new(&clock);
    let session = session(&dir, &clock, &sleeper);
    let transport = session.transport(
        FakeTransport::new(vec![status(503), ok()]),
        Source::Law,
        Duration::from_secs(2),
    );

    assert_eq!(transport.send(&req()).unwrap().status, 200);

    // 첫 시도는 바로 나가고(슬롯 T0), 1초 백오프 뒤의 재시도는 슬롯(T0+2초)까지 1초를 더 기다린다.
    assert_eq!(sleeper.millis(), vec![1000, 1000]);
    let snapshot = session.snapshot();
    assert_eq!((snapshot.requests, snapshot.retries), (2, 1));
}

#[test]
fn both_sources_spend_one_budget() {
    let dir = tempfile::tempdir().unwrap();
    let clock = FakeClock::at(T0);
    let sleeper = RecordingSleeper::new(&clock);
    let session = session(&dir, &clock, &sleeper);
    let nts = session.transport(
        FakeTransport::new((0..15).map(|_| ok()).collect()),
        Source::Nts,
        Duration::ZERO,
    );
    let law = session.transport(
        FakeTransport::new((0..15).map(|_| ok()).collect()),
        Source::Law,
        Duration::ZERO,
    );
    for _ in 0..15 {
        nts.send(&req()).unwrap();
        law.send(&req()).unwrap();
    }
    assert_eq!(nts.send(&req()), Err(TransportError::BudgetExceeded));
    assert_eq!(session.snapshot().requests, 30);
}

#[test]
fn elapsed_and_retrieved_at_follow_the_clock_when_nothing_was_read() {
    let dir = tempfile::tempdir().unwrap();
    let clock = FakeClock::at(T0);
    let sleeper = RecordingSleeper::new(&clock);
    let session = session(&dir, &clock, &sleeper);

    clock.advance(1234);

    assert_eq!(session.elapsed_ms(), 1234);
    assert_eq!(session.retrieved_at_ms(), T0 + 1234);
    assert_eq!(session.snapshot().cache, CacheState::None);
}

// Windows는 아직 간격 파일 경로를 보지 않아 캐시 위치가 없어도 `unavailable`이 되지 않는다(#39에서 이 cfg를 지운다).
#[cfg(unix)]
#[test]
fn no_cache_path_reports_unavailable_through_the_client_cache() {
    let clock = FakeClock::at(T0);
    let sleeper = RecordingSleeper::new(&clock);
    let session = Session::new(
        Rc::new(clock.clone()),
        Rc::new(clock.clone()),
        Rc::new(sleeper.clone()),
        Rc::new(FixedJitter::new(1.0)),
        None,
        CacheOptions::default(),
    );
    let transport = session.transport(
        FakeTransport::new(vec![ok()]),
        Source::Nts,
        Duration::from_secs(3),
    );

    transport.send(&req()).unwrap();

    assert_eq!(session.snapshot().cache, CacheState::Unavailable);
}

#[test]
fn retry_stops_when_the_shared_run_budget_has_no_time_left() {
    let dir = tempfile::tempdir().unwrap();
    let clock = FakeClock::at(T0);
    let sleeper = RecordingSleeper::new(&clock);
    let session = session(&dir, &clock, &sleeper);
    // 실행을 시작하고 59.5초가 지난 뒤 전송을 만든다. 1초 백오프는 남은 0.5초를 넘으므로
    // 기다리지 않고 마지막 응답을 돌려준다(예산은 실행 시작부터 센다).
    clock.advance(59_500);
    let transport = session.transport(
        FakeTransport::new(vec![status(503)]),
        Source::Nts,
        Duration::ZERO,
    );

    assert_eq!(transport.send(&req()).unwrap().status, 503);
    assert!(sleeper.millis().is_empty());
    assert_eq!(session.snapshot().retries, 0);
}

#[test]
fn a_cache_miss_is_stored_with_the_time_the_successful_attempt_was_sent() {
    use taxsift_ingest_core::nts::{BASE_URL, Group, NtsClient, NtsType, SearchRequest, Sort};
    let dir = tempfile::tempdir().unwrap();
    let clock = FakeClock::at(T0);
    let sleeper = RecordingSleeper::new(&clock);
    let session = session(&dir, &clock, &sleeper);
    let body = support::sample("source-samples/search-inquiry-page1.response.json");
    let transport = session.transport(
        FakeTransport::new(vec![
            status(503),
            Ok(response(200, Some("application/json"), &body)),
        ]),
        Source::Nts,
        Duration::from_secs(3),
    );
    let client = NtsClient::new(transport, BASE_URL).with_cache(session.client_cache(false));
    let request = SearchRequest {
        group: Group::Ruling,
        nts_type: NtsType::Inquiry,
        query: "상속주택".to_string(),
        page: 1,
        limit: 2,
        from: None,
        to: None,
        exclude: vec![],
        tax: vec![],
        date_field: None,
        sort: Sort::ProducedDesc,
    };

    client.search(&request).unwrap();

    // 첫 시도 T0 → 503 → 백오프 1초 → 간격 슬롯(T0+3초)까지 2초 더 → 성공한 시도는 T0+3초에 나갔다.
    let sent_at = T0 + 3000;
    let stored: i64 = rusqlite::Connection::open(dir.path().join(CACHE_FILE_NAME))
        .unwrap()
        .query_row("SELECT stored_at_ms FROM entries", [], |r| r.get(0))
        .unwrap();
    assert_eq!(stored, sent_at, "조회한 시각(T0)이 아니라 보낸 시각이다");
    assert_eq!(session.snapshot().earliest_fetch_ms, Some(sent_at));
    assert_eq!(session.retrieved_at_ms(), sent_at);
}

#[test]
fn the_run_budget_uses_the_monotonic_clock_so_a_wall_clock_jump_back_does_not_extend_it() {
    let dir = tempfile::tempdir().unwrap();
    let wall = FakeClock::at(T0);
    let monotonic = FakeClock::at(0);
    let sleeper = RecordingSleeper::new(&wall);
    let session = Session::new(
        Rc::new(wall.clone()),
        Rc::new(monotonic.clone()),
        Rc::new(sleeper),
        Rc::new(FixedJitter::new(1.0)),
        Some(dir.path().join(CACHE_FILE_NAME)),
        CacheOptions::default(),
    );
    let transport = session.transport(FakeTransport::new(vec![ok()]), Source::Nts, Duration::ZERO);

    // 실제로는 61초가 흘렀는데, 그사이 벽시계는 한 시간 뒤로 맞춰졌다.
    monotonic.advance(61_000);
    wall.advance(-3_600_000);

    assert_eq!(transport.send(&req()), Err(TransportError::BudgetExceeded));
    assert_eq!(session.elapsed_ms(), 61_000);
}

//! `RetryTransport`와 `BudgetTransport`. 가짜 전송·시계·대기·난수만 써서 실제로 자거나 기다리지 않는다.

mod support;

use std::rc::Rc;

use support::{
    FakeClock, FakeTransport, FixedJitter, RecordingSleeper, response, response_retry_after,
};
use taxsift_ingest_core::diagnostics::Diagnostics;
use taxsift_ingest_core::http::{
    BudgetTransport, Request, RetryTransport, RunBudget, Transport, TransportError,
};

const START: i64 = 1_800_000_000_000;

struct Rig {
    clock: FakeClock,
    sleeper: RecordingSleeper,
    jitter: Rc<FixedJitter>,
    diagnostics: Rc<Diagnostics>,
    budget: Rc<RunBudget>,
}

impl Rig {
    fn new() -> Self {
        Self::with_jitter(1.0)
    }

    fn with_jitter(fraction: f64) -> Self {
        let clock = FakeClock::at(START);
        let budget = Rc::new(RunBudget::standard(Rc::new(clock.clone())));
        Self {
            sleeper: RecordingSleeper::new(&clock),
            clock,
            jitter: Rc::new(FixedJitter::new(fraction)),
            diagnostics: Rc::new(Diagnostics::new()),
            budget,
        }
    }

    /// 재시도 → 예산 → 가짜 전송. 운영 조립과 같은 순서다.
    fn stack(&self, fake: FakeTransport) -> RetryTransport<BudgetTransport<FakeTransport>> {
        RetryTransport::new(
            BudgetTransport::new(fake, Rc::clone(&self.budget), Rc::clone(&self.diagnostics)),
            Rc::new(self.sleeper.clone()),
            self.jitter.clone(),
            Rc::clone(&self.budget),
            Rc::clone(&self.diagnostics),
        )
    }
}

fn req() -> Request {
    Request::get("https://example.test/x")
}

fn ok() -> Result<taxsift_ingest_core::http::Response, TransportError> {
    Ok(response(200, Some("application/json"), "{}"))
}

fn status(code: u16) -> Result<taxsift_ingest_core::http::Response, TransportError> {
    Ok(response(code, Some("text/plain"), ""))
}

#[test]
fn each_retryable_status_is_retried_once_then_succeeds() {
    for code in [429, 500, 502, 503, 504] {
        let rig = Rig::new();
        let fake = FakeTransport::new(vec![status(code), ok()]);
        let retry = rig.stack(fake);
        let got = retry.send(&req()).unwrap();
        assert_eq!(got.status, 200, "{code}");
        assert_eq!(rig.diagnostics.snapshot().requests, 2, "{code}");
        assert_eq!(rig.diagnostics.snapshot().retries, 1, "{code}");
        assert_eq!(rig.sleeper.millis().len(), 1, "{code}");
    }
}

#[test]
fn timeout_and_connect_errors_are_retried() {
    for error in [TransportError::Timeout, TransportError::Connect] {
        let rig = Rig::new();
        let retry = rig.stack(FakeTransport::new(vec![Err(error.clone()), ok()]));
        assert_eq!(retry.send(&req()).unwrap().status, 200, "{error:?}");
        assert_eq!(rig.diagnostics.snapshot().requests, 2, "{error:?}");
    }
}

#[test]
fn tls_errors_are_not_retried() {
    let rig = Rig::new();
    let retry = rig.stack(FakeTransport::new(vec![Err(TransportError::Tls)]));
    assert_eq!(retry.send(&req()), Err(TransportError::Tls));
    assert_eq!(rig.diagnostics.snapshot().requests, 1);
    assert!(rig.sleeper.millis().is_empty());
}

#[test]
fn other_statuses_are_returned_at_once_without_retry() {
    for code in [200, 301, 400, 401, 403, 404, 410, 422, 501] {
        let rig = Rig::new();
        let retry = rig.stack(FakeTransport::new(vec![status(code)]));
        assert_eq!(retry.send(&req()).unwrap().status, code, "{code}");
        assert_eq!(rig.diagnostics.snapshot().requests, 1, "{code}");
        assert_eq!(rig.diagnostics.snapshot().retries, 0, "{code}");
        assert!(rig.sleeper.millis().is_empty(), "{code}");
    }
}

#[test]
fn gives_up_after_three_attempts_and_returns_the_last_response() {
    let rig = Rig::new();
    let retry = rig.stack(FakeTransport::new(vec![
        status(503),
        status(502),
        status(500),
    ]));
    let got = retry.send(&req()).unwrap();
    assert_eq!(got.status, 500, "마지막 응답을 돌려준다");
    assert_eq!(rig.diagnostics.snapshot().requests, 3);
    assert_eq!(rig.diagnostics.snapshot().retries, 2);
    assert_eq!(rig.sleeper.millis().len(), 2);
}

#[test]
fn gives_up_after_three_attempts_and_returns_the_last_transport_error() {
    let rig = Rig::new();
    let retry = rig.stack(FakeTransport::new(vec![
        Err(TransportError::Connect),
        Err(TransportError::Connect),
        Err(TransportError::Timeout),
    ]));
    assert_eq!(retry.send(&req()), Err(TransportError::Timeout));
    assert_eq!(rig.diagnostics.snapshot().requests, 3);
}

#[test]
fn backoff_doubles_from_one_second_with_full_jitter_bounds() {
    for (fraction, expected) in [(0.0, [0, 0]), (0.5, [500, 1000]), (1.0, [1000, 2000])] {
        let rig = Rig::with_jitter(fraction);
        let retry = rig.stack(FakeTransport::new(vec![status(503), status(503), ok()]));
        retry.send(&req()).unwrap();
        assert_eq!(
            *rig.jitter.maxes.borrow(),
            vec![1000, 2000],
            "지터 상한은 1초, 2초다"
        );
        // 0 ms 대기는 잠들지 않는다.
        let slept: Vec<u128> = rig.sleeper.millis();
        let want: Vec<u128> = expected.into_iter().filter(|ms| *ms > 0).collect();
        assert_eq!(slept, want, "fraction {fraction}");
    }
}

#[test]
fn retry_after_seconds_is_honored_exactly_without_jitter() {
    let rig = Rig::new();
    let retry = rig.stack(FakeTransport::new(vec![
        Ok(response_retry_after(429, "5")),
        ok(),
    ]));
    retry.send(&req()).unwrap();
    assert_eq!(rig.sleeper.millis(), vec![5000]);
    assert!(rig.jitter.maxes.borrow().is_empty(), "지터를 더하지 않는다");
}

#[test]
fn retry_after_of_thirty_seconds_is_the_longest_wait_accepted() {
    let rig = Rig::new();
    let retry = rig.stack(FakeTransport::new(vec![
        Ok(response_retry_after(503, " 30 ")),
        ok(),
    ]));
    retry.send(&req()).unwrap();
    assert_eq!(rig.sleeper.millis(), vec![30_000]);
}

#[test]
fn retry_after_over_the_cap_stops_retrying_and_returns_that_response() {
    for value in ["31", "3600", "99999999999999999999999"] {
        let rig = Rig::new();
        let retry = rig.stack(FakeTransport::new(vec![Ok(response_retry_after(
            429, value,
        ))]));
        let got = retry.send(&req()).unwrap();
        assert_eq!(got.status, 429, "{value}");
        assert_eq!(rig.diagnostics.snapshot().requests, 1, "{value}");
        assert!(rig.sleeper.millis().is_empty(), "{value}");
    }
}

#[test]
fn retry_after_http_date_is_ignored_and_backoff_is_used() {
    for value in ["Wed, 21 Oct 2026 07:28:00 GMT", "soon", "-5", "1.5", ""] {
        let rig = Rig::new();
        let retry = rig.stack(FakeTransport::new(vec![
            Ok(response_retry_after(503, value)),
            ok(),
        ]));
        retry.send(&req()).unwrap();
        assert_eq!(*rig.jitter.maxes.borrow(), vec![1000], "{value:?}");
        assert_eq!(rig.sleeper.millis(), vec![1000], "{value:?}");
    }
}

#[test]
fn does_not_wait_longer_than_the_remaining_run_time() {
    let rig = Rig::new();
    // 59.5초가 지났다. 남은 0.5초보다 긴 대기(1초)는 하지 않고 마지막 응답을 돌려준다.
    rig.clock.advance(59_500);
    let retry = rig.stack(FakeTransport::new(vec![status(503)]));
    let got = retry.send(&req()).unwrap();
    assert_eq!(got.status, 503);
    assert!(rig.sleeper.millis().is_empty());
    assert_eq!(rig.diagnostics.snapshot().retries, 0);
}

#[test]
fn retry_after_longer_than_the_remaining_run_time_stops_retrying() {
    let rig = Rig::new();
    rig.clock.advance(50_000);
    let retry = rig.stack(FakeTransport::new(vec![Ok(response_retry_after(
        429, "11",
    ))]));
    assert_eq!(retry.send(&req()).unwrap().status, 429);
    assert!(rig.sleeper.millis().is_empty());
}

// ---------- 예산 ----------

#[test]
fn the_thirty_first_attempt_is_refused_without_reaching_the_transport() {
    let rig = Rig::new();
    let fake = FakeTransport::new((0..30).map(|_| ok()).collect());
    let budgeted = BudgetTransport::new(fake, Rc::clone(&rig.budget), Rc::clone(&rig.diagnostics));
    for _ in 0..30 {
        assert_eq!(budgeted.send(&req()).unwrap().status, 200);
    }
    // 준비한 응답이 30개뿐이라 31번째가 전송에 닿으면 FakeTransport가 패닉한다.
    assert_eq!(budgeted.send(&req()), Err(TransportError::BudgetExceeded));
    assert_eq!(
        rig.diagnostics.snapshot().requests,
        30,
        "거절은 세지 않는다"
    );
}

#[test]
fn time_budget_allows_exactly_sixty_seconds_and_refuses_after() {
    let rig = Rig::new();
    let fake = FakeTransport::new(vec![ok(), ok()]);
    let budgeted = BudgetTransport::new(fake, Rc::clone(&rig.budget), Rc::clone(&rig.diagnostics));
    rig.clock.advance(60_000);
    assert_eq!(
        budgeted.send(&req()).unwrap().status,
        200,
        "60초 정각은 허용"
    );
    rig.clock.advance(1);
    assert_eq!(budgeted.send(&req()), Err(TransportError::BudgetExceeded));
}

#[test]
fn two_transports_share_one_budget() {
    let rig = Rig::new();
    let a = BudgetTransport::new(
        FakeTransport::new((0..15).map(|_| ok()).collect()),
        Rc::clone(&rig.budget),
        Rc::clone(&rig.diagnostics),
    );
    let b = BudgetTransport::new(
        FakeTransport::new((0..15).map(|_| ok()).collect()),
        Rc::clone(&rig.budget),
        Rc::clone(&rig.diagnostics),
    );
    for _ in 0..15 {
        a.send(&req()).unwrap();
        b.send(&req()).unwrap();
    }
    assert_eq!(a.send(&req()), Err(TransportError::BudgetExceeded));
    assert_eq!(b.send(&req()), Err(TransportError::BudgetExceeded));
}

#[test]
fn every_retry_attempt_spends_budget_and_exhaustion_is_not_retried() {
    let clock = FakeClock::at(START);
    let budget = Rc::new(RunBudget::new(Rc::new(clock.clone()), 2, 60_000));
    let sleeper = RecordingSleeper::new(&clock);
    let diagnostics = Rc::new(Diagnostics::new());
    let retry = RetryTransport::new(
        BudgetTransport::new(
            FakeTransport::new(vec![status(503), status(503)]),
            Rc::clone(&budget),
            Rc::clone(&diagnostics),
        ),
        Rc::new(sleeper.clone()),
        Rc::new(FixedJitter::new(0.0)),
        Rc::clone(&budget),
        Rc::clone(&diagnostics),
    );
    // 시도 둘을 쓰고 셋째는 예산이 거절한다. 거절은 재시도 대상이 아니라 그대로 돌려준다.
    assert_eq!(retry.send(&req()), Err(TransportError::BudgetExceeded));
    assert_eq!(diagnostics.snapshot().requests, 2);
    // 예산이 거절한 셋째 시도는 재시도로 세지 않는다. 실제로 시작한 재시도는 둘째 시도 하나다.
    assert_eq!(diagnostics.snapshot().retries, 1);
}

#[test]
fn the_first_attempt_of_a_later_request_is_refused_once_the_budget_is_gone() {
    let rig = Rig::new();
    rig.clock.advance(70_000);
    let retry = rig.stack(FakeTransport::new(vec![]));
    assert_eq!(retry.send(&req()), Err(TransportError::BudgetExceeded));
    assert_eq!(rig.diagnostics.snapshot().requests, 0);
}

#[test]
fn an_exhausted_attempt_budget_ends_before_waiting_for_a_retry() {
    let clock = FakeClock::at(START);
    let budget = Rc::new(RunBudget::new(Rc::new(clock.clone()), 1, 60_000));
    let sleeper = RecordingSleeper::new(&clock);
    let diagnostics = Rc::new(Diagnostics::new());
    let retry = RetryTransport::new(
        BudgetTransport::new(
            FakeTransport::new(vec![Ok(response_retry_after(503, "30"))]),
            Rc::clone(&budget),
            Rc::clone(&diagnostics),
        ),
        Rc::new(sleeper.clone()),
        Rc::new(FixedJitter::new(1.0)),
        Rc::clone(&budget),
        Rc::clone(&diagnostics),
    );

    // 남은 시도가 없으니 보낼 수 없는 재시도를 위해 30초를 기다리지 않는다.
    assert_eq!(retry.send(&req()), Err(TransportError::BudgetExceeded));
    assert!(sleeper.millis().is_empty(), "{:?}", sleeper.millis());
    assert_eq!(diagnostics.snapshot().retries, 0);
}

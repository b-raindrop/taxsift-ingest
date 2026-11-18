//! HTTP 전송. 원천 모듈(`nts`, `law`)은 [`Transport`]만 알고, 실제 구현은 주입받는다.
//! 응답 상태 판정은 원천 모듈이 한다. 여기서는 2xx가 아닌 상태도 [`Response`]로 돌려준다.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::diagnostics::Diagnostics;
use crate::runtime::{Clock, Jitter, Sleeper};

/// 기본 timeout(D-12).
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Method {
    Get,
    /// `application/x-www-form-urlencoded` 본문으로 보내는 POST.
    PostForm,
}

/// 인증키는 `query`나 `form`의 `OC`로 넣는다. `Debug`는 그 값을 가린다(AGENTS.md: 키를 로그·오류에 남기지 않는다).
#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    pub method: Method,
    pub url: String,
    pub query: Vec<(String, String)>,
    pub form: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    /// 이 요청만의 전체 제한 시간. `None`이면 전송의 기본값을 쓴다. 남은 실행 시간이 기본값보다 짧을 때 줄인다.
    pub timeout: Option<Duration>,
}

/// 인증키 파라미터 이름. 국가법령정보 API가 쓴다.
const SECRET_PARAM: &str = "OC";

fn masked(pairs: &[(String, String)]) -> Vec<(&str, &str)> {
    pairs
        .iter()
        .map(|(k, v)| {
            let value = if k.eq_ignore_ascii_case(SECRET_PARAM) {
                "***"
            } else {
                v.as_str()
            };
            (k.as_str(), value)
        })
        .collect()
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Request")
            .field("method", &self.method)
            .field("url", &self.url)
            .field("query", &masked(&self.query))
            .field("form", &masked(&self.form))
            .field("headers", &self.headers)
            .field("timeout", &self.timeout)
            .finish()
    }
}

impl Request {
    pub fn get(url: impl Into<String>) -> Self {
        Self::new(Method::Get, url)
    }

    pub fn post_form(url: impl Into<String>) -> Self {
        Self::new(Method::PostForm, url)
    }

    fn new(method: Method, url: impl Into<String>) -> Self {
        Self {
            method,
            url: url.into(),
            query: Vec::new(),
            form: Vec::new(),
            headers: Vec::new(),
            timeout: None,
        }
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    pub fn query(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.query.push((key.into(), value.into()));
        self
    }

    pub fn form(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.form.push((key.into(), value.into()));
        self
    }

    pub fn header(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((key.into(), value.into()));
        self
    }
}

/// `Debug`는 본문 대신 길이만 출력한다. 본문에 인증키가 되돌아올 수 있다(law-interface.md 3절).
#[derive(Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    /// `Content-Type` 헤더 값. 없으면 `None`.
    pub content_type: Option<String>,
    pub body: Vec<u8>,
    /// `Retry-After` 헤더 값 그대로. 재시도 대기를 정하는 데만 쓴다. 비밀이 아니다.
    pub retry_after: Option<String>,
}

impl std::fmt::Debug for Response {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Response")
            .field("status", &self.status)
            .field("content_type", &self.content_type)
            .field("retry_after", &self.retry_after)
            .field("body_len", &self.body.len())
            .finish()
    }
}

impl Response {
    /// `Content-Type`의 미디어 타입(매개변수 제외)이 JSON인지. 헤더가 없으면 `true`이고 본문 해석으로 판정한다.
    pub fn is_json(&self) -> bool {
        let Some(content_type) = &self.content_type else {
            return true;
        };
        let media = content_type
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        media == "application/json"
            || (media.starts_with("application/") && media.ends_with("+json"))
    }
}

/// 전송 실패. 출력 계약 `network.reason`과 대응한다.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TransportError {
    #[error("시간 초과")]
    Timeout,
    #[error("연결 실패")]
    Connect,
    #[error("TLS 오류")]
    Tls,
    /// 실행 한 번의 요청 한도(횟수나 시간)를 넘겼다. 요청을 보내지 않았다.
    #[error("요청 한도 초과")]
    BudgetExceeded,
}

pub trait Transport {
    fn send(&self, request: &Request) -> Result<Response, TransportError>;
}

/// 실행 한 번에 보낼 수 있는 네트워크 시도(재시도 포함)의 최대 횟수.
pub const MAX_ATTEMPTS_PER_RUN: u32 = 30;
/// 실행 한 번의 최대 경과 시간.
pub const RUN_WALL_BUDGET_MS: u64 = 60_000;

/// 요청 하나의 최대 시도 횟수(처음 시도 포함).
const MAX_ATTEMPTS: u32 = 3;
/// 재시도 대기의 기준. 시도마다 두 배가 된다.
const BACKOFF_BASE_MS: u64 = 1_000;
/// 한 번에 기다릴 수 있는 최대 시간. 넘으면 재시도하지 않는다.
const MAX_RETRY_WAIT_MS: u64 = 30_000;

/// 실행 한 번의 요청 예산. 두 원천의 전송이 하나를 함께 쓴다.
pub struct RunBudget {
    clock: Rc<dyn Clock>,
    started_ms: i64,
    max_attempts: u32,
    max_wall_ms: u64,
    attempts: Cell<u32>,
}

impl RunBudget {
    pub fn new(clock: Rc<dyn Clock>, max_attempts: u32, max_wall_ms: u64) -> Self {
        let started_ms = clock.now_ms();
        Self {
            clock,
            started_ms,
            max_attempts,
            max_wall_ms,
            attempts: Cell::new(0),
        }
    }

    pub fn standard(clock: Rc<dyn Clock>) -> Self {
        Self::new(clock, MAX_ATTEMPTS_PER_RUN, RUN_WALL_BUDGET_MS)
    }

    /// 남은 시간(밀리초).
    pub fn remaining_ms(&self) -> u64 {
        self.max_wall_ms.saturating_sub(self.elapsed_ms())
    }

    /// 시간 예산을 넘겼는지.
    pub fn expired(&self) -> bool {
        self.elapsed_ms() > self.max_wall_ms
    }

    fn elapsed_ms(&self) -> u64 {
        u64::try_from(self.clock.now_ms().saturating_sub(self.started_ms)).unwrap_or(0)
    }

    /// 시도 하나를 시작해도 되는지 확인하고, 되면 센다. 시간은 한도를 넘어야(초과) 거절한다.
    fn admit(&self) -> bool {
        if self.attempts.get() >= self.max_attempts || self.expired() {
            return false;
        }
        self.attempts.set(self.attempts.get() + 1);
        true
    }
}

/// 시도마다 예산을 확인하고 센다. 한도를 넘으면 요청을 보내지 않고 `BudgetExceeded`를 돌려준다.
pub struct BudgetTransport<T> {
    inner: T,
    budget: Rc<RunBudget>,
    diagnostics: Rc<Diagnostics>,
}

impl<T: Transport> BudgetTransport<T> {
    pub fn new(inner: T, budget: Rc<RunBudget>, diagnostics: Rc<Diagnostics>) -> Self {
        Self {
            inner,
            budget,
            diagnostics,
        }
    }
}

impl<T: Transport> Transport for BudgetTransport<T> {
    fn send(&self, request: &Request) -> Result<Response, TransportError> {
        if !self.budget.admit() {
            return Err(TransportError::BudgetExceeded);
        }
        let result = self.inner.send(request);
        // 안쪽(간격 래퍼)이 마감을 넘겨 보내지 못한 시도는 요청으로 세지 않는다.
        if !matches!(result, Err(TransportError::BudgetExceeded)) {
            self.diagnostics.record_request();
        }
        result
    }
}

/// 일시적인 실패를 지수 백오프로 다시 시도한다.
pub struct RetryTransport<T> {
    inner: T,
    sleeper: Rc<dyn Sleeper>,
    jitter: Rc<dyn Jitter>,
    budget: Rc<RunBudget>,
    diagnostics: Rc<Diagnostics>,
}

impl<T: Transport> RetryTransport<T> {
    pub fn new(
        inner: T,
        sleeper: Rc<dyn Sleeper>,
        jitter: Rc<dyn Jitter>,
        budget: Rc<RunBudget>,
        diagnostics: Rc<Diagnostics>,
    ) -> Self {
        Self {
            inner,
            sleeper,
            jitter,
            budget,
            diagnostics,
        }
    }
    /// 실패한 `attempt`번째 시도 뒤 기다릴 시간(밀리초). 다시 시도하지 않을 결과면 `None`.
    fn wait_after(&self, result: &Result<Response, TransportError>, attempt: u32) -> Option<u64> {
        match result {
            Err(TransportError::Timeout | TransportError::Connect) => Some(self.backoff(attempt)),
            Err(TransportError::Tls | TransportError::BudgetExceeded) => None,
            Ok(response) if is_retryable_status(response.status) => Some(
                response
                    .retry_after
                    .as_deref()
                    .and_then(retry_after_ms)
                    .unwrap_or_else(|| self.backoff(attempt)),
            ),
            Ok(_) => None,
        }
    }

    /// 1초에서 시작해 시도마다 두 배가 되는 상한 안의 무작위 대기(full jitter).
    fn backoff(&self, attempt: u32) -> u64 {
        let ceiling = BACKOFF_BASE_MS << (attempt - 1).min(16);
        self.jitter.up_to(ceiling)
    }
}

impl<T: Transport> Transport for RetryTransport<T> {
    fn send(&self, request: &Request) -> Result<Response, TransportError> {
        let mut attempt = 1;
        loop {
            let result = self.inner.send(request);
            // 예산이 승인해 실제로 나간 재시도만 센다. 예산이 거절한 시도는 세지 않는다.
            if attempt > 1 && !matches!(result, Err(TransportError::BudgetExceeded)) {
                self.diagnostics.record_retry();
            }
            if attempt >= MAX_ATTEMPTS {
                return result;
            }
            let Some(wait_ms) = self.wait_after(&result, attempt) else {
                return result;
            };
            // 한도보다 길거나 남은 실행 시간보다 길면 기다리지 않고 마지막 결과를 돌려준다.
            if wait_ms > MAX_RETRY_WAIT_MS || wait_ms > self.budget.remaining_ms() {
                return result;
            }
            if wait_ms > 0 {
                self.sleeper.sleep(Duration::from_millis(wait_ms));
            }
            attempt += 1;
        }
    }
}

fn is_retryable_status(status: u16) -> bool {
    matches!(status, 429 | 500 | 502 | 503 | 504)
}

/// `Retry-After`의 delta-seconds 형식(숫자만)을 밀리초로. HTTP-date 같은 다른 형식은 `None`이라 무시한다.
/// 숫자가 u64를 넘으면 한도를 넘는 값으로 취급한다.
fn retry_after_ms(value: &str) -> Option<u64> {
    let digits = value.trim();
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(
        digits
            .parse::<u64>()
            .unwrap_or(u64::MAX)
            .saturating_mul(1000),
    )
}

/// 모든 요청의 User-Agent. 브라우저를 흉내 내지 않는다(cli-spec.md 2절).
pub const USER_AGENT: &str = concat!(
    "taxsift-ingest/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/b-raindrop/taxsift-ingest)"
);

/// `ureq` 기반 실제 전송. 한 인스턴스에서 앞 요청이 끝난 뒤 `min_interval`이 지나야 다음 요청을 보낸다.
pub struct UreqTransport {
    agent: ureq::Agent,
    min_interval: Duration,
    last_finished: Mutex<Option<Instant>>,
}

impl UreqTransport {
    /// 운영용 전송. HTTPS 주소만 허용하고(인증키를 query로 보내므로 평문 HTTP로 새지 않게 한다),
    /// 프록시는 `HTTPS_PROXY` 같은 환경 변수를 따른다.
    pub fn new(timeout: Duration, min_interval: Duration) -> Self {
        Self::build(timeout, min_interval, ureq::Proxy::try_from_env(), true)
    }

    /// localhost 모의 서버용 전송. 프록시 환경 변수를 무시하고 평문 HTTP를 허용한다.
    pub fn without_proxy(timeout: Duration, min_interval: Duration) -> Self {
        Self::build(timeout, min_interval, None, false)
    }

    fn build(
        timeout: Duration,
        min_interval: Duration,
        proxy: Option<ureq::Proxy>,
        https_only: bool,
    ) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .user_agent(USER_AGENT)
            .http_status_as_error(false)
            // 3xx도 원천 모듈이 판정한다. 따라가면 추가 요청이 간격 규칙을 벗어난다.
            .max_redirects(0)
            .proxy(proxy)
            .https_only(https_only)
            .build()
            .into();
        Self {
            agent,
            min_interval,
            last_finished: Mutex::new(None),
        }
    }

    fn call(&self, request: &Request) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
        match request.method {
            Method::Get => {
                let mut builder = self.agent.get(&request.url);
                for (k, v) in &request.query {
                    builder = builder.query(k, v);
                }
                for (k, v) in &request.headers {
                    builder = builder.header(k, v);
                }
                if let Some(timeout) = request.timeout {
                    builder = builder.config().timeout_global(Some(timeout)).build();
                }
                builder.call()
            }
            Method::PostForm => {
                let mut builder = self.agent.post(&request.url);
                for (k, v) in &request.query {
                    builder = builder.query(k, v);
                }
                for (k, v) in &request.headers {
                    builder = builder.header(k, v);
                }
                if let Some(timeout) = request.timeout {
                    builder = builder.config().timeout_global(Some(timeout)).build();
                }
                builder.send_form(request.form.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            }
        }
    }
}

impl Transport for UreqTransport {
    fn send(&self, request: &Request) -> Result<Response, TransportError> {
        // 간격을 지키는 동안 다른 요청이 끼어들지 않도록 요청이 끝날 때까지 잠근다.
        let mut last_finished = self
            .last_finished
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(last) = *last_finished {
            let elapsed = last.elapsed();
            if elapsed < self.min_interval {
                std::thread::sleep(self.min_interval - elapsed);
            }
        }
        let result = self.call(request).and_then(|mut response| {
            let status = response.status().as_u16();
            let content_type = response
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let retry_after = response
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let body = response.body_mut().read_to_vec()?;
            Ok(Response {
                status,
                content_type,
                body,
                retry_after,
            })
        });
        *last_finished = Some(Instant::now());
        result.map_err(transport_error)
    }
}

/// 출력 계약의 `network.reason`은 timeout, connect, tls 셋뿐이다.
/// 그 밖의 전송 실패(프로토콜 오류, 응답 크기 초과 등)는 연결 문제로 묶는다.
fn transport_error(error: ureq::Error) -> TransportError {
    match error {
        ureq::Error::Timeout(_) => TransportError::Timeout,
        ureq::Error::Io(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
            ) =>
        {
            TransportError::Timeout
        }
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) | ureq::Error::TlsRequired => {
            TransportError::Tls
        }
        // rustls connector는 핸드셰이크 실패(인증서 검증 실패 포함)를 io::Error로 감싸 돌려준다.
        ureq::Error::Io(e) if e.get_ref().is_some_and(|inner| inner.is::<rustls::Error>()) => {
            TransportError::Tls
        }
        _ => TransportError::Connect,
    }
}

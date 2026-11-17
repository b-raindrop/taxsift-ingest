//! HTTP 전송. 원천 모듈(`nts`, `law`)은 [`Transport`]만 알고, 실제 구현은 주입받는다.
//! 응답 상태 판정은 원천 모듈이 한다. 여기서는 2xx가 아닌 상태도 [`Response`]로 돌려준다.

use std::sync::Mutex;
use std::time::{Duration, Instant};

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
        }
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
}

impl std::fmt::Debug for Response {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Response")
            .field("status", &self.status)
            .field("content_type", &self.content_type)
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
}

pub trait Transport {
    fn send(&self, request: &Request) -> Result<Response, TransportError>;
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
            let body = response.body_mut().read_to_vec()?;
            Ok(Response {
                status,
                content_type,
                body,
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

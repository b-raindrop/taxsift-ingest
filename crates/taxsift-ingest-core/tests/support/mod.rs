//! core 테스트가 함께 쓰는 도구. 각 테스트 파일에서 `mod support;`로 가져온다.
//! 파일마다 일부만 쓰므로 쓰지 않는 항목 경고를 끈다.
#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::Instant;

use serde_json::{Value, json};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use taxsift_ingest_core::http::{Request, Response, Transport, TransportError};
use taxsift_ingest_core::runtime::{Clock, Jitter, Sleeper};

/// 정해 둔 응답을 차례로 돌려주고 받은 요청을 기록하는 가짜 전송(small 테스트용).
pub struct FakeTransport {
    responses: RefCell<VecDeque<Result<Response, TransportError>>>,
    pub requests: RefCell<Vec<Request>>,
}

impl FakeTransport {
    pub fn new(responses: Vec<Result<Response, TransportError>>) -> Self {
        Self {
            responses: RefCell::new(responses.into()),
            requests: RefCell::new(Vec::new()),
        }
    }

    /// 200 JSON 응답 하나.
    pub fn json(body: &str) -> Self {
        Self::new(vec![Ok(response(200, Some("application/json"), body))])
    }
}

impl Transport for FakeTransport {
    fn send(&self, request: &Request) -> Result<Response, TransportError> {
        self.requests.borrow_mut().push(request.clone());
        self.responses
            .borrow_mut()
            .pop_front()
            .expect("FakeTransport에 준비한 응답이 모자란다")
    }
}

pub fn response(status: u16, content_type: Option<&str>, body: &str) -> Response {
    Response {
        status,
        content_type: content_type.map(str::to_string),
        body: body.as_bytes().to_vec(),
        retry_after: None,
    }
}

/// `Retry-After` 헤더가 붙은 응답.
pub fn response_retry_after(status: u16, retry_after: &str) -> Response {
    Response {
        retry_after: Some(retry_after.to_string()),
        ..response(status, Some("text/plain"), "")
    }
}

/// 손으로 움직이는 시계. 대기도 이 시계를 앞으로 보낸다.
#[derive(Clone)]
pub struct FakeClock(pub Rc<Cell<i64>>);

impl FakeClock {
    pub fn at(ms: i64) -> Self {
        Self(Rc::new(Cell::new(ms)))
    }

    pub fn advance(&self, ms: i64) {
        self.0.set(self.0.get() + ms);
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> i64 {
        self.0.get()
    }
}

/// 실제로 자지 않고 요청받은 길이를 기록하고 가짜 시계를 그만큼 보낸다.
#[derive(Clone)]
pub struct RecordingSleeper {
    pub slept: Rc<RefCell<Vec<Duration>>>,
    clock: FakeClock,
}

impl RecordingSleeper {
    pub fn new(clock: &FakeClock) -> Self {
        Self {
            slept: Rc::new(RefCell::new(Vec::new())),
            clock: clock.clone(),
        }
    }

    pub fn millis(&self) -> Vec<u128> {
        self.slept
            .borrow()
            .iter()
            .map(Duration::as_millis)
            .collect()
    }
}

impl Sleeper for RecordingSleeper {
    fn sleep(&self, duration: Duration) {
        self.slept.borrow_mut().push(duration);
        self.clock
            .advance(i64::try_from(duration.as_millis()).unwrap());
    }
}

/// 정해 둔 비율로 난수를 돌려주는 가짜. `fraction`은 0.0~1.0이고 받은 상한을 기록한다.
pub struct FixedJitter {
    pub fraction: f64,
    pub maxes: RefCell<Vec<u64>>,
}

impl FixedJitter {
    pub fn new(fraction: f64) -> Self {
        Self {
            fraction,
            maxes: RefCell::new(Vec::new()),
        }
    }
}

impl Jitter for FixedJitter {
    fn up_to(&self, max: u64) -> u64 {
        self.maxes.borrow_mut().push(max);
        (max as f64 * self.fraction) as u64
    }
}

/// 모의 HTTP 서버가 받은 요청(medium 테스트용).
#[derive(Debug, Clone)]
pub struct RecordedRequest {
    pub method: String,
    /// 쿼리 문자열을 포함한 경로. 인코딩된 그대로다.
    pub target: String,
    /// 헤더 이름은 소문자다.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// 요청 첫 줄을 읽은 시각.
    pub received_at: Instant,
    /// 응답을 쓰기 시작하기 직전의 시각. 클라이언트가 응답을 다 받은 시각보다 항상 앞선다.
    pub response_started_at: Instant,
}

impl RecordedRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == &name.to_ascii_lowercase())
            .map(|(_, v)| v.as_str())
    }
}

/// localhost에서 요청 하나를 받고 정해 둔 응답을 돌려준 뒤 끝나는 서버.
pub struct MockServer {
    pub url: String,
    handle: JoinHandle<RecordedRequest>,
}

impl MockServer {
    pub fn start(status: u16, content_type: &str, body: &str) -> Self {
        Self::start_with_headers(status, &[], content_type, body)
    }

    /// `extra_headers`(예: `Location`)를 더해 응답한다.
    pub fn start_with_headers(
        status: u16,
        extra_headers: &[(&str, &str)],
        content_type: &str,
        body: &str,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let extra: String = extra_headers
            .iter()
            .map(|(k, v)| format!("{k}: {v}\r\n"))
            .collect();
        let reply = format!(
            "HTTP/1.1 {status} X\r\n{extra}Content-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut recorded = read_request(&mut stream);
            recorded.response_started_at = Instant::now();
            stream.write_all(reply.as_bytes()).unwrap();
            stream.flush().unwrap();
            recorded
        });
        Self { url, handle }
    }

    /// 서버가 받은 요청. 요청이 끝난 뒤에 부른다.
    pub fn received(self) -> RecordedRequest {
        self.handle.join().unwrap()
    }
}

fn read_request(stream: &mut std::net::TcpStream) -> RecordedRequest {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let received_at = Instant::now();
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap().to_string();
    let target = parts.next().unwrap().to_string();
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        let (k, v) = line.split_once(':').unwrap();
        headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
    }
    let length = headers
        .iter()
        .find(|(k, _)| k == "content-length")
        .map(|(_, v)| v.parse().unwrap())
        .unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    RecordedRequest {
        method,
        target,
        headers,
        body,
        received_at,
        response_started_at: received_at,
    }
}

/// TLS를 말하지 않고 바로 평문 HTTP 응답을 보내는 서버. `https://` 주소를 돌려준다.
/// 클라이언트의 ClientHello를 먼저 읽고, 응답 뒤에는 클라이언트가 끊을 때까지 연결을 둔다. 읽지 않은 데이터를
/// 남긴 채 닫으면 Windows는 RST를 보내, 클라이언트가 평문 응답을 읽기 전에 연결 끊김(`Connect`)으로 실패한다.
pub fn plaintext_server_for_https() -> (String, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("https://{}", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut hello = [0_u8; 4096];
        let _ = stream.read(&mut hello);
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
        let _ = std::io::copy(&mut stream, &mut std::io::sink());
    });
    (url, handle)
}

/// 연결을 받기만 하고 응답하지 않는 주소. timeout 테스트용. 반환값을 들고 있는 동안 열려 있다.
pub fn silent_server() -> (String, TcpListener) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    (
        format!("http://{}", listener.local_addr().unwrap()),
        listener,
    )
}

/// 저장소의 docs/architecture 경로.
pub fn docs_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/architecture")
}

/// 원천 표본 파일의 내용(`docs/architecture/source-samples/`, `law-samples/`).
pub fn sample(relative: &str) -> String {
    let path = docs_dir().join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// `value`가 출력 계약 스키마의 `$defs/<def>`를 만족하지 않으면 위반 목록과 함께 실패한다.
pub fn assert_matches_schema_def(value: &Value, def: &str) {
    let path = docs_dir().join("schemas/output.schema.json");
    let mut schema: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let object = schema.as_object_mut().unwrap();
    object.remove("oneOf");
    object.insert("$ref".into(), json!(format!("#/$defs/{def}")));
    let validator = jsonschema::draft202012::new(&schema).expect("스키마가 유효해야 한다");
    let errors: Vec<String> = validator
        .iter_errors(value)
        .map(|e| format!("{}: {e}", e.instance_path()))
        .collect();
    assert!(
        errors.is_empty(),
        "$defs/{def} 위반:\n  {}\n값: {value}",
        errors.join("\n  ")
    );
}

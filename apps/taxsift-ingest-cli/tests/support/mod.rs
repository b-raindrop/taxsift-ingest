//! CLI 테스트가 함께 쓰는 도구. 각 테스트 파일에서 `mod support;`로 가져온다.
#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use serde_json::{Value, json};
use taxsift_ingest_cli::{Context, Outcome, run};
use taxsift_ingest_core::Error;
use taxsift_ingest_core::config::{AssemblyKey, LawOc, resolve_assembly_key, resolve_law_oc};
use taxsift_ingest_core::http::{Request, Response, Transport, TransportError};
use taxsift_ingest_core::runtime::{Clock, Jitter, Sleeper};

fn docs_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/architecture")
}

pub fn sample(relative: &str) -> String {
    let path = docs_dir().join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

pub fn example(name: &str) -> Value {
    serde_json::from_str(&sample(&format!("output-examples/{name}"))).unwrap()
}

/// 루트 스키마 `output.schema.json`을 만족하지 않으면 위반 목록과 함께 실패한다.
pub fn assert_matches_schema(value: &Value) {
    let schema: Value = serde_json::from_str(&sample("schemas/output.schema.json")).unwrap();
    let validator = jsonschema::draft202012::new(&schema).expect("스키마가 유효해야 한다");
    let errors: Vec<String> = validator
        .iter_errors(value)
        .map(|e| format!("{}: {e}", e.instance_path()))
        .collect();
    assert!(errors.is_empty(), "스키마 위반: {errors:#?}\n{value}");
}

/// 정해 둔 응답을 차례로 돌려주고 받은 요청을 공유 기록에 남기는 가짜 전송.
pub struct Fake {
    responses: RefCell<VecDeque<Result<Response, TransportError>>>,
    pub requests: Rc<RefCell<Vec<Request>>>,
    /// 요청 하나가 걸린 시간만큼 시계를 보낸다(느린 원천 흉내).
    latency: Option<(Rc<Cell<i64>>, i64)>,
}

impl Transport for Fake {
    fn send(&self, request: &Request) -> Result<Response, TransportError> {
        self.requests.borrow_mut().push(request.clone());
        if let Some((clock, latency_ms)) = &self.latency {
            clock.set(clock.get() + latency_ms);
        }
        self.responses
            .borrow_mut()
            .pop_front()
            .expect("준비한 응답이 모자란다(요청을 보내면 안 되는 경로일 수 있다)")
    }
}

pub fn json_response(body: &str) -> Result<Response, TransportError> {
    Ok(Response {
        status: 200,
        content_type: Some("application/json".to_string()),
        body: body.as_bytes().to_vec(),
        retry_after: None,
    })
}

/// 법령 명령 시험에 쓰는 가짜 인증키. 어떤 출력에도 나타나면 안 된다.
pub const SENTINEL_OC: &str = "SENTINEL-OC-12345";

pub fn sentinel_oc() -> Result<LawOc, Error> {
    resolve_law_oc(|k| (k == "LAW_OC").then(|| SENTINEL_OC.to_string()), None)
}

/// 인증키가 어디에도 없을 때의 `law_oc` 결과.
pub fn missing_oc() -> Result<LawOc, Error> {
    resolve_law_oc(
        |_| None,
        Some(std::path::Path::new("/nonexistent/config.json")),
    )
}

/// 의안 명령 시험에 쓰는 가짜 열린국회정보 인증키. 어떤 출력에도 나타나면 안 된다.
pub const SENTINEL_ASSEMBLY_KEY: &str = "SENTINELASSEMBLYKEY0123456789abc";

pub fn sentinel_assembly_key() -> Result<AssemblyKey, Error> {
    resolve_assembly_key(
        |k| (k == "TAXSIFT_INGEST_ASSEMBLY_KEY").then(|| SENTINEL_ASSEMBLY_KEY.to_string()),
        None,
    )
}

/// 열린국회정보 인증키가 어디에도 없을 때의 결과.
pub fn missing_assembly_key() -> Result<AssemblyKey, Error> {
    resolve_assembly_key(
        |_| None,
        Some(std::path::Path::new("/nonexistent/config.json")),
    )
}

/// 열린국회정보 응답과 인증키 결과. 국세·법령 명령 시험에서는 응답이 없고 키도 없다.
pub struct Assembly {
    pub responses: Responses,
    pub key: fn() -> Result<AssemblyKey, Error>,
}

impl Assembly {
    pub fn none() -> Self {
        Self {
            responses: Vec::new(),
            key: missing_assembly_key,
        }
    }
}

pub struct Run {
    pub outcome: Outcome,
    /// 국세법령정보시스템 요청 기록.
    pub requests: Rc<RefCell<Vec<Request>>>,
    /// 국가법령정보 요청 기록.
    pub law_requests: Rc<RefCell<Vec<Request>>>,
    /// 열린국회정보 요청 기록.
    pub assembly_requests: Rc<RefCell<Vec<Request>>>,
    /// `law_oc`를 부른 횟수.
    pub oc_calls: Rc<Cell<u32>>,
    /// `assembly_key`를 부른 횟수.
    pub key_calls: Rc<Cell<u32>>,
    /// 이 실행이 기다리려 한 시간들(실제로 자지 않는다).
    pub sleeps: Rc<RefCell<Vec<Duration>>>,
    /// 이 실행이 쓴 캐시 폴더. 직접 만든 임시 폴더면 이 실행이 소유한다.
    pub cache_dir: PathBuf,
    _owned_dir: Option<tempfile::TempDir>,
}

impl Run {
    pub fn sleeps_ms(&self) -> Vec<u128> {
        self.sleeps
            .borrow()
            .iter()
            .map(Duration::as_millis)
            .collect()
    }
}

type Responses = Vec<Result<Response, TransportError>>;

/// 손으로 움직이는 시계. 실행이 끝나도 값이 남아 다음 실행이 이어 쓴다.
pub struct TestClock(pub Rc<Cell<i64>>);

impl Clock for TestClock {
    fn now_ms(&self) -> i64 {
        self.0.get()
    }
}

/// 기다리지 않고 기록하며 시계만 `factor`배로 보낸다(요청 한도 시험이 시간을 빨리 쓰게 한다).
struct TestSleeper {
    clock: Rc<Cell<i64>>,
    slept: Rc<RefCell<Vec<Duration>>>,
    factor: i64,
}

impl Sleeper for TestSleeper {
    fn sleep(&self, duration: Duration) {
        self.slept.borrow_mut().push(duration);
        let ms = i64::try_from(duration.as_millis()).unwrap();
        self.clock.set(self.clock.get() + ms * self.factor);
    }
}

/// 상한 그대로 돌려줘서 백오프 대기를 눈에 보이게 한다.
struct FullJitter;

impl Jitter for FullJitter {
    fn up_to(&self, max: u64) -> u64 {
        max
    }
}

/// 실행 환경. 여러 실행이 같은 캐시 폴더와 시계를 이어 쓸 수 있다.
pub struct Setup {
    pub cache_dir: Option<PathBuf>,
    pub clock: Rc<Cell<i64>>,
    pub sleep_factor: i64,
    /// 요청마다 걸리는 시간(밀리초). 0이면 시계를 보내지 않는다.
    pub request_latency_ms: i64,
}

impl Setup {
    pub fn new(cache_dir: Option<PathBuf>, unix_seconds: u64) -> Self {
        Self {
            cache_dir,
            clock: Rc::new(Cell::new(i64::try_from(unix_seconds).unwrap() * 1000)),
            sleep_factor: 1,
            request_latency_ms: 0,
        }
    }

    pub fn set_unix(&self, unix_seconds: u64) {
        self.clock.set(i64::try_from(unix_seconds).unwrap() * 1000);
    }

    pub fn cache_file(&self) -> PathBuf {
        self.cache_dir
            .clone()
            .expect("캐시 폴더가 있어야 한다")
            .join("cache.sqlite3")
    }
}

fn latency(setup: &Setup) -> Option<(Rc<Cell<i64>>, i64)> {
    (setup.request_latency_ms > 0).then(|| (Rc::clone(&setup.clock), setup.request_latency_ms))
}

/// 두 원천의 응답과 인증키 결과, 실행 환경을 모두 정해서 실행한다.
pub fn run_setup(
    args: &[&str],
    nts: Responses,
    law: Responses,
    oc: fn() -> Result<LawOc, Error>,
    setup: &Setup,
) -> Run {
    run_setup_with(args, nts, law, oc, Assembly::none(), setup)
}

/// 세 원천의 응답과 두 인증키 결과, 실행 환경을 모두 정해서 실행한다.
pub fn run_setup_with(
    args: &[&str],
    nts: Responses,
    law: Responses,
    oc: fn() -> Result<LawOc, Error>,
    assembly: Assembly,
    setup: &Setup,
) -> Run {
    let requests = Rc::new(RefCell::new(Vec::new()));
    let law_requests = Rc::new(RefCell::new(Vec::new()));
    let assembly_requests = Rc::new(RefCell::new(Vec::new()));
    let oc_calls = Rc::new(Cell::new(0));
    let key_calls = Rc::new(Cell::new(0));
    let sleeps = Rc::new(RefCell::new(Vec::new()));
    let calls = Rc::clone(&oc_calls);
    let assembly_key_calls = Rc::clone(&key_calls);
    let assembly_key = assembly.key;
    let ctx = Context {
        nts: Box::new(Fake {
            responses: RefCell::new(nts.into()),
            requests: Rc::clone(&requests),
            latency: latency(setup),
        }),
        law: Box::new(Fake {
            responses: RefCell::new(law.into()),
            requests: Rc::clone(&law_requests),
            latency: latency(setup),
        }),
        assembly: Box::new(Fake {
            responses: RefCell::new(assembly.responses.into()),
            requests: Rc::clone(&assembly_requests),
            latency: latency(setup),
        }),
        law_oc: Box::new(move || {
            calls.set(calls.get() + 1);
            oc()
        }),
        assembly_key: Box::new(move || {
            assembly_key_calls.set(assembly_key_calls.get() + 1);
            assembly_key()
        }),
        clock: Rc::new(TestClock(Rc::clone(&setup.clock))),
        // 시험에서는 벽시계와 같은 가짜 시계를 쓴다(벽시계가 뒤로 가는 경우는 core의 Session 시험이 본다).
        monotonic: Rc::new(TestClock(Rc::clone(&setup.clock))),
        sleeper: Rc::new(TestSleeper {
            clock: Rc::clone(&setup.clock),
            slept: Rc::clone(&sleeps),
            factor: setup.sleep_factor,
        }),
        jitter: Rc::new(FullJitter),
        cache_dir: setup.cache_dir.clone(),
    };
    let mut full = vec!["taxsift-ingest".to_string()];
    full.extend(args.iter().map(|a| a.to_string()));
    let outcome = run(full, &ctx);
    // 인증키는 성공·실패 어느 출력에도 나타나면 안 된다.
    for (name, text) in [("stdout", &outcome.stdout), ("stderr", &outcome.stderr)] {
        for key in [SENTINEL_OC, SENTINEL_ASSEMBLY_KEY] {
            assert!(!text.contains(key), "{name}에 인증키가 있다: {text}");
        }
    }
    Run {
        outcome,
        requests,
        law_requests,
        assembly_requests,
        oc_calls,
        key_calls,
        sleeps,
        cache_dir: setup.cache_dir.clone().unwrap_or_default(),
        _owned_dir: None,
    }
}

/// 실행마다 새 임시 캐시 폴더를 쓰는 실행. `now`는 UNIX 시각(초).
pub fn run_full(
    args: &[&str],
    nts: Responses,
    law: Responses,
    oc: fn() -> Result<LawOc, Error>,
    unix_seconds: u64,
) -> Run {
    let dir = tempfile::tempdir().unwrap();
    let setup = Setup::new(Some(dir.path().to_path_buf()), unix_seconds);
    let mut run = run_setup(args, nts, law, oc, &setup);
    run._owned_dir = Some(dir);
    run
}

pub fn run_at(args: &[&str], responses: Responses, unix_seconds: u64) -> Run {
    run_full(args, responses, vec![], sentinel_oc, unix_seconds)
}

/// 고정 시각 2026-11-18T05:21:00Z.
pub const NOW: u64 = 1_794_979_260;

pub fn run_with(args: &[&str], responses: Responses) -> Run {
    run_at(args, responses, NOW)
}

/// 법령 명령: 법령 응답을 정하고 인증키는 가짜 값으로 준다.
pub fn run_law(args: &[&str], responses: Responses) -> Run {
    run_full(args, vec![], responses, sentinel_oc, NOW)
}

/// 법령 명령인데 인증키가 없다.
pub fn run_law_without_oc(args: &[&str], responses: Responses) -> Run {
    run_full(args, vec![], responses, missing_oc, NOW)
}

/// 의안 명령: 열린국회정보 응답과 인증키 결과를 정해 새 임시 캐시 폴더에서 실행한다.
pub fn run_assembly(
    args: &[&str],
    responses: Responses,
    key: fn() -> Result<AssemblyKey, Error>,
) -> Run {
    let dir = tempfile::tempdir().unwrap();
    let setup = Setup::new(Some(dir.path().to_path_buf()), NOW);
    let mut run = run_setup_with(
        args,
        vec![],
        vec![],
        missing_oc,
        Assembly { responses, key },
        &setup,
    );
    run._owned_dir = Some(dir);
    run
}

/// 의안 명령: 열린국회정보 응답을 정하고 인증키는 가짜 값으로 준다.
pub fn run_bill(args: &[&str], responses: Responses) -> Run {
    run_assembly(args, responses, sentinel_assembly_key)
}

/// 요청도 인증키 조회도 없어야 하는 명령(인자 오류 등). 인증키가 없는 환경에서 실행해 순서를 확인한다.
pub fn run_offline(args: &[&str]) -> Run {
    let run = run_full(args, vec![], vec![], missing_oc, NOW);
    assert!(
        run.requests.borrow().is_empty()
            && run.law_requests.borrow().is_empty()
            && run.assembly_requests.borrow().is_empty(),
        "요청을 보내면 안 된다: {:?} {:?} {:?}",
        run.requests.borrow(),
        run.law_requests.borrow(),
        run.assembly_requests.borrow()
    );
    run
}

/// core 테스트의 법령 fixture(시행본 목록 등).
pub fn law_fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/taxsift-ingest-core/tests/fixtures/law")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// 성공 출력: stdout JSON 한 줄, stderr 비어 있음, 종료 코드 0, 스키마 만족.
pub fn success(run: &Run) -> Value {
    let o = &run.outcome;
    assert_eq!(o.exit_code, 0, "stderr: {}", o.stderr);
    assert_eq!(o.stderr, "");
    assert!(o.stdout.ends_with('\n'), "끝에 줄바꿈이 있어야 한다");
    assert_eq!(o.stdout.matches('\n').count(), 1, "JSON은 한 줄이어야 한다");
    let value: Value = serde_json::from_str(&o.stdout).unwrap();
    assert_matches_schema(&value);
    value
}

/// 오류 출력: stdout 비어 있음, stderr JSON 한 줄, 스키마 만족. 오류 객체와 종료 코드를 돌려준다.
pub fn failure(run: &Run) -> Value {
    let o = &run.outcome;
    assert_eq!(o.stdout, "");
    assert!(o.stderr.ends_with('\n'), "끝에 줄바꿈이 있어야 한다");
    assert_eq!(o.stderr.matches('\n').count(), 1, "JSON은 한 줄이어야 한다");
    let value: Value = serde_json::from_str(&o.stderr).unwrap();
    assert_matches_schema(&value);
    assert_eq!(value["error"]["exit_code"], json!(o.exit_code));
    value["error"].clone()
}

/// 상세 응답: 표본(사전답변, ID 200000000000024111)에서 문서구분 코드를 바꾼 본문.
pub const DETAIL_ID: &str = "200000000000024111";

pub fn detail_body(type_code: &str) -> String {
    let mut value: Value = serde_json::from_str(&sample(
        "source-samples/detail-advance-ruling.response.json",
    ))
    .unwrap();
    value["data"]["ASIQTB002PR01"]["dcmDVO"]["ntstDcmClCd"] = json!(type_code);
    value.to_string()
}

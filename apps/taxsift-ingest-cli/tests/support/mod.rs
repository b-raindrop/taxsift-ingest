//! CLI 테스트가 함께 쓰는 도구. 각 테스트 파일에서 `mod support;`로 가져온다.
#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};
use taxsift_ingest_cli::{Context, Outcome, run};
use taxsift_ingest_core::http::{Request, Response, Transport, TransportError};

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
}

impl Transport for Fake {
    fn send(&self, request: &Request) -> Result<Response, TransportError> {
        self.requests.borrow_mut().push(request.clone());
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
    })
}

/// `now`는 UNIX 시각(초).
pub struct Run {
    pub outcome: Outcome,
    pub requests: Rc<RefCell<Vec<Request>>>,
}

pub fn run_at(
    args: &[&str],
    responses: Vec<Result<Response, TransportError>>,
    unix_seconds: u64,
) -> Run {
    let requests = Rc::new(RefCell::new(Vec::new()));
    let ctx = Context {
        nts: Box::new(Fake {
            responses: RefCell::new(responses.into()),
            requests: Rc::clone(&requests),
        }),
        now: Box::new(move || SystemTime::UNIX_EPOCH + Duration::from_secs(unix_seconds)),
    };
    let mut full = vec!["taxsift-ingest".to_string()];
    full.extend(args.iter().map(|a| a.to_string()));
    Run {
        outcome: run(full, &ctx),
        requests,
    }
}

/// 고정 시각 2026-11-18T05:21:00Z.
pub const NOW: u64 = 1_794_979_260;

pub fn run_with(args: &[&str], responses: Vec<Result<Response, TransportError>>) -> Run {
    run_at(args, responses, NOW)
}

/// 요청을 보내지 않아야 하는 명령.
pub fn run_offline(args: &[&str]) -> Run {
    let run = run_with(args, vec![]);
    assert!(
        run.requests.borrow().is_empty(),
        "요청을 보내면 안 된다: {:?}",
        run.requests.borrow()
    );
    run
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

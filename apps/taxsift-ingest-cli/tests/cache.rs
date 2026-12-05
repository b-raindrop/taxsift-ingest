//! 캐시·재시도·예산·간격·진단(`diagnostics`)과 `cache clear`. 가짜 전송과 시계를 쓰고 실제로 자거나 네트워크에 가지 않는다.

mod support;

use serde_json::{Value, json};
use support::*;

const SEARCH: [&str; 7] = [
    "ruling",
    "search",
    "상속주택",
    "--type",
    "inquiry",
    "--limit",
    "2",
];

fn inquiry_page1() -> String {
    sample("source-samples/search-inquiry-page1.response.json")
}

struct Rig {
    _dir: tempfile::TempDir,
    setup: Setup,
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let setup = Setup::new(Some(dir.path().to_path_buf()), NOW);
        Self { _dir: dir, setup }
    }

    fn nts(
        &self,
        args: &[&str],
        responses: Vec<
            Result<taxsift_ingest_core::http::Response, taxsift_ingest_core::http::TransportError>,
        >,
    ) -> Run {
        run_setup(args, responses, vec![], sentinel_oc, &self.setup)
    }

    fn law(
        &self,
        args: &[&str],
        responses: Vec<
            Result<taxsift_ingest_core::http::Response, taxsift_ingest_core::http::TransportError>,
        >,
    ) -> Run {
        run_setup(args, vec![], responses, sentinel_oc, &self.setup)
    }
}

fn diagnostics(value: &Value) -> (u64, u64, &str) {
    let d = &value["diagnostics"];
    (
        d["requests"].as_u64().unwrap(),
        d["retries"].as_u64().unwrap(),
        d["cache"].as_str().unwrap(),
    )
}

fn error_diagnostics(run: &Run) -> Value {
    let doc: Value = serde_json::from_str(&run.outcome.stderr).unwrap();
    doc["diagnostics"].clone()
}

// ---------- 진단 ----------

#[test]
fn first_search_reports_one_request_and_a_cache_miss() {
    let rig = Rig::new();
    let run = rig.nts(&SEARCH, vec![json_response(&inquiry_page1())]);
    let value = success(&run);
    assert_eq!(
        value["diagnostics"],
        json!({"requests": 1, "retries": 0, "cache": "miss", "elapsed_ms": 0})
    );
}

#[test]
fn second_identical_search_is_a_hit_without_any_request() {
    let rig = Rig::new();
    let first = success(&rig.nts(&SEARCH, vec![json_response(&inquiry_page1())]));
    rig.setup.set_unix(NOW + 300);

    let run = rig.nts(&SEARCH, vec![]);
    let second = success(&run);

    assert_eq!(second["items"], first["items"]);
    assert_eq!(second["pagination"], first["pagination"]);
    assert_eq!(diagnostics(&second), (0, 0, "hit"));
    assert!(run.requests.borrow().is_empty());
}

#[test]
fn the_same_query_for_another_type_does_not_reuse_the_cached_inquiry_result() {
    let rig = Rig::new();
    success(&rig.nts(&SEARCH, vec![json_response(&inquiry_page1())]));
    let mut advance = SEARCH;
    advance[4] = "advance-ruling";

    let run = rig.nts(
        &advance,
        vec![json_response(&sample(
            "source-samples/search-advance-ruling.response.json",
        ))],
    );
    let value = success(&run);

    assert_eq!(diagnostics(&value), (1, 0, "miss"));
    assert!(
        value["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["type"] == "advance-ruling"),
        "{}",
        value["items"]
    );
    // 다시 실행하면 각 유형이 자기 항목을 적중한다.
    let again = success(&rig.nts(&advance, vec![]));
    assert_eq!(diagnostics(&again), (0, 0, "hit"));
    assert_eq!(again["items"], value["items"]);
}

#[test]
fn retrieved_at_on_a_hit_is_the_time_the_data_was_first_fetched() {
    let rig = Rig::new();
    let first = success(&rig.nts(&SEARCH, vec![json_response(&inquiry_page1())]));
    assert_eq!(first["retrieved_at"], "2026-11-18T05:21:00Z");
    rig.setup.set_unix(NOW + 600);

    let second = success(&rig.nts(&SEARCH, vec![]));

    assert_eq!(second["retrieved_at"], "2026-11-18T05:21:00Z");
    assert_eq!(second["diagnostics"]["cache"], "hit");
}

#[test]
fn retrieved_at_on_a_miss_is_the_request_time() {
    let rig = Rig::new();
    rig.setup.set_unix(NOW + 5);
    let value = success(&rig.nts(&SEARCH, vec![json_response(&inquiry_page1())]));
    assert_eq!(value["retrieved_at"], "2026-11-18T05:21:05Z");
}

#[test]
fn search_cache_expires_after_one_hour() {
    let rig = Rig::new();
    success(&rig.nts(&SEARCH, vec![json_response(&inquiry_page1())]));

    rig.setup.set_unix(NOW + 3599);
    assert_eq!(diagnostics(&success(&rig.nts(&SEARCH, vec![]))).2, "hit");

    rig.setup.set_unix(NOW + 3600);
    let run = rig.nts(&SEARCH, vec![json_response(&inquiry_page1())]);
    let value = success(&run);
    assert_eq!(diagnostics(&value), (1, 0, "miss"));
    assert_eq!(value["retrieved_at"], "2026-11-18T06:21:00Z");
}

#[test]
fn detail_cache_survives_search_ttl_and_uses_the_stored_time() {
    let rig = Rig::new();
    let args = ["ruling", "get", "--id", DETAIL_ID];
    success(&rig.nts(&args, vec![json_response(&detail_body("02"))]));

    rig.setup.set_unix(NOW + 3 * 24 * 3600);
    let value = success(&rig.nts(&args, vec![]));

    assert_eq!(diagnostics(&value), (0, 0, "hit"));
    assert_eq!(value["retrieved_at"], "2026-11-18T05:21:00Z");
}

#[test]
fn the_next_related_page_is_served_from_the_cached_detail_without_a_request() {
    let rig = Rig::new();
    let id = "200000000000024078";
    let review = sample("source-samples/detail-review.response.json");
    let first = success(&rig.nts(
        &["precedent", "get", "--id", id],
        vec![json_response(&review)],
    ));
    assert_eq!(first["document"]["related_documents"]["next_offset"], 20);

    rig.setup.set_unix(NOW + 60);
    let run = rig.nts(
        &["precedent", "get", "--id", id, "--related-offset", "20"],
        vec![],
    );
    let second = success(&run);
    assert_eq!(diagnostics(&second), (0, 0, "hit"));
    assert!(run.requests.borrow().is_empty());
    assert_eq!(second["document"]["related_documents"]["offset"], 20);
    assert_eq!(second["document"]["related_documents"]["returned"], 5);
}

#[test]
fn no_cache_skips_the_read_reports_bypass_and_still_writes() {
    let rig = Rig::new();
    success(&rig.nts(&SEARCH, vec![json_response(&inquiry_page1())]));

    rig.setup.set_unix(NOW + 600);
    let mut args = vec!["--no-cache"];
    args.extend(SEARCH);
    let bypassed = rig.nts(&args, vec![json_response(&inquiry_page1())]);
    let value = success(&bypassed);
    assert_eq!(diagnostics(&value), (1, 0, "bypass"));
    assert_eq!(bypassed.requests.borrow().len(), 1);
    assert_eq!(value["retrieved_at"], "2026-11-18T05:31:00Z");

    rig.setup.set_unix(NOW + 900);
    let later = success(&rig.nts(&SEARCH, vec![]));
    assert_eq!(later["diagnostics"]["cache"], "hit");
    assert_eq!(later["retrieved_at"], "2026-11-18T05:31:00Z");
}

#[test]
fn no_cache_is_accepted_after_the_subcommand_too() {
    let rig = Rig::new();
    success(&rig.nts(&SEARCH, vec![json_response(&inquiry_page1())]));
    let mut args = SEARCH.to_vec();
    args.push("--no-cache");
    let value = success(&rig.nts(&args, vec![json_response(&inquiry_page1())]));
    assert_eq!(value["diagnostics"]["cache"], "bypass");
}

/// 문서번호 조회의 검색 응답: `number`와 정확히 같은 행 하나.
fn number_search_body(id: &str, number: &str) -> String {
    json!({"status": "SUCCESS", "message": null, "data": {"ASIPDI002PR01": {
        "top": [],
        "body": [{"dcm": {
            "DOC_ID": id,
            "NTST_DCM_CL_CD": "02",
            "DCM_RGT_DTM": "20261029000000",
            "NTST_DCM_DSCM_CNTN": number,
            "TTL": "제목",
            "LBL1_TTL": "질의회신",
        }}]
    }}})
    .to_string()
}

const DETAIL_NUMBER: &str = "사전-2026-법규재산-1381";

#[test]
fn some_reads_cached_and_some_not_is_partial() {
    let rig = Rig::new();
    // 상세(7일 캐시)를 받아 둔다.
    success(&rig.nts(
        &["ruling", "get", "--id", DETAIL_ID],
        vec![json_response(&detail_body("02"))],
    ));

    // 10분 뒤 문서번호 조회는 검색(새로)과 상세(적중)를 읽는다.
    rig.setup.set_unix(NOW + 600);
    let run = rig.nts(
        &["ruling", "get", "--number", DETAIL_NUMBER],
        vec![json_response(&number_search_body(DETAIL_ID, DETAIL_NUMBER))],
    );
    let value = success(&run);
    assert_eq!(diagnostics(&value), (1, 0, "partial"));
    // 읽은 자료 가운데 가장 이른 시각(적중한 상세를 처음 받은 때)이다.
    assert_eq!(value["retrieved_at"], "2026-11-18T05:21:00Z");
}

#[test]
fn unusable_cache_directory_runs_without_cache_and_reports_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("not-a-directory");
    std::fs::write(&file, b"x").unwrap();
    let setup = Setup::new(Some(file.join("cache")), NOW);

    let run = run_setup(
        &SEARCH,
        vec![json_response(&inquiry_page1())],
        vec![],
        sentinel_oc,
        &setup,
    );

    let value = success(&run);
    assert_eq!(diagnostics(&value), (1, 0, "unavailable"));
}

#[test]
fn no_cache_directory_at_all_reports_unavailable() {
    let setup = Setup::new(None, NOW);
    let run = run_setup(
        &SEARCH,
        vec![json_response(&inquiry_page1())],
        vec![],
        sentinel_oc,
        &setup,
    );
    assert_eq!(diagnostics(&success(&run)), (1, 0, "unavailable"));
}

#[test]
fn a_cache_file_that_is_not_ours_is_left_alone_and_the_run_succeeds_without_cache() {
    let rig = Rig::new();
    std::fs::write(rig.setup.cache_file(), b"definitely not sqlite").unwrap();

    let value = success(&rig.nts(&SEARCH, vec![json_response(&inquiry_page1())]));

    // 우리 캐시인지 알 수 없는 파일은 옮기거나 지우지 않는다(다른 프로그램의 파일일 수 있다).
    assert_eq!(diagnostics(&value), (1, 0, "unavailable"));
    assert_eq!(
        std::fs::read(rig.setup.cache_file()).unwrap(),
        b"definitely not sqlite"
    );
}

#[test]
fn every_document_carries_diagnostics_and_unread_ones_say_none() {
    let caps = success(&run_offline(&["capabilities"]));
    assert_eq!(
        caps["diagnostics"],
        json!({"requests": 0, "retries": 0, "cache": "none", "elapsed_ms": 0})
    );

    let invalid = run_offline(&["ruling", "search", "상속주택"]);
    failure(&invalid);
    assert_eq!(
        error_diagnostics(&invalid),
        json!({"requests": 0, "retries": 0, "cache": "none", "elapsed_ms": 0})
    );

    let no_key = run_law_without_oc(&["law", "search", "상속세"], vec![]);
    failure(&no_key);
    assert_eq!(error_diagnostics(&no_key)["cache"], "none");
}

#[test]
fn error_documents_report_what_happened_before_the_failure() {
    let rig = Rig::new();
    let run = rig.nts(
        &SEARCH,
        vec![json_response(&sample(
            "source-samples/error-unknown-action.response.json",
        ))],
    );
    failure(&run);
    assert_eq!(
        error_diagnostics(&run),
        json!({"requests": 1, "retries": 0, "cache": "miss", "elapsed_ms": 0})
    );
}

#[test]
fn failures_are_not_cached_so_the_same_command_asks_again() {
    let rig = Rig::new();
    let fail = || json_response(&sample("source-samples/error-unknown-action.response.json"));
    failure(&rig.nts(&SEARCH, vec![fail()]));
    let again = rig.nts(&SEARCH, vec![fail()]);
    failure(&again);
    assert_eq!(again.requests.borrow().len(), 1);
}

// ---------- 재시도·예산 ----------

fn status_response(
    status: u16,
) -> Result<taxsift_ingest_core::http::Response, taxsift_ingest_core::http::TransportError> {
    Ok(taxsift_ingest_core::http::Response {
        status,
        content_type: Some("text/plain".to_string()),
        body: Vec::new(),
        retry_after: None,
    })
}

#[test]
fn a_transient_503_is_retried_and_counted_in_diagnostics() {
    let rig = Rig::new();
    let run = rig.nts(
        &SEARCH,
        vec![status_response(503), json_response(&inquiry_page1())],
    );
    let value = success(&run);
    assert_eq!(diagnostics(&value), (2, 1, "miss"));
    assert_eq!(run.requests.borrow().len(), 2);
    // 1초 백오프(가짜 난수는 상한을 돌려준다) 뒤 재시도도 요청 간격(3초)을 지킨다.
    assert_eq!(run.sleeps_ms(), vec![1000, 2000]);
    assert_eq!(value["diagnostics"]["elapsed_ms"], 3000);
}

#[test]
fn a_persistent_503_ends_as_source_format_http_status_after_three_attempts() {
    let rig = Rig::new();
    let run = rig.nts(
        &SEARCH,
        vec![
            status_response(503),
            status_response(503),
            status_response(503),
        ],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 7);
    assert_eq!(error["code"], "source_format");
    assert_eq!(error["details"]["http_status"], 503);
    assert_eq!(error["details"]["reason"], "http_status");
    let d = error_diagnostics(&run);
    assert_eq!(
        (d["requests"].as_u64(), d["retries"].as_u64()),
        (Some(3), Some(2))
    );
}

#[test]
fn a_bad_request_is_not_retried() {
    let rig = Rig::new();
    let run = rig.nts(&SEARCH, vec![status_response(400)]);
    failure(&run);
    assert_eq!(run.requests.borrow().len(), 1);
    assert_eq!(error_diagnostics(&run)["retries"], 0);
}

#[test]
fn timeouts_are_retried_and_then_reported_as_network() {
    let rig = Rig::new();
    let timeout = || Err(taxsift_ingest_core::http::TransportError::Timeout);
    let run = rig.nts(&SEARCH, vec![timeout(), timeout(), timeout()]);
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 8);
    assert_eq!(error["code"], "network");
    assert_eq!(error["details"]["reason"], "timeout");
    assert_eq!(error_diagnostics(&run)["requests"], 3);
}

#[test]
fn exhausting_the_run_time_budget_is_network_budget_exceeded_and_a_rerun_resumes_from_cache() {
    let dir = tempfile::tempdir().unwrap();
    let mut setup = Setup::new(Some(dir.path().to_path_buf()), NOW);
    // 요청 하나가 61초 걸린다고 하면 검색이 끝난 뒤 상세 요청은 60초 예산을 넘어 보내지 못한다.
    setup.request_latency_ms = 61_000;
    let args = ["ruling", "get", "--number", DETAIL_NUMBER];
    let search = || json_response(&number_search_body(DETAIL_ID, DETAIL_NUMBER));
    let detail = || json_response(&detail_body("02"));

    let first = run_setup(&args, vec![search(), detail()], vec![], sentinel_oc, &setup);

    let error = failure(&first);
    assert_eq!(first.outcome.exit_code, 8);
    assert_eq!(error["code"], "network");
    assert_eq!(error["retryable"], true);
    assert_eq!(error["details"]["reason"], "budget_exceeded");
    assert_eq!(error["details"]["source"], "taxlaw.nts.go.kr");
    assert_eq!(
        first.requests.borrow().len(),
        1,
        "상세 요청은 보내지 않았다"
    );
    assert_eq!(error_diagnostics(&first)["requests"], 1);

    // 같은 명령을 다시 실행하면 받아 둔 검색은 캐시에서 읽고 상세만 요청한다.
    setup.set_unix(NOW + 120);
    setup.request_latency_ms = 0;
    let second = run_setup(&args, vec![detail()], vec![], sentinel_oc, &setup);
    let value = success(&second);
    assert_eq!(diagnostics(&value), (1, 0, "partial"));
}

// ---------- 간격 ----------

#[test]
fn consecutive_runs_sharing_the_cache_file_keep_the_nts_interval() {
    let rig = Rig::new();
    let first = rig.nts(&SEARCH, vec![json_response(&inquiry_page1())]);
    success(&first);
    assert!(first.sleeps_ms().is_empty(), "첫 요청은 기다리지 않는다");

    // 시계는 그대로(같은 순간에 다른 프로세스가 시작한 것과 같다). 다른 검색어라 캐시에 없다.
    let mut args = SEARCH.to_vec();
    args[2] = "증여";
    let second = rig.nts(&args, vec![json_response(&inquiry_page1())]);
    success(&second);
    assert_eq!(second.sleeps_ms(), vec![3000]);
}

#[test]
fn law_requests_are_spaced_two_seconds_across_runs() {
    let rig = Rig::new();
    let body = sample("law-samples/search-law.response.json");
    success(&rig.law(&["law", "search", "상속세"], vec![json_response(&body)]));
    let second = rig.law(&["law", "search", "증여세"], vec![json_response(&body)]);
    success(&second);
    assert_eq!(second.sleeps_ms(), vec![2000]);
}

#[test]
fn cache_hits_do_not_wait() {
    let rig = Rig::new();
    success(&rig.nts(&SEARCH, vec![json_response(&inquiry_page1())]));
    let hit = rig.nts(&SEARCH, vec![]);
    success(&hit);
    assert!(hit.sleeps_ms().is_empty());
}

// ---------- 인증키 ----------

#[test]
fn law_reads_are_never_cached_so_the_key_never_reaches_the_cache_files() {
    let rig = Rig::new();
    let body = sample("law-samples/search-law.response.json")
        .replace("OC=***", &format!("OC={SENTINEL_OC}"));
    assert!(body.contains(SENTINEL_OC), "표본에 OC 링크가 있어야 한다");

    let first = success(&rig.law(&["law", "search", "상속세"], vec![json_response(&body)]));
    // 인증키를 쓰는 원천이라 캐시하지 않는다. 캐시를 읽지도 쓰지도 않았으므로 `none`이다.
    assert_eq!(diagnostics(&first), (1, 0, "none"));

    rig.setup.set_unix(NOW + 60);
    let second = success(&rig.law(&["law", "search", "상속세"], vec![json_response(&body)]));
    assert_eq!(
        diagnostics(&second),
        (1, 0, "none"),
        "같은 검색도 다시 요청한다"
    );

    for entry in std::fs::read_dir(rig.setup.cache_dir.as_ref().unwrap()).unwrap() {
        let path = entry.unwrap().path();
        let bytes = std::fs::read(&path).unwrap();
        assert!(
            !bytes
                .windows(SENTINEL_OC.len())
                .any(|w| w == SENTINEL_OC.as_bytes()),
            "{}에 인증키가 있다",
            path.display()
        );
    }
}

// ---------- cache clear ----------

#[test]
fn cache_clear_removes_the_cache_file_and_reports_it() {
    let rig = Rig::new();
    success(&rig.nts(&SEARCH, vec![json_response(&inquiry_page1())]));
    let file = rig.setup.cache_file();
    assert!(file.exists());

    let run = rig.nts(&["cache", "clear"], vec![]);
    let value = success(&run);

    assert_eq!(value["kind"], "cache_result");
    assert_eq!(value["action"], "clear");
    assert_eq!(value["path"], file.display().to_string());
    assert_eq!(value["removed"], true);
    assert_eq!(
        value["diagnostics"],
        json!({"requests": 0, "retries": 0, "cache": "none", "elapsed_ms": 0})
    );
    assert!(!file.exists());
    for suffix in ["-wal", "-shm"] {
        assert!(!std::path::Path::new(&format!("{}{suffix}", file.display())).exists());
    }
    assert!(run.requests.borrow().is_empty());
    // 지운 뒤에는 다시 원천에 묻는다.
    let after = rig.nts(&SEARCH, vec![json_response(&inquiry_page1())]);
    assert_eq!(diagnostics(&success(&after)), (1, 0, "miss"));
}

#[test]
fn cache_clear_twice_reports_removed_false_the_second_time() {
    let rig = Rig::new();
    success(&rig.nts(&SEARCH, vec![json_response(&inquiry_page1())]));
    assert_eq!(
        success(&rig.nts(&["cache", "clear"], vec![]))["removed"],
        true
    );
    assert_eq!(
        success(&rig.nts(&["cache", "clear"], vec![]))["removed"],
        false
    );
}

#[test]
fn cache_clear_leaves_a_file_that_is_not_our_cache_and_says_so() {
    let rig = Rig::new();
    let file = rig.setup.cache_file();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, b"someone else").unwrap();
    for suffix in ["-wal", "-shm"] {
        std::fs::write(format!("{}{suffix}", file.display()), b"theirs").unwrap();
    }

    let run = rig.nts(&["cache", "clear"], vec![]);
    let error = failure(&run);

    assert_eq!(error["code"], "config_missing");
    let message = error["message"].as_str().unwrap();
    assert!(message.contains("캐시가 아니"), "{message}");
    assert_eq!(std::fs::read(&file).unwrap(), b"someone else");
    for suffix in ["-wal", "-shm"] {
        assert_eq!(
            std::fs::read(format!("{}{suffix}", file.display())).unwrap(),
            b"theirs"
        );
    }
}

#[test]
fn cache_clear_leaves_wal_and_shm_when_there_is_no_cache_file() {
    let rig = Rig::new();
    let file = rig.setup.cache_file();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    for suffix in ["-wal", "-shm"] {
        std::fs::write(format!("{}{suffix}", file.display()), b"theirs").unwrap();
    }

    let value = success(&rig.nts(&["cache", "clear"], vec![]));

    assert_eq!(value["removed"], false);
    for suffix in ["-wal", "-shm"] {
        assert!(std::path::Path::new(&format!("{}{suffix}", file.display())).exists());
    }
}

#[test]
fn cache_clear_does_not_create_the_cache_directory() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("never-created");
    let setup = Setup::new(Some(target.clone()), NOW);
    let value = success(&run_setup(
        &["cache", "clear"],
        vec![],
        vec![],
        sentinel_oc,
        &setup,
    ));
    assert_eq!(value["removed"], false);
    assert!(!target.exists());
}

#[test]
fn cache_clear_without_a_cache_directory_has_a_null_path() {
    let setup = Setup::new(None, NOW);
    let value = success(&run_setup(
        &["cache", "clear"],
        vec![],
        vec![],
        sentinel_oc,
        &setup,
    ));
    assert_eq!(value["path"], Value::Null);
    assert_eq!(value["removed"], false);
}

#[test]
fn cache_clear_rejects_text_format_like_capabilities() {
    let run = run_offline(&["cache", "clear", "--format", "text"]);
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--format");
    assert_eq!(error["details"]["allowed_values"], json!(["json"]));
    assert!(error["message"].as_str().unwrap().contains("cache clear"));
}

#[test]
fn no_cache_is_rejected_where_nothing_is_read() {
    for args in [
        &["cache", "clear", "--no-cache"][..],
        &["--no-cache", "cache", "clear"][..],
        &["capabilities", "--no-cache"][..],
        // 법령은 캐시하지 않으므로 `--no-cache`가 할 일이 없다.
        &["--no-cache", "law", "search", "상속세"][..],
        &["law", "get", "--law-id", "001561", "--no-cache"][..],
    ] {
        let run = run_offline(args);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2, "{args:?}");
        assert_eq!(error["code"], "invalid_argument", "{args:?}");
        assert_eq!(error["details"]["argument"], "--no-cache", "{args:?}");
    }
}

#[test]
fn no_cache_on_a_law_command_names_that_command_and_suggests_nothing_unrelated() {
    for (args, name) in [
        (&["--no-cache", "law", "search", "상속세"][..], "law search"),
        (
            &["law", "get", "--law-id", "001561", "--no-cache"][..],
            "law get",
        ),
        (
            &[
                "law",
                "article",
                "--law-id",
                "001561",
                "--article",
                "1",
                "--no-cache",
            ][..],
            "law article",
        ),
    ] {
        let error = failure(&run_offline(args));
        let message = error["message"].as_str().unwrap();
        assert!(message.contains(name), "{args:?}: {message}");
        assert!(!message.contains("capabilities"), "{args:?}: {message}");
        // 인자를 다시 만들어 줄 수 없으므로(검색어, 법령ID) 반쪽짜리 명령을 추천하지 않는다.
        assert_eq!(error["suggested_commands"], json!([]), "{args:?}");
    }
}

#[test]
fn cache_without_a_subcommand_is_invalid_argument() {
    let run = run_offline(&["cache"]);
    assert_eq!(failure(&run)["code"], "invalid_argument");
}

// ---------- capabilities ----------

#[test]
fn capabilities_lists_no_cache_cache_clear_and_the_cache_dir_config() {
    let caps = success(&run_offline(&["capabilities"]));
    let globals = caps["global_arguments"].as_array().unwrap();
    let no_cache = globals.iter().find(|a| a["name"] == "--no-cache").unwrap();
    assert_eq!(no_cache["kind"], "flag");
    assert_eq!(no_cache["default"], Value::Null);
    assert_eq!(no_cache["status"], "supported");

    let commands = caps["commands"].as_array().unwrap();
    let clear = commands
        .iter()
        .find(|c| c["name"] == "cache clear")
        .unwrap();
    assert_eq!(clear["status"], "supported");
    assert_eq!(clear["arguments"], json!([]));
    assert!(
        !commands.iter().any(|c| c["arguments"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["name"] == "--no-cache")),
        "전역 인자는 명령별 목록에 되풀이하지 않는다"
    );

    assert_eq!(
        caps["config"]["cache_dir"],
        json!({
            "env": ["TAXSIFT_INGEST_CACHE_DIR"],
            "defaults": {
                "macos": "~/Library/Caches/taxsift-ingest",
                "linux": "$XDG_CACHE_HOME/taxsift-ingest 또는 ~/.cache/taxsift-ingest",
                "windows": "%LOCALAPPDATA%\\taxsift-ingest"
            },
            "file_name": "cache.sqlite3"
        })
    );
}

#[test]
fn schema_version_is_one_point_twelve_in_the_new_kinds() {
    let rig = Rig::new();
    let clear = success(&rig.nts(&["cache", "clear"], vec![]));
    assert_eq!(clear["schema_version"], "1.13");
}

#[test]
fn help_lists_the_cache_command_and_the_no_cache_flag() {
    let help = run_offline(&["--help"]).outcome.stdout;
    assert!(help.contains("cache"), "{help}");
    assert!(help.contains("--no-cache"), "{help}");
}

#[test]
fn cache_clear_that_cannot_remove_the_file_is_a_config_error_naming_the_path() {
    let dir = tempfile::tempdir().unwrap();
    // 캐시 파일 자리에 폴더가 있어서 지울 수 없다.
    let blocked = dir.path().join("cache.sqlite3");
    std::fs::create_dir(&blocked).unwrap();
    let setup = Setup::new(Some(dir.path().to_path_buf()), NOW);

    let run = run_setup(&["cache", "clear"], vec![], vec![], sentinel_oc, &setup);

    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 3);
    assert_eq!(error["code"], "config_missing");
    assert_eq!(
        error["details"]["sources_checked"],
        json!([blocked.display().to_string()])
    );
    assert!(blocked.exists(), "지우지 못했으므로 그대로 있다");
}

#[cfg(unix)]
#[test]
fn cache_clear_refuses_a_symlinked_cache_file_and_leaves_link_and_target_alone() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("precious");
    std::fs::write(&target, b"keep").unwrap();
    let link = dir.path().join("cache.sqlite3");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let setup = Setup::new(Some(dir.path().to_path_buf()), NOW);

    let run = run_setup(&["cache", "clear"], vec![], vec![], sentinel_oc, &setup);

    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 3);
    assert_eq!(error["code"], "config_missing");
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(std::fs::read(&target).unwrap(), b"keep");
}

#[cfg(unix)]
#[test]
fn a_symlinked_cache_file_is_not_used_by_a_search() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("precious");
    std::fs::write(&target, b"keep").unwrap();
    std::os::unix::fs::symlink(&target, dir.path().join("cache.sqlite3")).unwrap();
    let setup = Setup::new(Some(dir.path().to_path_buf()), NOW);

    let run = run_setup(
        &SEARCH,
        vec![json_response(&inquiry_page1())],
        vec![],
        sentinel_oc,
        &setup,
    );

    assert_eq!(diagnostics(&success(&run)), (1, 0, "unavailable"));
    assert_eq!(std::fs::read(&target).unwrap(), b"keep");
}

#[test]
fn a_law_budget_exceeded_hint_does_not_promise_cached_progress() {
    let dir = tempfile::tempdir().unwrap();
    let mut setup = Setup::new(Some(dir.path().to_path_buf()), NOW);
    // 현행 전문 요청이 61초 걸려 시행본 목록 요청은 예산을 넘어 보내지 못한다.
    setup.request_latency_ms = 61_000;
    let run = run_setup(
        &["law", "get", "--law-id", "001561"],
        vec![],
        vec![
            json_response(&sample("law-samples/get-eflaw-id.response.json")),
            json_response(&law_fixture("eflaw-lid-001561.json")),
        ],
        sentinel_oc,
        &setup,
    );
    let error = failure(&run);
    assert_eq!(error["details"]["reason"], "budget_exceeded");
    let hint = error["hint"].as_str().unwrap();
    // 법령은 캐시하지 않으므로 다시 실행해도 받은 것을 재사용하지 못한다. 그렇게 약속하지 않는다.
    assert!(!hint.contains("캐시에 남아"), "{hint}");
    assert!(!hint.contains("더 적은 요청"), "{hint}");
}

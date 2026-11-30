//! `bill search`, `bill get`(#74): 가짜 전송과 고정 시계로 출력 계약과 오류를 확인한다.

mod support;

use serde_json::{Map, Value, json};
use support::*;
use taxsift_ingest_core::http::{Request, Response, TransportError};

type Responses = Vec<Result<Response, TransportError>>;

const T0: &str = "2026-11-18T05:21:00Z";
const JONGBU: &str = "PRC_U2N2E0T7Y0I5C1L3X5C1S2U4O6H0C8";
const ALTERNATIVE: &str = "PRC_H2N1X1L1J2H9P1B8E5L5T2X2B3N2N5";
const AMENDMENT: &str = "PRC_K2C2I1Y2A2F3F1P6M3H1J0V4Z8Y3U0";
const SANGSOK: &str = "상속세 및 증여세법";

fn param(request: &Request, key: &str) -> Option<String> {
    request
        .query
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.clone())
}

/// 열린국회정보는 성공·오류 모두 `text/html`로 온다(실측).
fn html(body: &str) -> Result<Response, TransportError> {
    Ok(Response {
        status: 200,
        content_type: Some("text/html;charset=UTF-8".to_string()),
        body: body.as_bytes().to_vec(),
        retry_after: None,
    })
}

fn assembly_sample(name: &str) -> Result<Response, TransportError> {
    html(&sample(&format!("assembly-samples/{name}.response.json")))
}

fn info_200() -> Result<Response, TransportError> {
    html(r#"{"RESULT":{"CODE":"INFO-200","MESSAGE":"해당하는 데이터가 없습니다."}}"#)
}

fn result_code(code: &str, message: &str) -> Result<Response, TransportError> {
    html(&json!({"RESULT": {"CODE": code, "MESSAGE": message}}).to_string())
}

/// 열린국회정보 성공 응답 모양(assembly-interface.md 5절).
fn wrap(service: &str, total: u64, rows: Vec<Value>) -> String {
    let mut body = Map::new();
    body.insert(
        service.to_string(),
        json!([
            {"head": [
                {"list_total_count": total},
                {"RESULT": {"CODE": "INFO-000", "MESSAGE": "정상 처리되었습니다."}}
            ]},
            {"row": rows}
        ]),
    );
    Value::Object(body).to_string()
}

fn receipt(id: &str, eraco: &str, bill_no: &str) -> Result<Response, TransportError> {
    html(&wrap(
        "BILLRCPV2",
        1,
        vec![json!({"ERACO": eraco, "BILL_ID": id, "BILL_NO": bill_no, "BILL_KIND": "법률안"})],
    ))
}

fn service(request: &Request) -> String {
    request.url.rsplit('/').next().unwrap().to_string()
}

fn services(run: &Run) -> Vec<String> {
    run.assembly_requests.borrow().iter().map(service).collect()
}

/// 예시와 비교한다. 예시에는 진단이 없고 시각은 이 실행의 값으로 바꾼다.
fn assert_matches_example(mut value: Value, name: &str, requests: u64) {
    assert_eq!(value["diagnostics"]["requests"], requests, "{value}");
    assert_eq!(value["diagnostics"]["cache"], "none");
    value.as_object_mut().unwrap().remove("diagnostics");
    let mut expected = example(name);
    expected["retrieved_at"] = json!(T0);
    assert_eq!(value, expected);
}

fn search_args<'a>(extra: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec!["bill", "search", SANGSOK, "--assembly", "21"];
    args.extend_from_slice(extra);
    args
}

fn jongbu_with_every_part() -> Responses {
    vec![
        assembly_sample("receipt-jongbu"),
        assembly_sample("allbill-jongbu"),
        assembly_sample("summary-jongbu"),
        assembly_sample("judge-conf-keyed"),
        info_200(),
    ]
}

fn text_bill_run(args: &[&str], responses: Responses) -> Run {
    let mut full = args.to_vec();
    full.extend(["--format", "text"]);
    run_bill(&full, responses)
}

// ---------- bill search ----------

#[test]
fn bill_search_success_matches_the_contract_example() {
    let run = run_bill(
        &search_args(&["--result", "passed"]),
        vec![assembly_sample("allbill-result-passed")],
    );
    let value = success(&run);
    assert_matches_example(value, "bill-search.json", 1);
    assert_eq!(run.key_calls.get(), 1);
}

#[test]
fn bill_search_sends_the_key_the_assembly_and_every_filter_to_allbillv2() {
    let run = run_bill(
        &search_args(&[
            "--proposer-kind",
            "committee-chair",
            "--result",
            "passed-amended",
            "--page",
            "2",
            "--limit",
            "5",
        ]),
        vec![info_200()],
    );
    let value = success(&run);
    let requests = run.assembly_requests.borrow();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(
        request.url,
        "https://open.assembly.go.kr/portal/openapi/ALLBILLV2"
    );
    for (key, expected) in [
        ("KEY", SENTINEL_ASSEMBLY_KEY),
        ("Type", "json"),
        ("pIndex", "2"),
        ("pSize", "5"),
        ("ERACO", "제21대"),
        ("BILL_NM", SANGSOK),
        ("PPSR_KND", "위원장"),
        ("RGS_CONF_RSLT", "수정가결"),
    ] {
        assert_eq!(param(request, key).as_deref(), Some(expected), "{key}");
    }
    assert_eq!(
        value["request"],
        json!({"query": SANGSOK, "assembly": 21, "proposer_kind": "committee-chair",
            "result": "passed-amended", "page": 2, "limit": 5})
    );
}

#[test]
fn bill_search_trims_the_query_and_leaves_unused_filters_null() {
    let run = run_bill(
        &["bill", "search", "  법인세법 ", "--assembly", "22"],
        vec![info_200()],
    );
    let value = success(&run);
    let request = &run.assembly_requests.borrow()[0];
    assert_eq!(param(request, "BILL_NM").as_deref(), Some("법인세법"));
    assert_eq!(param(request, "PPSR_KND"), None);
    assert_eq!(param(request, "RGS_CONF_RSLT"), None);
    assert_eq!(param(request, "pSize").as_deref(), Some("10"));
    assert_eq!(
        value["request"],
        json!({"query": "법인세법", "assembly": 22, "proposer_kind": null,
            "result": null, "page": 1, "limit": 10})
    );
}

#[test]
fn bill_search_without_results_prints_empty_items_and_zero_total() {
    let value = success(&run_bill(&search_args(&[]), vec![info_200()]));
    assert_eq!(value["items"], json!([]));
    assert_eq!(value["pagination"]["total"], 0);
    assert_eq!(value["pagination"]["has_more"], false);
    assert_eq!(value["attribution"], "열린국회정보");
}

#[test]
fn search_argument_errors_come_before_the_key_lookup_and_any_request() {
    let long = "가".repeat(201);
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (vec!["bill", "search", "   ", "--assembly", "21"], "<QUERY>"),
        (vec!["bill", "search", &long, "--assembly", "21"], "<QUERY>"),
        (
            vec!["bill", "search", "a", "--assembly", "16"],
            "--assembly",
        ),
        (
            vec!["bill", "search", "a", "--assembly", "23"],
            "--assembly",
        ),
        (
            vec!["bill", "search", "a", "--assembly", "300"],
            "--assembly",
        ),
        (
            vec!["bill", "search", "a", "--assembly", "21", "--limit", "101"],
            "--limit",
        ),
        (
            vec!["bill", "search", "a", "--assembly", "21", "--limit", "0"],
            "--limit",
        ),
        (
            vec!["bill", "search", "a", "--assembly", "21", "--page", "1001"],
            "--page",
        ),
        (
            vec!["bill", "search", "a", "--assembly", "21", "--page", "0"],
            "--page",
        ),
    ];
    for (args, argument) in cases {
        let run = run_assembly(&args, vec![], missing_assembly_key);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2, "{args:?}");
        assert_eq!(error["code"], "invalid_argument", "{args:?}");
        assert_eq!(error["details"]["argument"], argument, "{args:?}");
        assert_eq!(run.key_calls.get(), 0, "{args:?}: 키를 읽으면 안 된다");
        assert!(run.assembly_requests.borrow().is_empty());
    }
}

#[test]
fn assembly_range_error_names_the_given_value_and_the_range() {
    for value in ["16", "300"] {
        let run = run_assembly(
            &["bill", "search", "a", "--assembly", value],
            vec![],
            missing_assembly_key,
        );
        let error = failure(&run);
        assert_eq!(error["details"]["value"], value);
        assert_eq!(error["details"]["min"], 17);
        assert_eq!(error["details"]["max"], 22);
    }
}

#[test]
fn missing_assembly_and_unknown_filter_values_are_invalid_argument() {
    let run = run_offline(&["bill", "search", "법인세법"]);
    let error = failure(&run);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--assembly");

    let cases: [(&[&str], &str, Value); 2] = [
        (
            &["--proposer-kind", "president"],
            "--proposer-kind",
            json!(["member", "government", "committee-chair"]),
        ),
        (
            &["--result", "rejected"],
            "--result",
            json!(["passed", "passed-original", "passed-amended"]),
        ),
    ];
    for (extra, argument, allowed) in cases {
        let run = run_offline(&search_args(extra));
        let error = failure(&run);
        assert_eq!(error["details"]["argument"], argument);
        assert_eq!(error["details"]["allowed_values"], allowed);
    }
}

// ---------- bill get ----------

#[test]
fn bill_get_with_every_part_matches_the_contract_example() {
    let run = run_bill(
        &[
            "bill",
            "get",
            "--id",
            JONGBU,
            "--include",
            "merged-bills",
            "--include",
            "meetings",
            "--include",
            "proposal-reason",
            "--include",
            "meetings",
        ],
        jongbu_with_every_part(),
    );
    let value = success(&run);
    assert_eq!(
        services(&run),
        [
            "BILLRCPV2",
            "ALLBILLV2",
            "BPMBILLSUMMARY",
            "BILLJUDGECONF",
            "TVBPMBILL11"
        ]
    );
    for request in run.assembly_requests.borrow().iter() {
        assert_eq!(
            param(request, "KEY").as_deref(),
            Some(SENTINEL_ASSEMBLY_KEY)
        );
    }
    assert_matches_example(value, "bill-document.json", 5);
}

#[test]
fn bill_get_merged_bills_matches_the_contract_example() {
    let run = run_bill(
        &[
            "bill",
            "get",
            "--id",
            ALTERNATIVE,
            "--include",
            "merged-bills",
        ],
        vec![
            receipt(ALTERNATIVE, "제21대", "2113613"),
            assembly_sample("allbill-alternative"),
            assembly_sample("bill-search-alternative-ref"),
        ],
    );
    let value = success(&run);
    let requests = run.assembly_requests.borrow();
    assert_eq!(param(&requests[2], "AGE").as_deref(), Some("21"));
    assert_eq!(
        param(&requests[2], "BILL_ID_REF").as_deref(),
        Some(ALTERNATIVE)
    );
    assert_matches_example(value, "bill-document-merged.json", 3);
}

#[test]
fn bill_get_without_include_reads_two_services_and_leaves_the_parts_null() {
    let run = run_bill(
        &["bill", "get", "--id", JONGBU],
        vec![
            assembly_sample("receipt-jongbu"),
            assembly_sample("allbill-jongbu"),
        ],
    );
    let value = success(&run);
    assert_eq!(services(&run), ["BILLRCPV2", "ALLBILLV2"]);
    let requests = run.assembly_requests.borrow();
    assert_eq!(param(&requests[0], "BILL_ID").as_deref(), Some(JONGBU));
    assert_eq!(param(&requests[1], "ERACO").as_deref(), Some("제21대"));
    assert_eq!(param(&requests[1], "BILL_ID").as_deref(), Some(JONGBU));
    assert_eq!(value["request"], json!({"id": JONGBU, "include": []}));
    assert_eq!(value["bill"]["id"], JONGBU);
    for part in ["proposal_reason", "meetings", "merged_bills"] {
        assert!(value[part].is_null(), "{part}");
    }
}

#[test]
fn assembly_requests_are_three_seconds_apart_within_a_run() {
    let run = run_bill(
        &[
            "bill",
            "get",
            "--id",
            JONGBU,
            "--include",
            "proposal-reason",
            "--include",
            "meetings",
            "--include",
            "merged-bills",
        ],
        jongbu_with_every_part(),
    );
    success(&run);
    assert_eq!(run.sleeps_ms(), vec![3000, 3000, 3000, 3000]);
}

#[test]
fn get_argument_errors_come_before_the_key_lookup() {
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (vec!["bill", "get", "--id", "abc"], "--id"),
        (vec!["bill", "get", "--id", "PRC_short"], "--id"),
        (vec!["bill", "get", "--id", "12345678901"], "--id"),
        (
            vec!["bill", "get", "--id", JONGBU, "--include", "votes"],
            "--include",
        ),
        (vec!["bill", "get"], "--id"),
    ];
    for (args, argument) in cases {
        let run = run_assembly(&args, vec![], missing_assembly_key);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2, "{args:?}");
        assert_eq!(error["code"], "invalid_argument", "{args:?}");
        assert_eq!(error["details"]["argument"], argument, "{args:?}");
        assert_eq!(run.key_calls.get(), 0, "{args:?}");
        assert!(run.assembly_requests.borrow().is_empty());
    }
}

// ---------- 인증키·캐시 ----------

#[test]
fn bill_commands_without_key_are_config_missing_before_any_request() {
    for args in [search_args(&[]), vec!["bill", "get", "--id", JONGBU]] {
        let run = run_assembly(&args, vec![], missing_assembly_key);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 3, "{args:?}");
        assert_eq!(error["code"], "config_missing");
        assert_eq!(
            error["details"]["sources_checked"],
            json!([
                "env:TAXSIFT_INGEST_ASSEMBLY_KEY",
                "file:/nonexistent/config.json#assembly.key"
            ])
        );
        assert!(
            error["hint"]
                .as_str()
                .unwrap()
                .contains("TAXSIFT_INGEST_ASSEMBLY_KEY")
        );
        assert_eq!(run.key_calls.get(), 1);
        assert!(run.assembly_requests.borrow().is_empty());
    }
}

#[test]
fn bill_commands_do_not_read_the_law_key() {
    let run = run_bill(&search_args(&[]), vec![info_200()]);
    success(&run);
    assert_eq!(run.oc_calls.get(), 0);
    assert!(run.law_requests.borrow().is_empty());
}

#[test]
fn bill_commands_reject_no_cache_naming_the_command() {
    let cases: [(Vec<&str>, &str); 2] = [
        (search_args(&["--no-cache"]), "bill search"),
        (
            vec!["bill", "get", "--id", JONGBU, "--no-cache"],
            "bill get",
        ),
    ];
    for (args, name) in cases {
        let run = run_offline(&args);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2, "{args:?}");
        assert_eq!(error["code"], "invalid_argument");
        assert_eq!(error["details"]["argument"], "--no-cache");
        assert!(error["message"].as_str().unwrap().contains(name), "{error}");
        assert!(error["hint"].as_str().unwrap().contains("bill"), "{error}");
    }
}

#[test]
fn bill_commands_never_touch_the_cache_file() {
    let run = run_bill(&search_args(&[]), vec![info_200()]);
    let value = success(&run);
    assert_eq!(value["diagnostics"]["cache"], "none");
    assert!(!run.cache_dir.join("cache.sqlite3").exists());
}

// ---------- 오류 ----------

#[test]
fn plenary_amendment_matches_the_unsupported_error_example() {
    let run = run_bill(
        &["bill", "get", "--id", AMENDMENT],
        vec![
            assembly_sample("amendment-receipt-empty"),
            assembly_sample("detail-sangsok-amendment"),
        ],
    );
    let mut error = serde_json::from_str::<Value>(&run.outcome.stderr).unwrap();
    failure(&run);
    assert_eq!(services(&run), ["BILLRCPV2", "BILLINFODETAIL"]);
    error.as_object_mut().unwrap().remove("diagnostics");
    assert_eq!(error, example("error-bill-unsupported.json"));
}

#[test]
fn bill_of_assembly_sixteen_is_unsupported_after_the_receipt() {
    let run = run_bill(
        &["bill", "get", "--id", "027395"],
        vec![receipt("027395", "제16대", "162345")],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(error["code"], "unsupported");
    assert_eq!(error["details"]["value"], "027395");
    assert!(error["hint"].as_str().unwrap().contains("17~22대"));
    assert_eq!(services(&run), ["BILLRCPV2"]);
}

#[test]
fn unknown_bill_is_not_found_bill_with_exit_four() {
    let run = run_bill(
        &["bill", "get", "--id", JONGBU],
        vec![info_200(), info_200()],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 4);
    assert_eq!(error["code"], "not_found");
    assert_eq!(error["details"], json!({"target": "bill", "id": JONGBU}));
    assert!(error["hint"].as_str().unwrap().contains("bill search"));
    assert_eq!(services(&run), ["BILLRCPV2", "BILLINFODETAIL"]);
}

#[test]
fn invalid_key_is_source_auth_for_the_assembly_source() {
    let run = run_bill(
        &search_args(&[]),
        vec![assembly_sample("error-key-invalid")],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 6);
    assert_eq!(error["code"], "source_auth");
    assert_eq!(error["details"]["source"], "open.assembly.go.kr");
    assert_eq!(error["details"]["source_result"], "ERROR-290");
}

#[test]
fn daily_limit_is_source_error_with_the_source_code_and_a_next_day_hint() {
    let run = run_bill(
        &search_args(&[]),
        vec![result_code(
            "ERROR-337",
            "일별 트래픽 제한을 넘은 호출입니다.",
        )],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 7);
    assert_eq!(error["code"], "source_error");
    assert_eq!(
        error["details"],
        json!({"source": "open.assembly.go.kr", "source_result": "ERROR-337",
            "source_message": "일별 트래픽 제한을 넘은 호출입니다."})
    );
    assert!(error["hint"].as_str().unwrap().contains("다음 날"));
}

#[test]
fn a_response_that_echoes_the_key_is_source_format_and_never_printed() {
    let body = json!({"RESULT": {"CODE": "ERROR-290",
        "MESSAGE": format!("bad key {SENTINEL_ASSEMBLY_KEY}")}})
    .to_string();
    let run = run_bill(&search_args(&[]), vec![html(&body)]);
    let error = failure(&run);
    assert_eq!(error["code"], "source_format");
    assert_eq!(error["details"]["source"], "open.assembly.go.kr");
    assert_eq!(error["details"]["reason"], "unexpected_structure");
}

#[test]
fn a_row_from_another_assembly_is_source_format() {
    let run = run_bill(
        &["bill", "search", SANGSOK, "--assembly", "22"],
        vec![assembly_sample("allbill-result-passed")],
    );
    let error = failure(&run);
    assert_eq!(error["code"], "source_format");
    assert_eq!(error["details"]["reason"], "unexpected_structure");
}

// ---------- text ----------

#[test]
fn text_bill_search_prints_one_line_per_bill_page_info_and_attribution() {
    let run = text_bill_run(
        &search_args(&["--result", "passed"]),
        vec![assembly_sample("allbill-result-passed")],
    );
    assert_eq!(run.outcome.exit_code, 0, "{}", run.outcome.stderr);
    let out = run.outcome.stdout;
    assert_eq!(out.lines().count(), 6, "{out}");
    let first = out.lines().next().unwrap();
    assert!(first.contains("2125697"), "{out}");
    assert!(
        first.contains("상속세 및 증여세법 일부개정법률안(대안)"),
        "{out}"
    );
    assert!(first.contains("원안가결"), "{out}");
    assert!(
        first.contains("PRC_K2K3Q1M1B3H0H1A0J0P7R0D8V6C8Z2"),
        "{out}"
    );
    assert!(
        out.contains("페이지 1 (이번 4건, 전체 4건, 다음 페이지 없음)"),
        "{out}"
    );
    assert!(out.ends_with("출처: 열린국회정보\n"), "{out}");
}

#[test]
fn text_bill_get_prints_the_bill_process_and_requested_parts() {
    let run = text_bill_run(
        &[
            "bill",
            "get",
            "--id",
            JONGBU,
            "--include",
            "proposal-reason",
            "--include",
            "meetings",
            "--include",
            "merged-bills",
        ],
        jongbu_with_every_part(),
    );
    assert_eq!(run.outcome.exit_code, 0, "{}", run.outcome.stderr);
    let out = run.outcome.stdout;
    for expected in [
        "의안명: 종합부동산세법 일부개정법률안",
        "의안번호: 2116313 (제21대)",
        &format!("의안ID: {JONGBU}"),
        "제안자: 류성걸의원 등 14인",
        "공포: 종합부동산세법",
        "[제안이유]",
        "[심사 회의] 7건",
        "제399회 국회(임시회) 제1차 전체회의",
        "[반영된 의안] 0건",
    ] {
        assert!(out.contains(expected), "{expected}\n{out}");
    }
    assert!(out.ends_with("출처: 열린국회정보\n"), "{out}");
}

#[test]
fn text_bill_get_without_include_has_no_part_sections() {
    let run = text_bill_run(
        &["bill", "get", "--id", JONGBU],
        vec![
            assembly_sample("receipt-jongbu"),
            assembly_sample("allbill-jongbu"),
        ],
    );
    let out = run.outcome.stdout;
    assert!(out.contains("의안명: "), "{out}");
    for section in ["[제안이유]", "[심사 회의]", "[반영된 의안]"] {
        assert!(!out.contains(section), "{section}\n{out}");
    }
}

#[test]
fn text_bill_errors_go_to_stderr_as_text() {
    let run = text_bill_run(
        &["bill", "get", "--id", JONGBU],
        vec![info_200(), info_200()],
    );
    assert_eq!(run.outcome.exit_code, 4);
    assert_eq!(run.outcome.stdout, "");
    assert!(
        !run.outcome.stderr.starts_with('{'),
        "{}",
        run.outcome.stderr
    );
}

#[test]
fn text_bill_output_escapes_bidirectional_controls_from_the_source() {
    // 보안 리뷰: U+202E 같은 양방향 표시 제어 문자는 터미널에서 글자 순서를 뒤집어 주소나 이름을
    // 다르게 보이게 한다. 제어 문자(Cc)가 아니라 서식 문자(Cf)라서 따로 글자로 바꾼다.
    let mut body: Value =
        serde_json::from_str(&sample("assembly-samples/allbill-jongbu.response.json")).unwrap();
    let row = &mut body["ALLBILLV2"][1]["row"][0];
    row["BILL_NM"] = json!("종합부동산세법\u{202E}fdp.exe");
    row["HWP_URL2"] = json!("https://likms.assembly.go.kr/a\u{2066}b\u{2069}c\u{200F}");
    let run = text_bill_run(
        &["bill", "get", "--id", JONGBU],
        vec![assembly_sample("receipt-jongbu"), html(&body.to_string())],
    );
    assert_eq!(run.outcome.exit_code, 0, "{}", run.outcome.stderr);
    let out = run.outcome.stdout;
    for c in ['\u{202E}', '\u{2066}', '\u{2069}', '\u{200F}'] {
        assert!(!out.contains(c), "{c:?}가 남았다: {out:?}");
    }
    assert!(out.contains("종합부동산세법\\u{202e}fdp.exe"), "{out}");
    assert!(out.contains("a\\u{2066}b\\u{2069}c\\u{200f}"), "{out}");
}

// ---------- capabilities ----------

#[test]
fn capabilities_lists_the_bill_commands_and_the_assembly_key_config() {
    let caps = success(&run_offline(&["capabilities"]));
    let commands = caps["commands"].as_array().unwrap();
    let command = |name: &str| {
        commands
            .iter()
            .find(|c| c["name"] == name)
            .unwrap_or_else(|| panic!("{name}이 없다"))
            .clone()
    };
    let argument = |command: &Value, name: &str| {
        command["arguments"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["name"] == name)
            .unwrap_or_else(|| panic!("{name}이 없다"))
            .clone()
    };
    for name in ["bill search", "bill get"] {
        let command = command(name);
        assert_eq!(command["status"], "supported");
        assert_eq!(command["source"], "open.assembly.go.kr");
        let constraints = command["constraints"].to_string();
        assert!(
            constraints.contains("TAXSIFT_INGEST_ASSEMBLY_KEY"),
            "{name}"
        );
        assert!(
            constraints.contains("not cached; --no-cache is not accepted"),
            "{name}"
        );
    }
    let search = command("bill search");
    let assembly = argument(&search, "--assembly");
    assert_eq!(assembly["required"], true);
    assert_eq!(assembly["value_type"], "integer");
    assert_eq!(
        (assembly["min"].clone(), assembly["max"].clone()),
        (json!(17), json!(22))
    );
    let limit = argument(&search, "--limit");
    assert_eq!(
        (limit["min"].clone(), limit["max"].clone()),
        (json!(1), json!(100))
    );
    assert_eq!(
        argument(&search, "--proposer-kind")["values"],
        json!(["member", "government", "committee-chair"])
    );
    assert_eq!(
        argument(&search, "--result")["values"],
        json!(["passed", "passed-original", "passed-amended"])
    );
    let get = command("bill get");
    assert_eq!(argument(&get, "--id")["required"], true);
    assert_eq!(
        argument(&get, "--include")["values"],
        json!(["proposal-reason", "meetings", "merged-bills"])
    );
    assert_eq!(
        caps["config"]["assembly_key"],
        json!({"env": ["TAXSIFT_INGEST_ASSEMBLY_KEY"],
            "file": "~/.config/taxsift-ingest/config.json", "file_key": "assembly.key"})
    );
}

//! `admrule search`·`admrule get`: 국세청 고시·훈령(#106). 표본은 2026-12-06 실측 응답이다(source-interface.md 12절).

mod support;

use serde_json::{Value, json};
use support::*;
use taxsift_ingest_core::http::Request;

const HUNRYUNG_ID: &str = "100000000000037184";
const GANPYEON_ID: &str = "100000000000035013";

fn source(name: &str) -> String {
    sample(&format!("source-samples/{name}.response.json"))
}

fn param_data(request: &Request) -> Value {
    let raw = &request
        .form
        .iter()
        .find(|(k, _)| k == "paramData")
        .unwrap()
        .1;
    serde_json::from_str(raw).unwrap()
}

fn action_id(request: &Request) -> String {
    request
        .form
        .iter()
        .find(|(k, _)| k == "actionId")
        .unwrap()
        .1
        .clone()
}

const SEARCH: [&str; 5] = ["admrule", "search", "간편장부 고시", "--type", "notice"];
const GET_HUNRYUNG: [&str; 7] = [
    "admrule",
    "get",
    "--type",
    "directive",
    "--id",
    HUNRYUNG_ID,
    "--max-chars=300",
];

fn search_responses()
-> Vec<Result<taxsift_ingest_core::http::Response, taxsift_ingest_core::http::TransportError>> {
    vec![json_response(&source("admrule-search-gosi-ganpyeon2"))]
}

fn hunryung_responses()
-> Vec<Result<taxsift_ingest_core::http::Response, taxsift_ingest_core::http::TransportError>> {
    vec![
        json_response(&source("admrule-history-pr03-hunryung")),
        json_response(&source("admrule-detail-pr02-hunryung")),
    ]
}

fn text_run(
    args: &[&str],
    responses: Vec<
        Result<taxsift_ingest_core::http::Response, taxsift_ingest_core::http::TransportError>,
    >,
) -> Run {
    let mut full = args.to_vec();
    full.extend(["--format", "text"]);
    run_with(&full, responses)
}

#[test]
fn search_matches_the_contract_example() {
    let run = run_with(&SEARCH, search_responses());
    let value = success(&run);
    let mut expected = example("admrule-search.json");
    expected["retrieved_at"] = json!("2026-11-18T05:21:00Z");
    assert_eq!(value, expected);
    assert_eq!(value["kind"], "admin_rule_search_result");
    assert_eq!(value["source"], "taxlaw.nts.go.kr");
    assert_eq!(value["attribution"], "국세청 국세법령정보시스템");
    assert_eq!(
        value["request"],
        json!({"type": "notice", "query": "간편장부 고시", "page": 1, "limit": 10})
    );
}

#[test]
fn search_sends_one_request_with_the_documented_param_data() {
    let run = run_with(
        &[
            "admrule",
            "search",
            "  기준시가 ",
            "--type",
            "directive",
            "--page",
            "2",
            "--limit",
            "5",
        ],
        vec![json_response(&source("admrule-search-gosi-all"))],
    );
    success(&run);
    let sent = run.requests.borrow();
    assert_eq!(sent.len(), 1);
    assert_eq!(action_id(&sent[0]), "ASISTF001MR01");
    assert_eq!(
        param_data(&sent[0]),
        json!({
            "ntarClCd": "03",
            "searchKeyword": "기준시가",
            "pageIndex": 2,
            "recordCountPerPage": 5,
            "ntstSjtClCd": "All"
        })
    );
}

#[test]
fn get_matches_the_contract_example() {
    let run = run_with(&GET_HUNRYUNG, hunryung_responses());
    let value = success(&run);
    let mut expected = example("admrule-document.json");
    expected["retrieved_at"] = json!("2026-11-18T05:21:00Z");
    assert_eq!(value, expected);
    assert_eq!(value["kind"], "admin_rule_document");
    assert_eq!(
        value["request"],
        json!({"type": "directive", "id": HUNRYUNG_ID, "version": null, "max_chars": 300, "offset": 0})
    );
    assert_eq!(value["version"]["id"], "100000000000000535");
    assert_eq!(value["full_text"]["returned_chars"], 300);
}

#[test]
fn get_sends_the_history_then_the_detail_request() {
    let run = run_with(&GET_HUNRYUNG, hunryung_responses());
    success(&run);
    let sent = run.requests.borrow();
    assert_eq!(sent.len(), 2);
    assert_eq!(action_id(&sent[0]), "ASISTA011PR03");
    assert_eq!(
        param_data(&sent[0]),
        json!({"ntarBscId": HUNRYUNG_ID, "ntarClCd": "03"})
    );
    assert_eq!(action_id(&sent[1]), "ASISTA011PR02");
    assert_eq!(
        param_data(&sent[1]),
        json!({"ntarBscId": HUNRYUNG_ID, "ntarBrkdId": "100000000000000535"})
    );
}

#[test]
fn get_echoes_an_explicit_version_in_the_request() {
    let mut detail: Value = serde_json::from_str(&source("admrule-detail-pr02-hunryung")).unwrap();
    for row in detail["data"]["ASISTA011PR02"]["mndtAmstRuleDetailDVOList"]
        .as_array_mut()
        .unwrap()
    {
        row["ntarBrkdId"] = json!("100000000000000302");
    }
    let run = run_with(
        &[
            "admrule",
            "get",
            "--type",
            "directive",
            "--id",
            HUNRYUNG_ID,
            "--version",
            "100000000000000302",
            "--offset",
            "10",
        ],
        vec![
            json_response(&source("admrule-history-pr03-hunryung")),
            json_response(&detail.to_string()),
        ],
    );
    let value = success(&run);
    assert_eq!(value["request"]["version"], "100000000000000302");
    assert_eq!(value["request"]["offset"], 10);
    assert_eq!(value["version"]["id"], "100000000000000302");
    assert_eq!(value["full_text"]["offset"], 10);
}

#[test]
fn attachment_only_notice_has_no_text_and_a_file_id() {
    let run = run_with(
        &["admrule", "get", "--type", "notice", "--id", GANPYEON_ID],
        vec![
            json_response(&source("admrule-history-pr03")),
            json_response(&source("admrule-detail-pr02")),
        ],
    );
    let value = success(&run);
    assert_eq!(value["full_text"]["status"], "not_provided");
    assert_eq!(value["full_text"]["text"], Value::Null);
    assert_eq!(value["file_id"], "300000000000978992");
    assert_eq!(value["url"], "https://taxlaw.nts.go.kr/st/USESTF001M.do");
}

#[test]
fn missing_type_is_invalid_argument_listing_the_allowed_values_without_a_request() {
    let run = run_offline(&["admrule", "search", "기준시가"]);
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--type");
    assert_eq!(
        error["details"]["allowed_values"],
        json!(["notice", "directive"])
    );
    let run = run_offline(&["admrule", "get", "--id", HUNRYUNG_ID]);
    let error = failure(&run);
    assert_eq!(error["details"]["argument"], "--type");
}

#[test]
fn unknown_type_is_invalid_argument_listing_the_allowed_values() {
    let run = run_offline(&["admrule", "search", "기준시가", "--type", "guideline"]);
    let error = failure(&run);
    assert_eq!(error["details"]["argument"], "--type");
    assert_eq!(error["details"]["value"], "guideline");
    assert_eq!(
        error["details"]["allowed_values"],
        json!(["notice", "directive"])
    );
}

#[test]
fn argument_errors_are_reported_before_any_request() {
    let cases: [(&[&str], &str); 6] = [
        (&["admrule", "search", "  ", "--type", "notice"], "<QUERY>"),
        (
            &["admrule", "search", "a", "--type", "notice", "--page", "0"],
            "--page",
        ),
        (
            &[
                "admrule", "search", "a", "--type", "notice", "--limit", "101",
            ],
            "--limit",
        ),
        (
            &["admrule", "get", "--type", "notice", "--id", "10x"],
            "--id",
        ),
        (
            &[
                "admrule",
                "get",
                "--type",
                "notice",
                "--id",
                "1",
                "--version",
                "v1",
            ],
            "--version",
        ),
        (
            &[
                "admrule",
                "get",
                "--type",
                "notice",
                "--id",
                "1",
                "--max-chars",
                "0",
            ],
            "--max-chars",
        ),
    ];
    for (args, argument) in cases {
        let run = run_offline(args);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2, "{args:?}");
        assert_eq!(error["details"]["argument"], argument, "{args:?}");
    }
}

#[test]
fn offset_beyond_the_text_is_invalid_argument_after_the_responses() {
    let run = run_with(
        &[
            "admrule",
            "get",
            "--type",
            "directive",
            "--id",
            HUNRYUNG_ID,
            "--offset",
            "9999999",
        ],
        hunryung_responses(),
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(error["details"]["argument"], "--offset");
}

#[test]
fn history_of_the_other_type_is_not_found_suggesting_the_other_type() {
    let run = run_with(
        &["admrule", "get", "--type", "directive", "--id", GANPYEON_ID],
        vec![json_response(&source("admrule-history-wrongtype"))],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 4);
    assert_eq!(error["code"], "not_found");
    assert_eq!(
        error["details"],
        json!({"target": "admin_rule", "id": GANPYEON_ID})
    );
    assert!(error["hint"].as_str().unwrap().contains("--type"));
    assert_eq!(
        error["suggested_commands"],
        json!([format!(
            "taxsift-ingest admrule get --type notice --id {GANPYEON_ID}"
        )])
    );
    assert_eq!(run.requests.borrow().len(), 1);
}

#[test]
fn notice_history_missing_suggests_the_directive_type() {
    let run = run_with(
        &["admrule", "get", "--type", "notice", "--id", "1234"],
        vec![json_response(&source("admrule-history-missing"))],
    );
    let error = failure(&run);
    assert_eq!(
        error["suggested_commands"],
        json!(["taxsift-ingest admrule get --type directive --id 1234"])
    );
}

#[test]
fn unknown_version_is_not_found_version_without_a_detail_request() {
    let run = run_with(
        &[
            "admrule",
            "get",
            "--type",
            "directive",
            "--id",
            HUNRYUNG_ID,
            "--version",
            "100000000000999999",
        ],
        vec![json_response(&source("admrule-history-pr03-hunryung"))],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 4);
    assert_eq!(
        error["details"],
        json!({"target": "version", "id": HUNRYUNG_ID, "version_id": "100000000000999999"})
    );
    assert_eq!(
        error["suggested_commands"],
        json!([format!(
            "taxsift-ingest admrule get --type directive --id {HUNRYUNG_ID}"
        )])
    );
    assert_eq!(run.requests.borrow().len(), 1);
}

#[test]
fn malformed_search_row_is_source_format_exit_seven() {
    let mut body: Value = serde_json::from_str(&source("admrule-search-gosi-ganpyeon2")).unwrap();
    body["data"]["ASISTF001MR01"]["notcFeldDVOList"][0]["ntarPmgDt"] = json!("soon");
    let run = run_with(&SEARCH, vec![json_response(&body.to_string())]);
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 7);
    assert_eq!(error["code"], "source_format");
    assert_eq!(error["details"]["reason"], "unexpected_structure");
}

#[test]
fn second_get_is_served_from_the_cache_and_no_cache_bypasses_it() {
    let dir = tempfile::tempdir().unwrap();
    let setup = Setup::new(Some(dir.path().to_path_buf()), NOW);
    let nts = |args: &[&str], responses| run_setup(args, responses, vec![], sentinel_oc, &setup);

    let first = nts(&GET_HUNRYUNG, hunryung_responses());
    success(&first);
    assert_eq!(first.requests.borrow().len(), 2);

    // 같은 판을 이어 읽는다: 원천 요청이 없다.
    setup.set_unix(NOW + 60);
    let mut next = GET_HUNRYUNG.to_vec();
    next.extend(["--offset", "300"]);
    let second = nts(&next, vec![]);
    let value = success(&second);
    assert_eq!(value["full_text"]["offset"], 300);
    assert!(second.requests.borrow().is_empty());
    assert_eq!(value["diagnostics"]["cache"], "hit");

    let mut bypass = vec!["--no-cache"];
    bypass.extend(GET_HUNRYUNG);
    let third = nts(&bypass, hunryung_responses());
    success(&third);
    assert_eq!(third.requests.borrow().len(), 2);
}

#[test]
fn text_search_prints_one_line_per_rule_page_info_and_attribution() {
    let run = text_run(&SEARCH, search_responses());
    assert_eq!(run.outcome.exit_code, 0, "{}", run.outcome.stderr);
    assert_eq!(run.outcome.stderr, "");
    assert_eq!(
        run.outcome.stdout,
        "100000000000035013 2024-07-19 간편장부 고시 (국세청(소득세과))\n\
         페이지 1 (이번 1건, 전체 1건, 다음 페이지 없음)\n\
         출처: 국세청 국세법령정보시스템\n"
    );
}

#[test]
fn text_get_prints_rule_type_version_body_continuation_and_attribution() {
    let json_run = run_with(&GET_HUNRYUNG, hunryung_responses());
    let body = success(&json_run)["full_text"]["text"]
        .as_str()
        .unwrap()
        .to_string();
    let run = text_run(&GET_HUNRYUNG, hunryung_responses());
    assert_eq!(run.outcome.exit_code, 0, "{}", run.outcome.stderr);
    assert_eq!(run.outcome.stderr, "");
    let expected_head = "규칙: 원천징수사무처리규정\n\
        유형: 훈령\n\
        ID: 100000000000037184\n\
        판: 100000000000000535 (발령 2026-09-21, 발령번호 2764)\n\
        첨부 파일ID: 300000000001230701\n\n";
    assert_eq!(
        run.outcome.stdout,
        format!(
            "{expected_head}{body}\n(본문이 잘렸다. 이어 읽기: --offset 300)\n출처: 국세청 국세법령정보시스템\n"
        )
    );
}

#[test]
fn text_get_without_a_body_says_so_and_keeps_the_file_id() {
    let run = text_run(
        &["admrule", "get", "--type", "notice", "--id", GANPYEON_ID],
        vec![
            json_response(&source("admrule-history-pr03")),
            json_response(&source("admrule-detail-pr02")),
        ],
    );
    assert_eq!(run.outcome.exit_code, 0, "{}", run.outcome.stderr);
    let out = run.outcome.stdout;
    assert!(out.contains("규칙: 간편장부 고시\n"), "{out}");
    assert!(out.contains("유형: 고시\n"), "{out}");
    assert!(out.contains("첨부 파일ID: 300000000000978992"), "{out}");
    assert!(out.contains("(원천이 본문을 제공하지 않았다)"), "{out}");
    assert!(out.ends_with("출처: 국세청 국세법령정보시스템\n"), "{out}");
}

#[test]
fn capabilities_lists_both_admrule_commands_with_their_arguments() {
    let caps = success(&run_offline(&["capabilities"]));
    let commands = caps["commands"].as_array().unwrap();
    let find = |name: &str| {
        commands
            .iter()
            .find(|c| c["name"] == name)
            .unwrap_or_else(|| panic!("{name}이 없다"))
    };
    for name in ["admrule search", "admrule get"] {
        let command = find(name);
        assert_eq!(command["status"], "supported");
        assert_eq!(command["source"], "taxlaw.nts.go.kr");
        let ty = command["arguments"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["name"] == "--type")
            .unwrap();
        assert_eq!(ty["required"], true);
        assert_eq!(ty["values"], json!(["notice", "directive"]));
    }
    let args = |name: &str| -> Vec<String> {
        find(name)["arguments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["name"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(
        args("admrule search"),
        ["QUERY", "--type", "--page", "--limit"]
    );
    assert_eq!(
        args("admrule get"),
        ["--type", "--id", "--version", "--max-chars", "--offset"]
    );
}

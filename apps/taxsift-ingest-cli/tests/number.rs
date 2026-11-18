//! `ruling get --number`: 문서번호로 찾은 뒤 상세를 출력하거나, 하나로 정할 수 없으면 계약된 오류를 낸다.

mod support;

use serde_json::{Value, json};
use support::*;

const NUMBER: &str = "사전-2026-법규재산-1381";

/// 문서번호의 각 마디에 강조 표시를 끼운다(원천 검색 응답과 같은 꼴).
fn highlighted(number: &str) -> String {
    number
        .split('-')
        .map(|part| format!("<!HS>{part}<!HE>"))
        .collect::<Vec<_>>()
        .join("-")
}

fn row(id: &str, number: &str, code: &str) -> Value {
    json!({"dcm": {
        "DOC_ID": id,
        "NTST_DCM_CL_CD": code,
        "NTST_DCM_DSCM_CNTN": highlighted(number),
        "TTL": format!("제목 {id}"),
        "LBL1_TTL": "x",
    }})
}

fn search_body(rows: Vec<Value>) -> String {
    json!({"status": "SUCCESS", "message": null, "data": {"ASIPDI002PR01": {
        "top": [], "body": rows
    }}})
    .to_string()
}

#[test]
fn number_with_one_match_prints_the_document_with_number_request() {
    let run = run_with(
        &["ruling", "get", "--number", NUMBER, "--max-chars", "300"],
        vec![
            json_response(&search_body(vec![row(DETAIL_ID, NUMBER, "02")])),
            json_response(&detail_body("02")),
        ],
    );
    let value = success(&run);
    assert_eq!(value["kind"], "document");
    assert_eq!(
        value["request"],
        json!({
            "group": "ruling", "by": "number", "id": null, "number": NUMBER,
            "max_chars": 300, "offset": 0
        })
    );
    assert_eq!(value["document"]["id"], DETAIL_ID);
    assert_eq!(run.requests.borrow().len(), 2);
}

#[test]
fn number_with_two_matches_is_ambiguous_with_both_get_by_id_commands() {
    let run = run_with(
        &["ruling", "get", "--number", NUMBER],
        vec![json_response(&search_body(vec![
            row("200000000000000001", NUMBER, "02"),
            row("200000000000000002", NUMBER, "02"),
        ]))],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 5);
    assert_eq!(error["code"], "ambiguous");
    assert_eq!(
        error["suggested_commands"],
        json!([
            "taxsift-ingest ruling get --id 200000000000000001",
            "taxsift-ingest ruling get --id 200000000000000002"
        ])
    );
}

#[test]
fn number_found_only_in_precedent_collection_is_type_mismatch() {
    let run = run_with(
        &["ruling", "get", "--number", NUMBER],
        vec![
            json_response(&search_body(vec![])),
            json_response(&search_body(vec![row("200000000000023931", NUMBER, "08")])),
        ],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 5);
    assert_eq!(error["code"], "type_mismatch");
    assert_eq!(
        error["suggested_commands"],
        json!(["taxsift-ingest precedent get --id 200000000000023931"])
    );
}

#[test]
fn number_missing_in_both_collections_is_not_found_with_the_number() {
    let run = run_with(
        &["ruling", "get", "--number", NUMBER],
        vec![
            json_response(&search_body(vec![])),
            json_response(&search_body(vec![])),
        ],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 4);
    assert_eq!(
        error["details"],
        json!({"target": "document", "number": NUMBER})
    );
}

#[test]
fn number_resolving_to_a_planned_ruling_type_is_unsupported_after_the_detail() {
    // 사전답변(03)은 ruling 그룹이지만 예정(#11)이다. --id와 같은 규칙을 적용한다.
    let run = run_with(
        &["ruling", "get", "--number", NUMBER],
        vec![
            json_response(&search_body(vec![row(DETAIL_ID, NUMBER, "03")])),
            json_response(&detail_body("03")),
        ],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(error["code"], "unsupported");
    assert_eq!(error["details"]["issue"], 11);
}

#[test]
fn text_error_keeps_a_newline_in_the_number_on_one_line() {
    // 번호에 든 줄바꿈으로 가짜 오류 줄을 끼워 넣지 못한다. 오류 문장은 오류·힌트 두 줄이다.
    let forged = "x\n오류(fake): 위조";
    let run = run_with(
        &["--format", "text", "ruling", "get", "--number", forged],
        vec![
            json_response(&search_body(vec![])),
            json_response(&search_body(vec![])),
        ],
    );
    assert_eq!(run.outcome.exit_code, 4);
    let lines: Vec<&str> = run.outcome.stderr.lines().collect();
    assert_eq!(lines.len(), 2, "{:?}", run.outcome.stderr);
    assert!(lines[0].contains("x\\n오류(fake)"), "{:?}", lines[0]);
}

#[test]
fn text_search_keeps_a_newline_in_a_source_title_on_one_line() {
    let mut body: Value =
        serde_json::from_str(&sample("source-samples/search-inquiry-page1.response.json")).unwrap();
    let rows = body["data"]["ASIPDI002PR01"]["body"]
        .as_array()
        .unwrap()
        .len();
    body["data"]["ASIPDI002PR01"]["body"][0]["dcm"]["TTL"] = json!("제목\n가짜 줄\t탭");
    let run = run_with(
        &[
            "--format", "text", "ruling", "search", "상속", "--type", "inquiry",
        ],
        vec![json_response(&body.to_string())],
    );
    assert_eq!(run.outcome.exit_code, 0, "{}", run.outcome.stderr);
    let lines: Vec<&str> = run.outcome.stdout.lines().collect();
    // 결과마다 1줄과 페이지 정보 1줄.
    assert_eq!(lines.len(), rows + 1, "{:?}", run.outcome.stdout);
    assert!(lines[0].contains("제목\\n가짜 줄\\t탭"), "{:?}", lines[0]);
}

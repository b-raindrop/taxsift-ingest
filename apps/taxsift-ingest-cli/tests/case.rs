//! `case search`, `case get`(#60): 가짜 전송과 고정 시계로 출력 계약과 오류를 확인한다.

mod support;

use serde_json::{Value, json};
use support::*;
use taxsift_ingest_core::http::{Request, Response, TransportError};

type Responses = Vec<Result<Response, TransportError>>;

const T0: &str = "2026-11-18T05:21:00Z";

fn param(request: &Request, key: &str) -> Option<String> {
    request
        .query
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.clone())
}

fn law_sample(name: &str) -> String {
    sample(&format!("law-samples/{name}.response.json"))
}

fn diagnostics(requests: u64) -> Value {
    json!({"requests": requests, "retries": 0, "cache": "none", "elapsed_ms": 0})
}

/// 예시와 비교할 때 시각과 진단만 이 실행의 값으로 바꾼다. 예시는 진단을 줄여 둔다.
fn with_run_fields(mut expected: Value, requests: u64) -> Value {
    expected["retrieved_at"] = json!(T0);
    expected["diagnostics"] = diagnostics(requests);
    expected
}

/// 목록 응답. `rows`는 `prec` 행, `total`은 `totalCnt`.
fn prec_list(rows: Vec<Value>, total: u64) -> String {
    json!({"PrecSearch": {"키워드": "*", "page": "1", "target": "prec",
        "prec": rows, "totalCnt": total.to_string(), "section": "evtNm"}})
    .to_string()
}

fn prec_row(id: &str, number: &str) -> Value {
    json!({
        "id": "1", "사건번호": number, "데이터출처명": "대법원", "사건종류명": "일반행정",
        "선고": "선고", "선고일자": "2025.12.04", "판례일련번호": id, "판결유형": "판결",
        "법원명": "대법원",
        "판례상세링크": format!("/DRF/lawService.do?OC={SENTINEL_OC}&target=prec&ID={id}"),
        "사건명": "취득세등부과처분취소"
    })
}

fn detail(name: &str) -> Responses {
    vec![json_response(&law_sample(name))]
}

fn text_law_run(args: &[&str], responses: Responses) -> Run {
    let mut full = args.to_vec();
    full.extend(["--format", "text"]);
    run_law(&full, responses)
}

// ---------- case search ----------

#[test]
fn case_search_success_matches_the_contract_example() {
    let run = run_law(
        &[
            "case",
            "search",
            "상속세",
            "--type",
            "constitutional",
            "--scope",
            "body",
            "--limit",
            "3",
        ],
        detail("detc-search-body-text"),
    );
    let value = success(&run);
    assert_eq!(
        value,
        with_run_fields(example("case-search.json"), 1),
        "{value}"
    );
    assert_eq!(run.oc_calls.get(), 1);
}

#[test]
fn court_name_search_requests_prec_from_daebeobwon_without_the_search_param() {
    let run = run_law(
        &["case", "search", " 2022두53921 ", "--type", "court"],
        detail("prec-search-single"),
    );
    let value = success(&run);
    assert_eq!(
        value["request"],
        json!({"type": "court", "query": "2022두53921", "scope": "name", "page": 1, "limit": 10})
    );
    assert_eq!(value["kind"], "case_search_result");
    assert_eq!(value["source"], "law.go.kr");
    assert_eq!(value["attribution"], "법제처 국가법령정보센터");
    assert_eq!(value["items"][0]["id"], "618289");
    assert_eq!(value["pagination"]["total"], 1);
    let requests = run.law_requests.borrow();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url, "https://www.law.go.kr/DRF/lawSearch.do");
    assert_eq!(param(&requests[0], "target").as_deref(), Some("prec"));
    assert_eq!(param(&requests[0], "datSrcNm").as_deref(), Some("대법원"));
    assert_eq!(param(&requests[0], "query").as_deref(), Some("2022두53921"));
    assert_eq!(param(&requests[0], "search"), None);
    assert_eq!(param(&requests[0], "OC").as_deref(), Some(SENTINEL_OC));
    assert!(!requests[0].url.contains(SENTINEL_OC));
    assert!(run.requests.borrow().is_empty(), "국세 전송을 쓰면 안 된다");
}

#[test]
fn body_scope_sends_search_2_and_constitutional_has_no_source_filter() {
    let run = run_law(
        &[
            "case",
            "search",
            "상속세",
            "--type",
            "court",
            "--scope",
            "body",
            "--page",
            "2",
            "--limit",
            "30",
        ],
        detail("prec-search-empty"),
    );
    success(&run);
    let requests = run.law_requests.borrow();
    assert_eq!(param(&requests[0], "search").as_deref(), Some("2"));
    assert_eq!(param(&requests[0], "page").as_deref(), Some("2"));
    assert_eq!(param(&requests[0], "display").as_deref(), Some("30"));

    let run = run_law(
        &["case", "search", "상속세", "--type", "constitutional"],
        detail("detc-search-empty"),
    );
    success(&run);
    let requests = run.law_requests.borrow();
    assert_eq!(param(&requests[0], "target").as_deref(), Some("detc"));
    assert_eq!(param(&requests[0], "datSrcNm"), None);
    assert_eq!(param(&requests[0], "search"), None);
}

#[test]
fn search_without_results_prints_empty_items() {
    let run = run_law(
        &["case", "search", "없는판례", "--type", "court"],
        detail("prec-search-empty"),
    );
    let value = success(&run);
    assert_eq!(value["items"], json!([]));
    assert_eq!(value["pagination"]["total"], 0);
    assert_eq!(value["pagination"]["has_more"], false);
}

#[test]
fn search_output_has_no_detail_links() {
    let run = run_law(
        &["case", "search", "2021두55364", "--type", "court"],
        detail("prec-search-nb"),
    );
    let text = run.outcome.stdout.clone();
    success(&run);
    assert!(!text.contains("lawService.do"), "{text}");
    assert!(!text.contains("상세링크"), "{text}");
}

#[test]
fn search_argument_errors_come_before_the_key_lookup_and_any_request() {
    let long = "가".repeat(201);
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (vec!["case", "search", "   ", "--type", "court"], "<QUERY>"),
        (vec!["case", "search", &long, "--type", "court"], "<QUERY>"),
        (
            vec!["case", "search", "a", "--type", "court", "--limit", "101"],
            "--limit",
        ),
        (
            vec!["case", "search", "a", "--type", "court", "--limit", "0"],
            "--limit",
        ),
        (
            vec!["case", "search", "a", "--type", "court", "--page", "1001"],
            "--page",
        ),
        (
            vec!["case", "search", "a", "--type", "court", "--page", "0"],
            "--page",
        ),
    ];
    for (args, argument) in cases {
        let run = run_law_without_oc(&args, vec![]);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2, "{args:?}");
        assert_eq!(error["code"], "invalid_argument", "{args:?}");
        assert_eq!(error["details"]["argument"], argument, "{args:?}");
        assert_eq!(run.oc_calls.get(), 0, "{args:?}: 키를 읽으면 안 된다");
        assert!(run.law_requests.borrow().is_empty());
    }
}

#[test]
fn search_limit_range_is_one_to_one_hundred() {
    let run = run_law_without_oc(
        &["case", "search", "a", "--type", "court", "--limit", "101"],
        vec![],
    );
    let error = failure(&run);
    assert_eq!(error["details"]["min"], 1);
    assert_eq!(error["details"]["max"], 100);
}

#[test]
fn missing_or_unknown_type_and_scope_are_invalid_argument() {
    let run = run_offline(&["case", "search", "상속세"]);
    let error = failure(&run);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--type");
    assert!(error["details"]["value"].is_null());

    let run = run_offline(&["case", "search", "상속세", "--type", "tax"]);
    let error = failure(&run);
    assert_eq!(error["details"]["argument"], "--type");
    assert_eq!(error["details"]["value"], "tax");
    assert_eq!(
        error["details"]["allowed_values"],
        json!(["court", "constitutional"])
    );

    let run = run_offline(&["case", "search", "a", "--type", "court", "--scope", "x"]);
    let error = failure(&run);
    assert_eq!(error["details"]["argument"], "--scope");
    assert_eq!(error["details"]["allowed_values"], json!(["name", "body"]));
}

// ---------- case get ----------

#[test]
fn court_get_by_id_matches_the_contract_example() {
    let run = run_law(
        &[
            "case",
            "get",
            "--type",
            "court",
            "--id",
            "618305",
            "--max-chars",
            "100",
        ],
        detail("prec-get-supreme"),
    );
    let value = success(&run);
    assert_eq!(
        value,
        with_run_fields(example("case-document.json"), 1),
        "{value}"
    );
}

#[test]
fn constitutional_get_by_id_matches_the_contract_example() {
    let run = run_law(
        &[
            "case",
            "get",
            "--type",
            "constitutional",
            "--id",
            "17614",
            "--max-chars",
            "120",
        ],
        detail("detc-get-tax"),
    );
    let value = success(&run);
    assert_eq!(
        value,
        with_run_fields(example("case-document-constitutional.json"), 1),
        "{value}"
    );
}

#[test]
fn get_by_id_requests_the_body_and_echoes_the_request() {
    let run = run_law(
        &["case", "get", "--type", "court", "--id", "618305"],
        detail("prec-get-supreme"),
    );
    let value = success(&run);
    assert_eq!(
        value["request"],
        json!({"type": "court", "by": "id", "id": "618305", "number": null,
            "max_chars": 20000, "offset": 0})
    );
    assert_eq!(value["case"]["id"], "618305");
    assert_eq!(value["target_provisions"], Value::Null);
    let requests = run.law_requests.borrow();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url, "https://www.law.go.kr/DRF/lawService.do");
    assert_eq!(param(&requests[0], "target").as_deref(), Some("prec"));
    assert_eq!(param(&requests[0], "ID").as_deref(), Some("618305"));
    assert_eq!(param(&requests[0], "OC").as_deref(), Some(SENTINEL_OC));
}

#[test]
fn get_by_number_uses_two_requests_and_echoes_the_compact_number() {
    let list = prec_list(vec![prec_row("618305", "2021두55364")], 1);
    let run = run_law(
        &[
            "case",
            "get",
            "--type",
            "court",
            "--number",
            " 2021 두55364 ",
        ],
        vec![
            json_response(&list),
            json_response(&law_sample("prec-get-supreme")),
        ],
    );
    let value = success(&run);
    assert_eq!(
        value["request"],
        json!({"type": "court", "by": "number", "id": null, "number": "2021두55364",
            "max_chars": 20000, "offset": 0})
    );
    assert_eq!(value["diagnostics"]["requests"], 2);
    let requests = run.law_requests.borrow();
    assert_eq!(requests.len(), 2);
    assert_eq!(param(&requests[0], "nb").as_deref(), Some("2021두55364"));
    assert_eq!(param(&requests[0], "display").as_deref(), Some("100"));
    assert_eq!(param(&requests[0], "datSrcNm").as_deref(), Some("대법원"));
    assert_eq!(param(&requests[1], "ID").as_deref(), Some("618305"));
}

#[test]
fn get_slices_the_full_text_with_max_chars_and_offset() {
    let run = run_law(
        &[
            "case",
            "get",
            "--type",
            "court",
            "--id",
            "618305",
            "--max-chars",
            "50",
            "--offset",
            "50",
        ],
        detail("prec-get-supreme"),
    );
    let value = success(&run);
    assert_eq!(value["full_text"]["offset"], 50);
    assert_eq!(value["full_text"]["returned_chars"], 50);
    assert_eq!(value["full_text"]["next_offset"], 100);
    assert_eq!(value["request"]["max_chars"], 50);
    assert_eq!(value["request"]["offset"], 50);
}

#[test]
fn get_offset_beyond_the_body_is_invalid_argument_after_the_response() {
    let run = run_law(
        &[
            "case", "get", "--type", "court", "--id", "618305", "--offset", "99999",
        ],
        detail("prec-get-supreme"),
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(error["details"]["argument"], "--offset");
}

#[test]
fn get_argument_errors_come_before_the_key_lookup() {
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (
            vec!["case", "get", "--type", "court", "--id", "abc"],
            "--id",
        ),
        (
            vec!["case", "get", "--type", "court", "--id", "12345678901"],
            "--id",
        ),
        (
            vec!["case", "get", "--type", "court", "--number", "  "],
            "--number",
        ),
        (
            vec![
                "case",
                "get",
                "--type",
                "court",
                "--id",
                "1",
                "--max-chars",
                "0",
            ],
            "--max-chars",
        ),
        (
            vec![
                "case",
                "get",
                "--type",
                "court",
                "--id",
                "1",
                "--max-chars",
                "200001",
            ],
            "--max-chars",
        ),
    ];
    for (args, argument) in cases {
        let run = run_law_without_oc(&args, vec![]);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2, "{args:?}");
        assert_eq!(error["details"]["argument"], argument, "{args:?}");
        assert_eq!(run.oc_calls.get(), 0, "{args:?}");
        assert!(run.law_requests.borrow().is_empty());
    }
}

#[test]
fn get_needs_exactly_one_of_id_or_number_and_a_type() {
    for args in [
        &["case", "get", "--type", "court"][..],
        &["case", "get", "--id", "1"][..],
        &[
            "case", "get", "--type", "court", "--id", "1", "--number", "2021두1",
        ][..],
    ] {
        let run = run_offline(args);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2, "{args:?}");
        assert_eq!(error["code"], "invalid_argument", "{args:?}");
    }
}

// ---------- 인증키, 캐시 ----------

#[test]
fn case_commands_without_key_are_config_missing_before_any_request() {
    let cases: [&[&str]; 3] = [
        &["case", "search", "상속세", "--type", "court"],
        &["case", "get", "--type", "court", "--id", "618305"],
        &[
            "case",
            "get",
            "--type",
            "constitutional",
            "--number",
            "2009헌바146",
        ],
    ];
    for args in cases {
        let run = run_law_without_oc(args, vec![]);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 3, "{args:?}");
        assert_eq!(error["code"], "config_missing", "{args:?}");
        assert_eq!(run.oc_calls.get(), 1, "{args:?}");
        assert!(run.law_requests.borrow().is_empty());
    }
}

#[test]
fn case_commands_reject_no_cache_naming_the_command() {
    let cases: [(&[&str], &str); 2] = [
        (
            &["case", "search", "a", "--type", "court", "--no-cache"],
            "case search",
        ),
        (
            &["case", "get", "--type", "court", "--id", "1", "--no-cache"],
            "case get",
        ),
    ];
    for (args, name) in cases {
        let run = run_offline(args);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2, "{args:?}");
        assert_eq!(error["code"], "invalid_argument");
        assert_eq!(error["details"]["argument"], "--no-cache");
        assert!(error["message"].as_str().unwrap().contains(name), "{error}");
        assert!(error["hint"].as_str().unwrap().contains("case"), "{error}");
    }
}

#[test]
fn case_commands_never_touch_the_cache_file() {
    let run = run_law(
        &["case", "get", "--type", "court", "--id", "618305"],
        detail("prec-get-supreme"),
    );
    let value = success(&run);
    assert_eq!(value["diagnostics"]["cache"], "none");
    assert!(!run.cache_dir.join("cache.sqlite3").exists());
}

// ---------- 오류 ----------

#[test]
fn missing_id_is_not_found_case_with_exit_four() {
    let run = run_law(
        &["case", "get", "--type", "court", "--id", "99999999"],
        detail("prec-get-missing"),
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 4);
    assert_eq!(error["code"], "not_found");
    assert_eq!(
        error["details"],
        json!({"target": "case", "id": "99999999"})
    );
}

#[test]
fn missing_number_is_not_found_case_with_the_number_format_hint() {
    let run = run_law(
        &[
            "case",
            "get",
            "--type",
            "court",
            "--number",
            "대법원 2022두53921",
        ],
        detail("prec-search-single"),
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 4);
    assert_eq!(
        error["details"],
        json!({"target": "case", "number": "대법원2022두53921"})
    );
    assert!(error["hint"].as_str().unwrap().contains("2021두55364"));
    assert_eq!(
        error["suggested_commands"],
        json!(["taxsift-ingest case search 대법원2022두53921 --type court"])
    );
}

#[test]
fn two_matching_rows_are_ambiguous_with_case_item_candidates() {
    let list = prec_list(
        vec![prec_row("1", "2021두55364"), prec_row("2", "2021두55364")],
        2,
    );
    let run = run_law(
        &["case", "get", "--type", "court", "--number", "2021두55364"],
        vec![json_response(&list)],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 5);
    assert_eq!(error["code"], "ambiguous");
    assert_eq!(error["details"]["complete"], true);
    assert_eq!(error["details"]["candidates"][0]["type"], "court");
    assert_eq!(error["details"]["candidates"][1]["id"], "2");
    assert_eq!(
        error["suggested_commands"],
        json!([
            "taxsift-ingest case get --type court --id 1",
            "taxsift-ingest case get --type court --id 2"
        ])
    );
}

#[test]
fn an_unfinished_list_without_a_match_is_lookup_incomplete() {
    let list = prec_list(vec![prec_row("1", "2021두553640")], 250);
    let run = run_law(
        &["case", "get", "--type", "court", "--number", "2021두55364"],
        vec![json_response(&list)],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 5);
    assert_eq!(error["code"], "lookup_incomplete");
    assert_eq!(
        error["details"]["checked"],
        json!([{"collection": "prec", "rows": 1, "complete": false}])
    );
    assert_eq!(error["details"]["candidates"], json!([]));
}

#[test]
fn auth_failure_is_source_auth_without_leaking_the_key() {
    let run = run_law(
        &["case", "search", "a", "--type", "court"],
        detail("error-auth-failed"),
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 6);
    assert_eq!(error["code"], "source_auth");
    assert_key_absent(&run);
}

#[test]
fn auth_failure_that_echoes_the_key_is_blanked_in_every_form() {
    let encoded: String = SENTINEL_OC.bytes().map(|b| format!("%{b:02X}")).collect();
    let body = json!({
        "result": format!("사용자 정보 검증에 실패하였습니다. OC={SENTINEL_OC}"),
        "msg": format!("등록해 주세요 {encoded}"),
    })
    .to_string();
    for args in [
        &["case", "search", "a", "--type", "court"][..],
        &["case", "get", "--type", "constitutional", "--id", "1"][..],
    ] {
        let run = run_law(args, vec![json_response(&body)]);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 6, "{args:?}");
        assert_eq!(error["code"], "source_auth", "{args:?}");
        assert_eq!(error["details"]["source_result"], "", "{args:?}");
        assert_eq!(error["details"]["source_message"], Value::Null, "{args:?}");
        assert_key_absent(&run);
    }
}

/// 인증키는 성공·실패 어느 출력에도 없어야 한다. 가짜 인증키를 넣고 stdout과 stderr 전체에서 찾는다.
fn assert_key_absent(run: &Run) {
    for (name, text) in [
        ("stdout", &run.outcome.stdout),
        ("stderr", &run.outcome.stderr),
    ] {
        assert!(
            !text.contains(SENTINEL_OC),
            "{name}에 인증키가 있다: {text}"
        );
    }
    assert!(run.oc_calls.get() <= 1, "인증키는 한 번만 읽는다");
}

#[test]
fn zero_byte_body_is_source_format_not_json() {
    let run = run_law(
        &["case", "get", "--type", "court", "--id", "1"],
        vec![json_response("")],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 7);
    assert_eq!(error["code"], "source_format");
    assert_eq!(error["details"]["reason"], "not_json");
}

#[test]
fn wrong_top_level_key_is_source_format_unexpected_structure() {
    let run = run_law(
        &["case", "get", "--type", "constitutional", "--id", "618305"],
        detail("prec-get-supreme"),
    );
    let error = failure(&run);
    assert_eq!(error["code"], "source_format");
    assert_eq!(error["details"]["reason"], "unexpected_structure");
}

// ---------- text ----------

#[test]
fn text_case_search_prints_one_line_per_decision_page_info_and_attribution() {
    let run = text_law_run(
        &[
            "case",
            "search",
            "상속세",
            "--type",
            "constitutional",
            "--limit",
            "3",
        ],
        detail("detc-search-body-text"),
    );
    assert_eq!(run.outcome.exit_code, 0, "{}", run.outcome.stderr);
    let out = run.outcome.stdout;
    assert!(out.contains("2020헌마65"), "{out}");
    assert!(out.contains("188327"), "{out}");
    assert!(
        out.contains("페이지 1 (이번 3건, 전체 204건, 다음 페이지 2)"),
        "{out}"
    );
    assert!(out.ends_with("출처: 법제처 국가법령정보센터\n"), "{out}");
}

#[test]
fn text_case_get_prints_header_parts_body_and_continuation() {
    let run = text_law_run(
        &[
            "case",
            "get",
            "--type",
            "court",
            "--id",
            "618305",
            "--max-chars",
            "50",
        ],
        detail("prec-get-supreme"),
    );
    assert_eq!(run.outcome.exit_code, 0, "{}", run.outcome.stderr);
    let out = run.outcome.stdout;
    assert!(out.contains("사건번호: 2021두55364"), "{out}");
    assert!(out.contains("법원: 대법원"), "{out}");
    assert!(out.contains("[판시사항]"), "{out}");
    assert!(!out.contains("[판결요지]"), "빈 항목은 쓰지 않는다: {out}");
    assert!(
        out.contains("(본문이 잘렸다. 이어 읽기: --offset 50)"),
        "{out}"
    );
    assert!(out.ends_with("출처: 법제처 국가법령정보센터\n"), "{out}");
}

#[test]
fn text_constitutional_get_names_the_summary_and_target_provisions() {
    let run = text_law_run(
        &["case", "get", "--type", "constitutional", "--id", "17614"],
        detail("detc-get-tax"),
    );
    let out = run.outcome.stdout;
    assert!(out.contains("[결정요지]"), "{out}");
    assert!(out.contains("[심판대상조문]"), "{out}");
}

#[test]
fn text_case_errors_go_to_stderr_as_text() {
    let run = text_law_run(
        &["case", "get", "--type", "court", "--id", "99999999"],
        detail("prec-get-missing"),
    );
    assert_eq!(run.outcome.exit_code, 4);
    assert_eq!(run.outcome.stdout, "");
    assert!(
        !run.outcome.stderr.starts_with('{'),
        "{}",
        run.outcome.stderr
    );
}

// ---------- capabilities ----------

#[test]
fn capabilities_lists_the_case_commands_and_types() {
    let caps = success(&run_offline(&["capabilities"]));
    let commands = caps["commands"].as_array().unwrap();
    for name in ["case search", "case get"] {
        let command = commands
            .iter()
            .find(|c| c["name"] == name)
            .unwrap_or_else(|| panic!("{name}이 없다"));
        assert_eq!(command["source"], "law.go.kr");
        assert_eq!(command["status"], "supported");
        let constraints = command["constraints"].as_array().unwrap();
        assert!(constraints.contains(&json!("requires LAW_OC")));
        assert!(constraints.contains(&json!("not cached; --no-cache is not accepted")));
    }
    let search = commands
        .iter()
        .find(|c| c["name"] == "case search")
        .unwrap();
    let limit = search["arguments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "--limit")
        .unwrap();
    assert_eq!(
        (limit["min"].clone(), limit["max"].clone()),
        (json!(1), json!(100))
    );
    let types: Vec<&Value> = caps["types"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["group"] == "case")
        .collect();
    assert_eq!(
        types,
        [
            &json!({"group": "case", "value": "court", "code": "prec", "name": "법원 판결",
                "status": "supported", "issue": null}),
            &json!({"group": "case", "value": "constitutional", "code": "detc",
                "name": "헌법재판소 결정", "status": "supported", "issue": null}),
        ]
    );
}

#[test]
fn ambiguous_number_matches_the_contract_example() {
    // 같은 사건번호의 행이 둘인 목록 표본(지방세법령정보시스템 행과 대법원 행).
    let run = run_law(
        &["case", "get", "--type", "court", "--number", "2021두55364"],
        detail("prec-search-nb"),
    );
    let error = failure(&run);
    let mut document: Value = serde_json::from_str(&run.outcome.stderr).unwrap();
    document.as_object_mut().unwrap().remove("diagnostics");
    assert_eq!(document, example("error-case-ambiguous.json"), "{error}");
}

#[test]
fn the_key_is_absent_from_success_text_and_capabilities_outputs() {
    let runs = [
        run_law(
            &["case", "search", "2021두55364", "--type", "court"],
            detail("prec-search-nb"),
        ),
        run_law(
            &["case", "get", "--type", "court", "--id", "618305"],
            detail("prec-get-supreme"),
        ),
        text_law_run(
            &["case", "search", "2021두55364", "--type", "court"],
            detail("prec-search-nb"),
        ),
        text_law_run(
            &["case", "get", "--type", "constitutional", "--id", "17614"],
            detail("detc-get-tax"),
        ),
        run_offline(&["capabilities"]),
    ];
    for run in &runs {
        assert_eq!(run.outcome.exit_code, 0, "{}", run.outcome.stderr);
        assert_key_absent(run);
    }
}

#[test]
fn a_result_that_echoes_the_key_is_source_format_and_never_printed() {
    // 목록 행의 사건명에 인증키가 들어 있다. 결과를 돌려주지 않고 어느 출력에도 키를 쓰지 않는다.
    let mut row = prec_row("618305", "2021두55364");
    row["사건명"] = json!(format!("취소 {SENTINEL_OC}"));
    let list = prec_list(vec![row], 1);
    for args in [
        &["case", "search", "a", "--type", "court"][..],
        &["case", "get", "--type", "court", "--number", "2021두55364"][..],
    ] {
        let run = run_law(args, vec![json_response(&list)]);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 7, "{args:?}");
        assert_eq!(
            error["details"]["reason"], "unexpected_structure",
            "{args:?}"
        );
        assert_key_absent(&run);
    }
}

#[test]
fn constitutional_get_by_number_reads_the_detc_list_without_a_source_filter_then_the_body() {
    let run = run_law(
        &[
            "case",
            "get",
            "--type",
            "constitutional",
            "--number",
            "2009헌바146",
        ],
        vec![
            json_response(&law_sample("detc-search-nb")),
            json_response(&law_sample("detc-get-tax")),
        ],
    );
    let value = success(&run);
    assert_eq!(value["case"]["id"], "17614");
    assert_eq!(value["request"]["by"], "number");
    assert_eq!(value["request"]["type"], "constitutional");
    assert!(value["target_provisions"].is_object());
    let requests = run.law_requests.borrow();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].url, "https://www.law.go.kr/DRF/lawSearch.do");
    assert_eq!(param(&requests[0], "target").as_deref(), Some("detc"));
    assert_eq!(param(&requests[0], "nb").as_deref(), Some("2009헌바146"));
    assert_eq!(param(&requests[0], "display").as_deref(), Some("100"));
    assert_eq!(param(&requests[0], "datSrcNm"), None);
    assert_eq!(requests[1].url, "https://www.law.go.kr/DRF/lawService.do");
    assert_eq!(param(&requests[1], "target").as_deref(), Some("detc"));
    assert_eq!(param(&requests[1], "ID").as_deref(), Some("17614"));
}

#[test]
fn a_number_longer_than_fifty_characters_is_invalid_before_the_key_lookup() {
    let long = "가".repeat(51);
    let spaced = format!("{} {}", "가".repeat(30), "나".repeat(21));
    for number in [long, spaced] {
        let run = run_law_without_oc(
            &["case", "get", "--type", "court", "--number", &number],
            vec![],
        );
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2);
        assert_eq!(error["code"], "invalid_argument");
        assert_eq!(error["details"]["argument"], "--number");
        assert_eq!(run.oc_calls.get(), 0);
        assert!(run.law_requests.borrow().is_empty());
    }
    // 공백을 지운 뒤 50자이면 받는다.
    let run = run_law(
        &[
            "case",
            "get",
            "--type",
            "court",
            "--number",
            &format!("{} {}", "가".repeat(25), "나".repeat(25)),
        ],
        detail("prec-search-empty"),
    );
    assert_eq!(failure(&run)["code"], "not_found");
}

#[test]
fn text_court_case_search_shows_the_court_name_column() {
    let run = text_law_run(
        &["case", "search", "2022두53921", "--type", "court"],
        detail("prec-search-single"),
    );
    assert_eq!(run.outcome.exit_code, 0, "{}", run.outcome.stderr);
    assert!(
        run.outcome
            .stdout
            .starts_with("2022두53921  법인세부과처분취소  대법원  2025-11-06  id 618289\n"),
        "{}",
        run.outcome.stdout
    );
}

// ---------- 전심 표지(#89) ----------

/// `case get --type court --id <id>`의 `prior_decisions`.
fn prior_decisions_of(sample_name: &str, id: &str) -> Value {
    let run = run_law(
        &["case", "get", "--type", "court", "--id", id],
        detail(sample_name),
    );
    success(&run)["prior_decisions"].clone()
}

fn prior(label: &str, text: &str, court: &str, iso: &str, raw: &str, number: &str) -> Value {
    json!({"label": label, "text": text, "court": court,
        "date": {"value": iso, "raw": raw}, "case_number": number})
}

#[test]
fn court_get_reads_the_prior_decision_markers_in_the_head_of_the_text() {
    // law-precedent-interface.md 13절과 law-samples/prec-get-{appeal,prior}-* 표본의 머리 표지.
    let cases = [
        (
            "prec-get-appeal-2021du59908",
            "609463",
            json!([prior(
                "원심판결",
                "수원고법 2021. 11. 5. 선고 2021누10237 판결",
                "수원고법",
                "2021-11-05",
                "2021. 11. 5.",
                "2021누10237"
            )]),
        ),
        (
            "prec-get-appeal-2021nu10237",
            "611991",
            json!([prior(
                "제1심판결",
                "수원지방법원 2020. 12. 24. 선고 2019구합72985 판결",
                "수원지방법원",
                "2020-12-24",
                "2020. 12. 24.",
                "2019구합72985"
            )]),
        ),
        (
            "prec-get-prior-2025ma7481",
            "624879",
            json!([prior(
                "원심결정",
                "의정부지법 2025. 7. 29. 자 2025나202547 결정",
                "의정부지법",
                "2025-07-29",
                "2025. 7. 29.",
                "2025나202547"
            )]),
        ),
        (
            "prec-get-prior-2024no3084",
            "624007",
            json!([prior(
                "환송 전 당심판결",
                "의정부지법 2021. 9. 30. 선고 2020노3230 판결",
                "의정부지법",
                "2021-09-30",
                "2021. 9. 30.",
                "2020노3230"
            )]),
        ),
        ("prec-get-appeal-2019guhap72985", "611993", json!([])),
    ];
    for (name, id, expected) in cases {
        assert_eq!(prior_decisions_of(name, id), expected, "{name}");
    }
}

#[test]
fn a_prior_marker_that_does_not_parse_keeps_the_text_and_nulls_the_parts() {
    let mut body: Value = serde_json::from_str(&law_sample("prec-get-supreme")).unwrap();
    body["PrecService"]["판례내용"] = json!(
        "【원고, 피상고인】 ○○○<br/>【원심판결】  서울고법 판결   <br/>【주    문】<br/>상고를 기각한다."
    );
    let run = run_law(
        &["case", "get", "--type", "court", "--id", "618305"],
        vec![json_response(&body.to_string())],
    );
    assert_eq!(
        success(&run)["prior_decisions"],
        json!([{"label": "원심판결", "text": "서울고법 판결", "court": null,
            "date": null, "case_number": null}])
    );
}

/// 머리 표지 한 줄만 바꾼 판결 본문으로 `case get`을 돌려 `prior_decisions`를 받는다.
fn prior_decisions_for_marker(marker_line: &str) -> Value {
    let mut body: Value = serde_json::from_str(&law_sample("prec-get-supreme")).unwrap();
    body["PrecService"]["판례내용"] = json!(format!(
        "【원고】 ○○○<br/>{marker_line}<br/>【주    문】<br/>상고를 기각한다."
    ));
    let run = run_law(
        &["case", "get", "--type", "court", "--id", "618305"],
        vec![json_response(&body.to_string())],
    );
    success(&run)["prior_decisions"].clone()
}

#[test]
fn a_prior_marker_whose_case_number_or_court_is_not_one_keeps_only_the_text() {
    // 사건번호 전체가 `연도 4자리 + 한글 사건부호 + 번호`(병합 사건은 쉼표로 이은 번호와 `(병합)`)여야 하고,
    // 법원 이름은 `법`이나 `법원`으로 끝나야 한다.
    for text in [
        "서울고법 2021. 11. 5. 선고 확인 불가 판결",
        "서울고법 2021. 11. 5. 선고 20누1234 판결",
        "서울고법 2021. 11. 5. 선고 2020누1 확인 불가 판결",
        "서울고법 2021. 11. 5. 선고 2020누1234, 판결",
        "어딘가 2021. 11. 5. 선고 2020누1234 판결",
    ] {
        assert_eq!(
            prior_decisions_for_marker(&format!("【원심판결】 {text}")),
            json!([{"label": "원심판결", "text": text, "court": null,
                "date": null, "case_number": null}]),
            "{text}"
        );
    }
}

#[test]
fn prior_date_raw_and_case_number_keep_the_source_spacing() {
    let text = "서울고법 2021.  11. 5. 선고 2020누1234,  2020누1235(병합) 판결";
    assert_eq!(
        prior_decisions_for_marker(&format!("【원심판결】 {text}")),
        json!([{"label": "원심판결", "text": text, "court": "서울고법",
            "date": {"value": "2021-11-05", "raw": "2021.  11. 5."},
            "case_number": "2020누1234,  2020누1235(병합)"}])
    );
}

#[test]
fn a_merged_case_number_with_a_short_second_number_is_kept_whole() {
    // loom 카탈로그의 `대법원 2009두23617,23624` 같은 병합 표기.
    let text = "서울고법 2009. 7. 9. 선고 2008누12345,23624 판결";
    assert_eq!(
        prior_decisions_for_marker(&format!("【원심판결】 {text}"))[0]["case_number"],
        "2008누12345,23624"
    );
}

#[test]
fn markers_after_the_order_are_not_prior_decisions() {
    // 주문 뒤(이유 등)에 같은 모양의 표지가 와도 전심으로 읽지 않는다.
    let mut body: Value = serde_json::from_str(&law_sample("prec-get-supreme")).unwrap();
    body["PrecService"]["판례내용"] = json!(
        "【원고】 ○○○<br/>【주    문】<br/>청구를 기각한다.<br/>【이    유】<br/>【원심판결】 서울고법 2021. 10. 1. 선고 2020누47436 판결"
    );
    let run = run_law(
        &["case", "get", "--type", "court", "--id", "618305"],
        vec![json_response(&body.to_string())],
    );
    assert_eq!(success(&run)["prior_decisions"], json!([]));
}

#[test]
fn constitutional_get_has_no_prior_decisions() {
    let run = run_law(
        &["case", "get", "--type", "constitutional", "--id", "17614"],
        detail("detc-get-tax"),
    );
    let value = success(&run);
    // 키가 없는 것과 구별한다. 헌재 결정은 읽지 않는 유형이라 null이다.
    assert!(
        value.as_object().unwrap().contains_key("prior_decisions"),
        "{value}"
    );
    assert_eq!(value["prior_decisions"], Value::Null);
}

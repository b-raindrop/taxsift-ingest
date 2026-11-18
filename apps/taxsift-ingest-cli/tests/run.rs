//! `run` 단위 테스트: 가짜 전송과 고정 시계로 명령 실행 결과를 확인한다.

mod support;

use support::*;

#[test]
fn version_flag_prints_name_and_version_with_exit_zero() {
    let run = run_offline(&["--version"]);
    assert_eq!(run.outcome.exit_code, 0);
    assert_eq!(
        run.outcome.stdout,
        format!("taxsift-ingest {}\n", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(run.outcome.stderr, "");
}

#[test]
fn help_flag_prints_usage_to_stdout_with_exit_zero() {
    let run = run_offline(&["--help"]);
    assert_eq!(run.outcome.exit_code, 0);
    assert_eq!(run.outcome.stderr, "");
    for word in ["ruling", "precedent", "law", "capabilities", "--format"] {
        assert!(
            run.outcome.stdout.contains(word),
            "{word}: {}",
            run.outcome.stdout
        );
    }
}

#[test]
fn unknown_option_is_invalid_argument_with_exit_two() {
    let run = run_offline(&["ruling", "search", "상속", "--type", "inquiry", "--bogus"]);
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["retryable"], false);
    assert_eq!(error["details"]["argument"], "--bogus");
    assert!(
        error["message"].as_str().unwrap().contains("모르는 옵션"),
        "{error}"
    );
}

#[test]
fn missing_type_is_invalid_argument_naming_the_option() {
    let run = run_offline(&["ruling", "search", "상속주택"]);
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--type");
    assert!(error["details"]["value"].is_null());
    assert!(
        error["message"].as_str().unwrap().contains("빠졌다"),
        "{error}"
    );
}

#[test]
fn type_of_other_group_is_invalid_argument_listing_allowed_values() {
    let run = run_offline(&["ruling", "search", "상속주택", "--type", "tribunal"]);
    let error = failure(&run);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--type");
    assert_eq!(error["details"]["value"], "tribunal");
    assert_eq!(
        error["details"]["allowed_values"],
        serde_json::json!(["inquiry", "advance-ruling", "standard-advice"])
    );
}

#[test]
fn id_and_number_together_is_invalid_argument() {
    let run = run_offline(&[
        "ruling",
        "get",
        "--id",
        "200000000000024111",
        "--number",
        "서면-2025-법규재산-4289",
    ]);
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(error["code"], "invalid_argument");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("함께 쓸 수 없다"),
        "{error}"
    );
}

#[test]
fn neither_id_nor_number_is_invalid_argument() {
    let run = run_offline(&["ruling", "get"]);
    let error = failure(&run);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--id|--number");
}

#[test]
fn sort_other_than_produced_desc_is_invalid_argument() {
    let run = run_offline(&[
        "ruling",
        "search",
        "상속주택",
        "--type",
        "inquiry",
        "--sort",
        "relevance",
    ]);
    let error = failure(&run);
    assert_eq!(error["details"]["argument"], "--sort");
    assert_eq!(error["details"]["value"], "relevance");
    assert_eq!(
        error["details"]["allowed_values"],
        serde_json::json!(["produced-desc"])
    );
}

#[test]
fn non_numeric_limit_is_invalid_argument() {
    let run = run_offline(&[
        "ruling",
        "search",
        "상속주택",
        "--type",
        "inquiry",
        "--limit",
        "many",
    ]);
    let error = failure(&run);
    assert_eq!(error["details"]["argument"], "--limit");
    assert_eq!(error["details"]["value"], "many");
    assert!(
        error["message"].as_str().unwrap().contains("형식이 틀렸다"),
        "{error}"
    );
}

#[test]
fn no_command_is_invalid_argument() {
    let run = run_offline(&[]);
    let error = failure(&run);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "command");
}

fn inquiry_page1() -> String {
    sample("source-samples/search-inquiry-page1.response.json")
}

#[test]
fn search_success_prints_one_json_line_matching_the_contract_example() {
    let run = run_with(
        &[
            "ruling",
            "search",
            "상속주택",
            "--type",
            "inquiry",
            "--limit",
            "2",
        ],
        vec![json_response(&inquiry_page1())],
    );
    let value = success(&run);
    // 예시 search-inquiry.json은 같은 표본으로 만든 값이고 retrieved_at만 다르다.
    let mut expected = example("search-inquiry.json");
    expected["retrieved_at"] = serde_json::json!("2026-11-18T05:21:00Z");
    assert_eq!(value, expected);
}

#[test]
fn search_without_results_prints_empty_items_like_the_contract_example() {
    let run = run_with(
        &[
            "ruling",
            "search",
            "zqxjv존재하지않는검색어",
            "--type",
            "inquiry",
        ],
        vec![json_response(&sample(
            "source-samples/search-inquiry-empty.response.json",
        ))],
    );
    let value = success(&run);
    let mut expected = example("search-empty.json");
    expected["retrieved_at"] = serde_json::json!("2026-11-18T05:21:00Z");
    assert_eq!(value, expected);
}

#[test]
fn search_defaults_fill_page_one_and_limit_ten_in_request_and_output() {
    let run = run_with(
        &["ruling", "search", "상속주택", "--type", "inquiry"],
        vec![json_response(&inquiry_page1())],
    );
    let value = success(&run);
    assert_eq!(value["request"]["page"], 1);
    assert_eq!(value["request"]["limit"], 10);
    assert_eq!(value["request"]["sort"], "produced-desc");
    let requests = run.requests.borrow();
    assert_eq!(requests.len(), 1);
    let form = |key: &str| {
        requests[0]
            .form
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
            .unwrap()
    };
    assert_eq!(form("actionId"), "ASIPDI002PR01");
    let param: serde_json::Value = serde_json::from_str(&form("paramData")).unwrap();
    assert_eq!(param["startCount"], 1);
    assert_eq!(param["viewCount"], 10);
    assert_eq!(param["dcmClCdCtl"], serde_json::json!(["001_02"]));
    assert_eq!(param["icldVcbCtl"], serde_json::json!(["상속주택"]));
}

#[test]
fn search_date_range_and_page_reach_the_source_request_and_the_output() {
    let run = run_with(
        &[
            "ruling",
            "search",
            " 상속주택 ",
            "--type",
            "inquiry",
            "--page",
            "3",
            "--from",
            "2025-01-01",
            "--to",
            "2025-12-31",
        ],
        vec![json_response(&inquiry_page1())],
    );
    let value = success(&run);
    assert_eq!(value["request"]["query"], "상속주택");
    assert_eq!(value["request"]["page"], 3);
    assert_eq!(value["request"]["from"], "2025-01-01");
    assert_eq!(value["request"]["to"], "2025-12-31");
    let requests = run.requests.borrow();
    let param = &requests[0]
        .form
        .iter()
        .find(|(k, _)| k == "paramData")
        .unwrap()
        .1;
    let param: serde_json::Value = serde_json::from_str(param).unwrap();
    assert_eq!(param["startCount"], 3);
    assert_eq!(param["bltnStrtDt"], "20250101");
    assert_eq!(param["bltnEndDt"], "20251231");
}

#[test]
fn retrieved_at_is_utc_with_hand_computed_dates() {
    // (UNIX 초, 기대 문자열): 윤일, 윤년이 아닌 100의 배수 해, 1초 전 자정 경계를 손으로 계산했다.
    let cases = [
        (0, "1970-01-01T00:00:00Z"),
        (951_782_400, "2000-02-29T00:00:00Z"),
        (1_709_164_799, "2024-02-28T23:59:59Z"),
        (1_794_979_260, "2026-11-18T05:21:00Z"),
        (4_107_542_400, "2100-03-01T00:00:00Z"),
    ];
    for (seconds, expected) in cases {
        let run = run_at(
            &["ruling", "search", "상속주택", "--type", "inquiry"],
            vec![json_response(&inquiry_page1())],
            seconds,
        );
        assert_eq!(success(&run)["retrieved_at"], expected, "{seconds}");
    }
}

#[test]
fn limit_above_maximum_is_invalid_argument_with_range_and_clamped_command() {
    let run = run_offline(&[
        "ruling",
        "search",
        "상속주택",
        "--type",
        "inquiry",
        "--limit",
        "500",
    ]);
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--limit");
    assert_eq!(error["details"]["value"], "500");
    assert_eq!(error["details"]["min"], 1);
    assert_eq!(error["details"]["max"], 50);
    assert_eq!(
        error["suggested_commands"],
        serde_json::json!(["taxsift-ingest ruling search 상속주택 --type inquiry --limit 50"])
    );
}

#[test]
fn malformed_from_date_is_invalid_argument_with_expected_format() {
    let run = run_offline(&[
        "ruling",
        "search",
        "상속주택",
        "--type",
        "inquiry",
        "--from",
        "2025-13-01",
    ]);
    let error = failure(&run);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--from");
    assert_eq!(error["details"]["value"], "2025-13-01");
    assert_eq!(error["details"]["expected_format"], "YYYY-MM-DD");
}

#[test]
fn from_after_to_is_invalid_argument() {
    let run = run_offline(&[
        "ruling",
        "search",
        "상속주택",
        "--type",
        "inquiry",
        "--from",
        "2025-12-31",
        "--to",
        "2025-01-01",
    ]);
    let error = failure(&run);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--from");
}

#[test]
fn planned_commands_are_unsupported_with_their_issue_number() {
    let cases: [(&[&str], &str, u64); 5] = [
        (
            &["precedent", "search", "상속", "--type", "tribunal"],
            "precedent search",
            12,
        ),
        (
            &["precedent", "get", "--id", "200000000000023931"],
            "precedent get",
            12,
        ),
        (&["law", "search", "상속세 및 증여세법"], "law search", 19),
        (&["law", "get", "--law-id", "001561"], "law get", 19),
        (
            &[
                "law",
                "article",
                "--law-id",
                "001561",
                "--article",
                "제18조의2",
            ],
            "law article",
            19,
        ),
    ];
    for (args, command, issue) in cases {
        let run = run_offline(args);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2, "{command}");
        assert_eq!(error["code"], "unsupported", "{command}");
        assert_eq!(error["retryable"], false);
        assert_eq!(error["details"]["command"], command);
        assert_eq!(error["details"]["issue"], issue, "{command}");
    }
}

#[test]
fn planned_ruling_types_are_unsupported_with_issue_eleven_and_inquiry_command() {
    for value in ["advance-ruling", "standard-advice"] {
        let run = run_offline(&["ruling", "search", "상속주택", "--type", value]);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2);
        assert_eq!(error["code"], "unsupported");
        assert_eq!(error["details"]["argument"], "--type");
        assert_eq!(error["details"]["value"], value);
        assert_eq!(error["details"]["issue"], 11);
        assert_eq!(
            error["details"]["supported_values"],
            serde_json::json!(["inquiry"])
        );
        assert_eq!(
            error["suggested_commands"],
            serde_json::json!(["taxsift-ingest ruling search 상속주택 --type inquiry"])
        );
    }
}

#[test]
fn planned_search_options_are_unsupported_with_issue_nine() {
    let cases = [
        ("--exclude", "증여"),
        ("--tax", "양도소득세"),
        ("--date-field", "registered"),
    ];
    for (option, value) in cases {
        let run = run_offline(&[
            "ruling",
            "search",
            "상속주택",
            "--type",
            "inquiry",
            option,
            value,
        ]);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2, "{option}");
        assert_eq!(error["code"], "unsupported", "{option}");
        assert_eq!(error["details"]["argument"], option);
        assert_eq!(error["details"]["value"], value);
        assert_eq!(error["details"]["issue"], 9);
        assert_eq!(error["details"]["supported_values"], serde_json::json!([]));
        assert_eq!(
            error["suggested_commands"],
            serde_json::json!(["taxsift-ingest ruling search 상속주택 --type inquiry"])
        );
    }
}

#[test]
fn ruling_get_by_number_is_unsupported_with_issue_seven_and_id_alternative() {
    let run = run_offline(&["ruling", "get", "--number", "서면-2025-법규재산-4289"]);
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(error["code"], "unsupported");
    assert_eq!(error["details"]["command"], "ruling get");
    assert_eq!(error["details"]["argument"], "--number");
    assert_eq!(error["details"]["value"], "서면-2025-법규재산-4289");
    assert_eq!(error["details"]["issue"], 7);
    assert_eq!(
        error["details"]["supported_values"],
        serde_json::json!(["--id"])
    );
}

fn param_data(request: &taxsift_ingest_core::http::Request) -> serde_json::Value {
    let raw = &request
        .form
        .iter()
        .find(|(k, _)| k == "paramData")
        .unwrap()
        .1;
    serde_json::from_str(raw).unwrap()
}

#[test]
fn get_by_id_success_prints_document_with_filled_request() {
    let run = run_with(
        &["ruling", "get", "--id", DETAIL_ID],
        vec![json_response(&detail_body("02"))],
    );
    let value = success(&run);
    assert_eq!(value["kind"], "document");
    assert_eq!(value["source"], "taxlaw.nts.go.kr");
    assert_eq!(value["retrieved_at"], "2026-11-18T05:21:00Z");
    assert_eq!(
        value["request"],
        serde_json::json!({
            "group": "ruling", "by": "id", "id": DETAIL_ID, "number": null,
            "max_chars": 20000, "offset": 0
        })
    );
    assert_eq!(value["document"]["id"], DETAIL_ID);
    assert_eq!(value["document"]["group"], "ruling");
    assert_eq!(value["document"]["type"], "inquiry");
    assert_eq!(value["document"]["type_code"], "02");
    assert_eq!(value["document"]["type_name"], "질의회신");
    let requests = run.requests.borrow();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        param_data(&requests[0]),
        serde_json::json!({"dcmDVO": {"ntstDcmId": DETAIL_ID}})
    );
}

#[test]
fn get_max_chars_and_offset_slice_the_body_and_are_echoed() {
    let run = run_with(
        &[
            "ruling",
            "get",
            "--id",
            DETAIL_ID,
            "--max-chars",
            "5",
            "--offset",
            "3",
        ],
        vec![json_response(&detail_body("02"))],
    );
    let value = success(&run);
    assert_eq!(value["request"]["max_chars"], 5);
    assert_eq!(value["request"]["offset"], 3);
    let full_text = &value["document"]["full_text"];
    assert_eq!(full_text["offset"], 3);
    assert_eq!(full_text["returned_chars"], 5);
    assert_eq!(full_text["truncated"], true);
    assert_eq!(full_text["next_offset"], 8);
}

#[test]
fn get_document_of_precedent_group_is_type_mismatch_with_precedent_command() {
    let run = run_with(
        &["ruling", "get", "--id", DETAIL_ID],
        vec![json_response(&detail_body("08"))],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 5);
    assert_eq!(error["code"], "type_mismatch");
    assert_eq!(error["retryable"], false);
    assert_eq!(error["details"]["expected_group"], "ruling");
    assert_eq!(error["details"]["actual_group"], "precedent");
    assert_eq!(
        error["details"]["candidates"],
        serde_json::json!([{
            "id": DETAIL_ID,
            "document_number": "사전-2026-법규재산-1381",
            "group": "precedent",
            "type": "tribunal",
            "type_code": "08",
            "title": "거소신고증을 발급받은 상속인이 비거주자에 대한 상속세 신고기한 특례를 적용받을 수 있는지 여부"
        }])
    );
    assert_eq!(
        error["suggested_commands"],
        serde_json::json!([format!("taxsift-ingest precedent get --id {DETAIL_ID}")])
    );
}

#[test]
fn get_planned_ruling_types_are_unsupported_with_issue_eleven() {
    for code in ["01", "03"] {
        let run = run_with(
            &["ruling", "get", "--id", DETAIL_ID],
            vec![json_response(&detail_body(code))],
        );
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2, "{code}");
        assert_eq!(error["code"], "unsupported", "{code}");
        assert_eq!(error["details"]["command"], "ruling get");
        assert_eq!(error["details"]["issue"], 11, "{code}");
        assert_eq!(
            error["details"]["supported_values"],
            serde_json::json!(["inquiry"])
        );
    }
}

#[test]
fn get_document_with_unknown_type_code_is_unsupported_without_issue() {
    let run = run_with(
        &["ruling", "get", "--id", DETAIL_ID],
        vec![json_response(&detail_body("04"))],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(error["code"], "unsupported");
    assert!(error["details"]["issue"].is_null());
    assert_eq!(error["details"]["value"], DETAIL_ID);
}

#[test]
fn get_missing_document_is_not_found_with_exit_four() {
    let run = run_with(
        &["ruling", "get", "--id", "999999999999999999"],
        vec![json_response(&sample(
            "source-samples/detail-missing-id.response.json",
        ))],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 4);
    assert_eq!(error["code"], "not_found");
    assert_eq!(error["retryable"], false);
    assert_eq!(
        error["details"],
        serde_json::json!({"target": "document", "id": "999999999999999999"})
    );
}

#[test]
fn get_offset_beyond_body_is_invalid_argument_after_the_response() {
    let run = run_with(
        &["ruling", "get", "--id", DETAIL_ID, "--offset", "999999"],
        vec![json_response(&detail_body("02"))],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--offset");
    assert_eq!(error["details"]["value"], "999999");
}

#[test]
fn get_max_chars_zero_is_invalid_argument_before_any_request() {
    let run = run_offline(&["ruling", "get", "--id", DETAIL_ID, "--max-chars", "0"]);
    let error = failure(&run);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--max-chars");
    assert_eq!(error["details"]["min"], 1);
    assert_eq!(error["details"]["max"], 200000);
}

#[test]
fn get_non_numeric_id_is_invalid_argument_before_any_request() {
    let run = run_offline(&["ruling", "get", "--id", "abc"]);
    let error = failure(&run);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--id");
    assert_eq!(error["details"]["value"], "abc");
}

fn raw_response(
    status: u16,
    content_type: &str,
    body: &str,
) -> Result<taxsift_ingest_core::http::Response, taxsift_ingest_core::http::TransportError> {
    Ok(taxsift_ingest_core::http::Response {
        status,
        content_type: Some(content_type.to_string()),
        body: body.as_bytes().to_vec(),
    })
}

const SEARCH: [&str; 5] = ["ruling", "search", "상속주택", "--type", "inquiry"];

#[test]
fn source_failure_status_is_source_error_with_message_and_exit_seven() {
    let run = run_with(
        &SEARCH,
        vec![json_response(&sample(
            "source-samples/error-unknown-action.response.json",
        ))],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 7);
    assert_eq!(error["code"], "source_error");
    assert_eq!(error["retryable"], true);
    assert_eq!(
        error["details"],
        serde_json::json!({"source": "taxlaw.nts.go.kr", "source_message": "ActionID를 확인하여 주세요."})
    );
}

#[test]
fn html_response_is_source_format_not_json_with_exit_seven() {
    let run = run_with(
        &SEARCH,
        vec![raw_response(
            200,
            "text/html; charset=UTF-8",
            "<html></html>",
        )],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 7);
    assert_eq!(error["code"], "source_format");
    assert_eq!(error["retryable"], true);
    assert_eq!(
        error["details"],
        serde_json::json!({
            "source": "taxlaw.nts.go.kr", "http_status": 200,
            "content_type": "text/html; charset=UTF-8", "reason": "not_json"
        })
    );
}

#[test]
fn server_error_status_is_source_format_http_status() {
    let run = run_with(&SEARCH, vec![raw_response(503, "text/html", "")]);
    let error = failure(&run);
    assert_eq!(error["code"], "source_format");
    assert_eq!(error["details"]["http_status"], 503);
    assert_eq!(error["details"]["reason"], "http_status");
}

#[test]
fn unexpected_json_structure_is_source_format_unexpected_structure() {
    let run = run_with(
        &SEARCH,
        vec![json_response(r#"{"status":"SUCCESS","data":{}}"#)],
    );
    let error = failure(&run);
    assert_eq!(error["code"], "source_format");
    assert_eq!(error["details"]["reason"], "unexpected_structure");
}

#[test]
fn transport_failures_are_network_errors_with_their_reason_and_exit_eight() {
    use taxsift_ingest_core::http::TransportError;
    let cases = [
        (TransportError::Timeout, "timeout"),
        (TransportError::Connect, "connect"),
        (TransportError::Tls, "tls"),
    ];
    for (failure_kind, reason) in cases {
        let run = run_with(&SEARCH, vec![Err(failure_kind)]);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 8, "{reason}");
        assert_eq!(error["code"], "network");
        assert_eq!(error["retryable"], true);
        assert_eq!(
            error["details"],
            serde_json::json!({"source": "taxlaw.nts.go.kr", "reason": reason})
        );
    }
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
fn text_search_prints_one_line_per_item_and_page_info() {
    let run = text_run(
        &[
            "ruling",
            "search",
            "상속주택",
            "--type",
            "inquiry",
            "--limit",
            "2",
        ],
        vec![json_response(&inquiry_page1())],
    );
    assert_eq!(run.outcome.exit_code, 0);
    assert_eq!(run.outcome.stderr, "");
    assert_eq!(
        run.outcome.stdout,
        "서면-2025-법규재산-4289  동일세대원이 주택과 부수토지를 각각 소유한 경우 부수토지의 장특공제 표2 적용시 거주기간 산정방법  2026-10-29\n\
         서면-2025-부동산-3612  종전주택 취득 후 1년 내 신규주택 취득 시 일시적 2주택 적용 여부  2026-09-30\n\
         페이지 1 (이번 2건, 전체 6636건, 다음 페이지 2)\n"
    );
}

#[test]
fn text_empty_search_prints_only_page_info() {
    let run = text_run(
        &[
            "ruling",
            "search",
            "zqxjv존재하지않는검색어",
            "--type",
            "inquiry",
        ],
        vec![json_response(&sample(
            "source-samples/search-inquiry-empty.response.json",
        ))],
    );
    assert_eq!(run.outcome.exit_code, 0);
    assert_eq!(
        run.outcome.stdout,
        "페이지 1 (이번 0건, 전체 0건, 다음 페이지 없음)\n"
    );
}

#[test]
fn text_document_prints_header_lines_blank_line_and_body() {
    let json_run = run_with(
        &["ruling", "get", "--id", DETAIL_ID, "--max-chars", "5"],
        vec![json_response(&detail_body("02"))],
    );
    let body = success(&json_run)["document"]["full_text"]["text"]
        .as_str()
        .unwrap()
        .to_string();
    let run = text_run(
        &["ruling", "get", "--id", DETAIL_ID, "--max-chars", "5"],
        vec![json_response(&detail_body("02"))],
    );
    assert_eq!(run.outcome.exit_code, 0);
    assert_eq!(run.outcome.stderr, "");
    let expected_head = "문서번호: 사전-2026-법규재산-1381\n\
        제목: 거소신고증을 발급받은 상속인이 비거주자에 대한 상속세 신고기한 특례를 적용받을 수 있는지 여부\n\
        유형: 질의회신\n\
        생산일자: 2026-10-29\n\
        ID: 200000000000024111\n\n";
    assert_eq!(
        run.outcome.stdout,
        format!("{expected_head}{body}\n(본문이 잘렸다. 이어 읽기: --offset 5)\n")
    );
}

#[test]
fn text_error_goes_to_stderr_as_code_message_and_hint_with_same_exit_code() {
    let run = text_run(
        &["ruling", "search", "상속주택", "--type", "advance-ruling"],
        vec![],
    );
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(run.outcome.stdout, "");
    let lines: Vec<&str> = run.outcome.stderr.lines().collect();
    assert_eq!(lines.len(), 2, "{}", run.outcome.stderr);
    assert!(lines[0].starts_with("오류(unsupported): "), "{}", lines[0]);
    assert!(lines[1].starts_with("힌트: "), "{}", lines[1]);
    assert!(run.outcome.stderr.ends_with('\n'));
}

#[test]
fn text_format_applies_to_argument_errors_too() {
    let run = run_with(
        &[
            "ruling",
            "search",
            "상속주택",
            "--type",
            "inquiry",
            "--bogus",
            "--format",
            "text",
        ],
        vec![],
    );
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(run.outcome.stdout, "");
    assert!(
        run.outcome.stderr.starts_with("오류(invalid_argument): "),
        "{}",
        run.outcome.stderr
    );
}

#[test]
fn text_format_before_the_subcommand_also_selects_text() {
    let run = run_with(
        &[
            "--format",
            "text",
            "ruling",
            "search",
            "상속주택",
            "--type",
            "inquiry",
        ],
        vec![json_response(&inquiry_page1())],
    );
    assert!(
        run.outcome.stdout.contains("페이지 1 ("),
        "{}",
        run.outcome.stdout
    );
}

#[test]
fn unknown_format_value_is_invalid_argument() {
    let run = run_offline(&["--format", "yaml", "ruling", "get", "--id", "1"]);
    let error = failure(&run);
    assert_eq!(error["details"]["argument"], "--format");
    assert_eq!(
        error["details"]["allowed_values"],
        serde_json::json!(["json", "text"])
    );
}

#[test]
fn capabilities_matches_the_contract_example_with_this_prs_planned_number() {
    let run = run_offline(&["capabilities"]);
    let value = success(&run);
    let mut expected = example("capabilities.json");
    expected["cli_version"] = serde_json::json!(env!("CARGO_PKG_VERSION"));
    // 예시는 --number를 지원으로 적었지만 이 PR에서는 예정(#7)이다(묶음 B에서 연결).
    let ruling_get = expected["commands"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|c| c["name"] == "ruling get")
        .unwrap();
    let number = ruling_get["arguments"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|a| a["name"] == "--number")
        .unwrap();
    number["status"] = serde_json::json!("planned");
    number["issue"] = serde_json::json!(7);
    assert_eq!(value, expected);
}

#[test]
fn capabilities_accepts_explicit_json_format() {
    let run = run_offline(&["capabilities", "--format", "json"]);
    assert_eq!(success(&run)["kind"], "capabilities");
}

#[test]
fn capabilities_with_text_format_is_invalid_argument() {
    let run = run_offline(&["capabilities", "--format", "text"]);
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--format");
    assert_eq!(error["details"]["value"], "text");
    assert_eq!(
        error["details"]["allowed_values"],
        serde_json::json!(["json"])
    );
}

#[test]
fn every_capabilities_argument_appears_in_that_commands_help() {
    let caps = success(&run_offline(&["capabilities"]));
    for command in caps["commands"].as_array().unwrap() {
        let name = command["name"].as_str().unwrap();
        let mut args: Vec<&str> = name.split(' ').collect();
        args.push("--help");
        let help = run_offline(&args).outcome.stdout;
        for argument in command["arguments"].as_array().unwrap() {
            let arg = argument["name"].as_str().unwrap();
            // 위치 인자는 도움말에 `<QUERY>`로 나온다.
            let shown = if argument["kind"] == "positional" {
                format!("<{arg}>")
            } else {
                arg.to_string()
            };
            assert!(
                help.contains(&shown),
                "{name} --help에 {shown}가 없다:\n{help}"
            );
        }
    }
}

// ---------- 보안 리뷰: text 출력의 터미널 제어 문자 ----------

#[test]
fn text_output_escapes_terminal_control_characters_from_the_source() {
    // 원천 제목에 ESC 시퀀스(화면 지우기)와 BEL이 들어 있어도 터미널이 해석하지 않게 글자로 바꾼다.
    let mut body: serde_json::Value = serde_json::from_str(&inquiry_page1()).unwrap();
    body["data"]["ASIPDI002PR01"]["body"][0]["dcm"]["TTL"] =
        serde_json::json!("제목\u{1b}[2J\u{7}");
    let run = text_run(
        &[
            "ruling",
            "search",
            "상속주택",
            "--type",
            "inquiry",
            "--limit",
            "2",
        ],
        vec![json_response(&body.to_string())],
    );

    assert_eq!(run.outcome.exit_code, 0);
    assert!(
        !run.outcome.stdout.contains('\u{1b}'),
        "{:?}",
        run.outcome.stdout
    );
    assert!(
        !run.outcome.stdout.contains('\u{7}'),
        "{:?}",
        run.outcome.stdout
    );
    assert!(
        run.outcome.stdout.contains("제목\\u{1b}[2J\\u{7}"),
        "{:?}",
        run.outcome.stdout
    );
}

#[test]
fn text_error_escapes_control_characters_from_arguments() {
    // --id 값은 오류 메시지에 그대로 들어간다.
    let run = text_run(&["ruling", "get", "--id", "12\u{1b}[2J34"], vec![]);

    assert_eq!(run.outcome.exit_code, 2);
    assert!(
        run.outcome.stderr.contains("12\\u{1b}[2J34"),
        "{:?}",
        run.outcome.stderr
    );
    assert!(
        !run.outcome.stderr.contains('\u{1b}'),
        "{:?}",
        run.outcome.stderr
    );
}

// ---------- 코드 리뷰: 추천 명령은 실행 가능해야 하고 힌트는 실제 원인을 말해야 한다 ----------

#[test]
fn planned_type_with_another_invalid_argument_suggests_no_command() {
    // inquiry로 바꿔도 --limit 500 때문에 실패하므로 추천하지 않는다.
    let run = run_offline(&[
        "ruling",
        "search",
        "상속주택",
        "--type",
        "advance-ruling",
        "--limit",
        "500",
    ]);
    let error = failure(&run);
    assert_eq!(error["code"], "unsupported");
    assert_eq!(error["suggested_commands"], serde_json::json!([]));
}

#[test]
fn planned_option_with_dates_out_of_order_suggests_no_command() {
    let run = run_offline(&[
        "ruling",
        "search",
        "상속주택",
        "--type",
        "inquiry",
        "--tax",
        "income",
        "--from",
        "2025-12-31",
        "--to",
        "2025-01-01",
    ]);
    let error = failure(&run);
    assert_eq!(error["code"], "unsupported");
    assert_eq!(error["suggested_commands"], serde_json::json!([]));
}

#[test]
fn offset_beyond_body_hint_names_the_body_length() {
    let run = run_with(
        &["ruling", "get", "--id", DETAIL_ID, "--offset", "999999"],
        vec![json_response(&detail_body("02"))],
    );
    let hint = failure(&run)["hint"].as_str().unwrap().to_string();
    assert!(hint.contains("본문은"), "{hint}");
    assert!(!hint.contains("이상이어야"), "{hint}");
}

#[test]
fn from_after_to_hint_is_about_order_not_format() {
    let run = run_offline(&[
        "ruling",
        "search",
        "상속주택",
        "--type",
        "inquiry",
        "--from",
        "2025-12-31",
        "--to",
        "2025-01-01",
    ]);
    let hint = failure(&run)["hint"].as_str().unwrap().to_string();
    assert!(hint.contains("--to보다 늦을 수 없다"), "{hint}");
    assert!(!hint.contains("형식"), "{hint}");
}

#[test]
fn clamped_page_with_another_out_of_range_limit_suggests_no_command() {
    // --page만 1로 고쳐도 --limit 500 때문에 실패하므로 추천하지 않는다.
    let run = run_offline(&[
        "ruling",
        "search",
        "상속주택",
        "--type",
        "inquiry",
        "--page",
        "0",
        "--limit",
        "500",
    ]);
    let error = failure(&run);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["suggested_commands"], serde_json::json!([]));
}

/// POSIX 셸의 단어 나누기 중 추천 명령이 쓰는 부분만 흉내 낸다: 작은따옴표와 따옴표 밖 `\` 이스케이프.
fn shell_words(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let (mut quoted, mut in_word) = (false, false);
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                quoted = !quoted;
                in_word = true;
            }
            ' ' if !quoted => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                }
                in_word = false;
            }
            // 따옴표 밖 `\`는 다음 글자를 그대로 둔다(`'\''`의 가운데 `'`).
            '\\' if !quoted => {
                word.extend(chars.next());
                in_word = true;
            }
            _ => {
                word.push(c);
                in_word = true;
            }
        }
    }
    if in_word {
        words.push(word);
    }
    words
}

#[test]
fn suggested_search_commands_parse_back_and_succeed() {
    // 추천 명령을 셸처럼 나눠 다시 실행하면 성공해야 한다. 옵션처럼 보이는 검색어와 따옴표가 든 검색어.
    let cases: [&[&str]; 3] = [
        &[
            "ruling", "search", " -foo", "--type", "inquiry", "--limit", "500",
        ],
        &[
            "ruling",
            "search",
            "--type",
            "advance-ruling",
            "--",
            "-상속",
        ],
        &[
            "ruling",
            "search",
            "상속 주택's",
            "--type",
            "inquiry",
            "--page",
            "0",
        ],
    ];
    for args in cases {
        let error = failure(&run_offline(args));
        let suggested = error["suggested_commands"].as_array().unwrap();
        assert_eq!(suggested.len(), 1, "{args:?}: {error}");
        let words = shell_words(suggested[0].as_str().unwrap());
        assert_eq!(words[0], "taxsift-ingest");
        let again: Vec<&str> = words[1..].iter().map(String::as_str).collect();
        let run = run_with(&again, vec![json_response(&inquiry_page1())]);
        assert_eq!(
            run.outcome.exit_code, 0,
            "{again:?}: {}",
            run.outcome.stderr
        );
    }
}

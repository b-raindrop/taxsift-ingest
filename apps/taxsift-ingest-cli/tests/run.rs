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
fn sort_other_than_the_four_values_is_invalid_argument() {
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
        serde_json::json!([
            "produced-desc",
            "produced-asc",
            "registered-desc",
            "registered-asc"
        ])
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
    // 예시 search-inquiry.json은 같은 표본으로 만든 값이고 retrieved_at과 소요 시간만 다르다.
    let mut expected = example("search-inquiry.json");
    expected["retrieved_at"] = serde_json::json!("2026-11-18T05:21:00Z");
    expected["diagnostics"]["elapsed_ms"] = serde_json::json!(0);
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
    // 예시는 diagnostics를 줄여 둔다. 요청 수는 이 명령이 보내는 수이고 시계가 서 있어 소요 시간은 0이다.
    expected["diagnostics"] =
        serde_json::json!({"requests": 1, "retries": 0, "cache": "miss", "elapsed_ms": 0});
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
fn precedent_search_sends_every_filter_option_to_the_source() {
    let run = run_with(
        &[
            "precedent",
            "search",
            "부당행위계산부인",
            "--type",
            "tribunal",
            "--exclude",
            "증여",
            "--tax",
            "법인세",
            "--date-field",
            "registered",
            "--from",
            "2025-01-01",
            "--sort",
            "registered-asc",
        ],
        vec![json_response(&sample(
            "source-samples/search-tribunal.response.json",
        ))],
    );
    success(&run);
    let sent = param_data(&run.requests.borrow()[0]);
    assert_eq!(sent["collectionName"], "precedent,precedent_gr");
    assert_eq!(sent["dcmClCdCtl"], serde_json::json!(["001_08"]));
    assert_eq!(sent["exclVcbCtl"], serde_json::json!(["증여"]));
    assert_eq!(sent["ntstTlawClCdList"], serde_json::json!(["303"]));
    assert_eq!(sent["schDtBase"], "FRS_RGT_DTM");
    assert_eq!(sent["bltnStrtDt"], "20250101");
    assert_eq!(sent["sortField"], "FRS_RGT_DTM/ASC");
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
            "max_chars": 20000, "offset": 0, "related_offset": 0, "related_limit": 20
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
            "title": "거소신고증을 발급받은 상속인이 비거주자에 대한 상속세 신고기한 특례를 적용받을 수 있는지 여부",
            "produced_date": {"value": "2026-10-29", "raw": "20261029"},
            "producing_org": {"code": "01", "name": "국세청"}
        }])
    );
    assert_eq!(
        error["suggested_commands"],
        serde_json::json!([format!("taxsift-ingest precedent get --id {DETAIL_ID}")])
    );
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
fn get_related_limit_out_of_range_is_invalid_argument_before_any_request() {
    for limit in ["0", "1001"] {
        let run = run_offline(&["ruling", "get", "--id", DETAIL_ID, "--related-limit", limit]);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2);
        assert_eq!(error["code"], "invalid_argument");
        assert_eq!(error["details"]["argument"], "--related-limit");
        assert_eq!(error["details"]["value"], limit);
        assert_eq!(error["details"]["min"], 1);
        assert_eq!(error["details"]["max"], 1000);
    }
}

#[test]
fn ruling_get_related_page_is_echoed_and_selects_the_items() {
    // 질의회신 표본의 관련 문서 1건을 세 번 되풀이해 3건으로 만든다.
    let mut body: serde_json::Value = serde_json::from_str(&detail_body("02")).unwrap();
    let rows = &mut body["data"]["ASIQTB002PR01"]["trilPsagList"];
    let row = rows[0].clone();
    *rows = serde_json::json!([row, row, row]);
    let run = run_with(
        &[
            "ruling",
            "get",
            "--id",
            DETAIL_ID,
            "--related-offset",
            "1",
            "--related-limit",
            "1",
        ],
        vec![json_response(&body.to_string())],
    );
    let value = success(&run);
    assert_eq!(value["request"]["related_offset"], 1);
    assert_eq!(value["request"]["related_limit"], 1);
    let related = &value["document"]["related_documents"];
    assert_eq!(related["total"], 3);
    assert_eq!(related["offset"], 1);
    assert_eq!(related["returned"], 1);
    assert_eq!(related["truncated"], true);
    assert_eq!(related["next_offset"], 2);
    assert_eq!(related["items"].as_array().unwrap().len(), 1);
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
        retry_after: None,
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
    // 503은 세 번까지 다시 시도하고, 그래도 안 되면 마지막 응답을 상태 오류로 알린다.
    let run = run_with(
        &SEARCH,
        vec![
            raw_response(503, "text/html", ""),
            raw_response(503, "text/html", ""),
            raw_response(503, "text/html", ""),
        ],
    );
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
        // timeout·connect는 세 번까지 시도하고 tls는 다시 시도하지 않는다.
        let attempts = if reason == "tls" { 1 } else { 3 };
        let run = run_with(
            &SEARCH,
            (0..attempts).map(|_| Err(failure_kind.clone())).collect(),
        );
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
         페이지 1 (이번 2건, 전체 6636건, 다음 페이지 2)\n\
         출처: 국세청 국세법령정보시스템\n"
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
        "페이지 1 (이번 0건, 전체 0건, 다음 페이지 없음)\n출처: 국세청 국세법령정보시스템\n"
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
        format!(
            "{expected_head}{body}\n(본문이 잘렸다. 이어 읽기: --offset 5)\n출처: 국세청 국세법령정보시스템\n"
        )
    );
}

#[test]
fn text_error_goes_to_stderr_as_code_message_and_hint_with_same_exit_code() {
    let run = text_run(
        &[
            "precedent",
            "search",
            "부당행위계산부인",
            "--type",
            "tribunal",
            "--limit",
            "500",
        ],
        vec![],
    );
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(run.outcome.stdout, "");
    let lines: Vec<&str> = run.outcome.stderr.lines().collect();
    assert_eq!(lines.len(), 2, "{}", run.outcome.stderr);
    assert!(
        lines[0].starts_with("오류(invalid_argument): "),
        "{}",
        lines[0]
    );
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
fn capabilities_matches_the_contract_example() {
    let run = run_offline(&["capabilities"]);
    let value = success(&run);
    let mut expected = example("capabilities.json");
    expected["cli_version"] = serde_json::json!(env!("CARGO_PKG_VERSION"));
    // 빌드 커밋은 빌드마다 다르다. 실제 값은 process.rs가 git과 대조한다.
    expected["build"] = value["build"].clone();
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
fn filter_options_with_dates_out_of_order_suggest_no_command() {
    let run = run_offline(&[
        "ruling",
        "search",
        "상속주택",
        "--type",
        "inquiry",
        "--tax",
        "양도소득세",
        "--from",
        "2025-12-31",
        "--to",
        "2025-01-01",
    ]);
    let error = failure(&run);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--from");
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
            "ruling", "search", "--type", "inquiry", "--limit", "500", "--", "-상속",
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

// ---------- law: 검색·전문·조문 ----------

const T0: &str = "2026-11-18T05:21:00Z";

type Responses =
    Vec<Result<taxsift_ingest_core::http::Response, taxsift_ingest_core::http::TransportError>>;

fn law_search_body() -> String {
    sample("law-samples/search-law.response.json")
}

/// 현행 조회: 전문 응답 뒤에 법령일련번호를 찾는 현행 시행본 목록(`LID`)이 이어진다.
fn current_law_responses() -> Responses {
    vec![
        json_response(&sample("law-samples/get-eflaw-id.response.json")),
        json_response(&law_fixture("eflaw-lid-001561.json")),
    ]
}

/// 기준일 조회: 시행본 목록(`LID`) → 선택한 시행본 응답. 현행 전문은 읽지 않는다(#69).
fn as_of_law_responses(selected: &str) -> Responses {
    vec![
        json_response(&law_fixture("eflaw-lid-001561.json")),
        json_response(selected),
    ]
}

fn law_param(request: &taxsift_ingest_core::http::Request, key: &str) -> Option<String> {
    request
        .query
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.clone())
}

fn law_search_args() -> [&'static str; 3] {
    ["law", "search", "상속세 및 증여세법"]
}

#[test]
fn law_search_success_matches_the_contract_example() {
    let run = run_law(&law_search_args(), vec![json_response(&law_search_body())]);
    let value = success(&run);
    let mut expected = example("law-search.json");
    expected["retrieved_at"] = serde_json::json!(T0);
    // 예시는 diagnostics를 줄여 둔다. 요청 수는 이 명령이 보내는 수이고 시계가 서 있어 소요 시간은 0이다.
    // 법령은 캐시하지 않으므로 `cache`는 `none`이다.
    expected["diagnostics"] =
        serde_json::json!({"requests": 1, "retries": 0, "cache": "none", "elapsed_ms": 0});
    assert_eq!(value, expected);
    assert_eq!(run.oc_calls.get(), 1);
}

#[test]
fn law_search_request_carries_query_page_limit_and_oc_only_in_the_query() {
    let run = run_law(
        &[
            "law",
            "search",
            "상속세 및 증여세법",
            "--page",
            "2",
            "--limit",
            "30",
        ],
        vec![json_response(&law_search_body())],
    );
    let value = success(&run);
    assert_eq!(
        value["request"],
        serde_json::json!({"query": "상속세 및 증여세법", "page": 2, "limit": 30})
    );
    let requests = run.law_requests.borrow();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url, "https://www.law.go.kr/DRF/lawSearch.do");
    assert_eq!(law_param(&requests[0], "target").as_deref(), Some("law"));
    assert_eq!(
        law_param(&requests[0], "query").as_deref(),
        Some("상속세 및 증여세법")
    );
    assert_eq!(law_param(&requests[0], "display").as_deref(), Some("30"));
    assert_eq!(law_param(&requests[0], "page").as_deref(), Some("2"));
    assert_eq!(law_param(&requests[0], "OC").as_deref(), Some(SENTINEL_OC));
    assert!(!requests[0].url.contains(SENTINEL_OC));
    assert!(run.requests.borrow().is_empty(), "국세 전송을 쓰면 안 된다");
}

#[test]
fn law_search_without_results_prints_empty_items() {
    let run = run_law(
        &["law", "search", "zqxjv존재하지않는법령"],
        vec![json_response(&sample(
            "law-samples/search-law-empty.response.json",
        ))],
    );
    let value = success(&run);
    assert_eq!(value["kind"], "law_search_result");
    assert_eq!(value["items"], serde_json::json!([]));
    assert_eq!(value["pagination"]["total"], 0);
    assert_eq!(value["pagination"]["has_more"], false);
    assert_eq!(value["attribution"], "법제처 국가법령정보센터");
}

#[test]
fn law_search_query_is_trimmed_in_request_and_output() {
    let run = run_law(
        &["law", "search", "  상속세  "],
        vec![json_response(&law_search_body())],
    );
    let value = success(&run);
    assert_eq!(value["request"]["query"], "상속세");
    let requests = run.law_requests.borrow();
    assert_eq!(law_param(&requests[0], "query").as_deref(), Some("상속세"));
}

#[test]
fn law_search_argument_errors_come_before_the_key_lookup_and_any_request() {
    // 인증키가 없는 환경에서도 인자 오류가 먼저 나와야 에이전트가 키 없이 인자를 고칠 수 있다.
    let cases: [(&[&str], &str); 4] = [
        (&["law", "search", "   "], "<QUERY>"),
        (&["law", "search", "상속세", "--limit", "101"], "--limit"),
        (&["law", "search", "상속세", "--limit", "0"], "--limit"),
        (&["law", "search", "상속세", "--page", "1001"], "--page"),
    ];
    for (args, argument) in cases {
        let run = run_law_without_oc(args, vec![]);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2, "{args:?}");
        assert_eq!(error["code"], "invalid_argument", "{args:?}");
        assert_eq!(error["details"]["argument"], argument, "{args:?}");
        assert_eq!(run.oc_calls.get(), 0, "{args:?}: 키를 읽으면 안 된다");
        assert!(run.law_requests.borrow().is_empty());
    }
}

#[test]
fn law_search_limit_range_is_one_to_one_hundred() {
    let run = run_law_without_oc(&["law", "search", "상속세", "--limit", "101"], vec![]);
    let error = failure(&run);
    assert_eq!(error["details"]["min"], 1);
    assert_eq!(error["details"]["max"], 100);
    assert!(error["hint"].as_str().unwrap().contains("100"), "{error}");
}

#[test]
fn law_command_without_key_is_config_missing_exit_three_before_any_request() {
    let cases: [&[&str]; 3] = [
        &["law", "search", "상속세"],
        &["law", "get", "--law-id", "001561"],
        &["law", "article", "--law-id", "001561", "--article", "18"],
    ];
    for args in cases {
        let run = run_law_without_oc(args, vec![]);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 3, "{args:?}");
        assert_eq!(error["code"], "config_missing", "{args:?}");
        assert_eq!(error["retryable"], false);
        assert!(
            error["details"]["sources_checked"]
                .as_array()
                .is_some_and(|s| s.len() >= 2),
            "{error}"
        );
        assert!(run.law_requests.borrow().is_empty(), "{args:?}");
        assert_eq!(run.oc_calls.get(), 1, "{args:?}");
    }
}

#[test]
fn ruling_commands_never_read_the_law_key() {
    let search = run_with(
        &["ruling", "search", "상속주택", "--type", "inquiry"],
        vec![json_response(&inquiry_page1())],
    );
    success(&search);
    assert_eq!(search.oc_calls.get(), 0);
    let get = run_with(
        &["ruling", "get", "--id", DETAIL_ID],
        vec![json_response(&detail_body("02"))],
    );
    success(&get);
    assert_eq!(get.oc_calls.get(), 0);
    let invalid = run_offline(&["ruling", "get", "--id", "abc"]);
    assert_eq!(invalid.oc_calls.get(), 0);
}

#[test]
fn law_get_success_matches_the_contract_example() {
    let run = run_law(
        &["law", "get", "--law-id", "001561", "--max-chars", "300"],
        current_law_responses(),
    );
    let mut value = success(&run);
    let mut expected = example("law-document-truncated.json");
    expected["retrieved_at"] = serde_json::json!(T0);
    // 예시는 diagnostics를 줄여 둔다. 요청 수는 이 명령이 보내는 수이고, 둘째 요청 앞의 간격 대기(2초)가 소요 시간이다.
    expected["diagnostics"] =
        serde_json::json!({"requests": 2, "retries": 0, "cache": "none", "elapsed_ms": 2000});
    // 예시의 본문 길이는 실제 법령 전체(18만 자) 기준이라 표본(조문 4건)과 다르다. 본문 칸은 따로 확인한다.
    let full_text = value["full_text"].take();
    let example_text = expected["full_text"].take();
    assert_eq!(value, expected);
    assert_eq!(full_text["status"], "provided");
    assert_eq!(full_text["format"], "text");
    assert_eq!(full_text["offset"], 0);
    let text = full_text["text"].as_str().unwrap();
    assert_eq!(text.chars().count(), full_text["returned_chars"]);
    assert!(
        example_text["text"]
            .as_str()
            .unwrap()
            .starts_with(text.chars().take(50).collect::<String>().as_str())
    );
}

#[test]
fn law_get_slices_the_body_by_max_chars_and_offset_and_echoes_them() {
    let full = {
        let run = run_law(
            &["law", "get", "--law-id", "001561"],
            current_law_responses(),
        );
        let value = success(&run);
        assert_eq!(
            value["request"],
            serde_json::json!({"law_id": "001561", "as_of": null, "max_chars": 20000, "offset": 0, "include": []})
        );
        value["full_text"]["text"].as_str().unwrap().to_string()
    };
    let total = full.chars().count();
    let run = run_law(
        &[
            "law",
            "get",
            "--law-id",
            "001561",
            "--max-chars",
            "40",
            "--offset",
            "10",
        ],
        current_law_responses(),
    );
    let value = success(&run);
    let part: String = full.chars().skip(10).take(40).collect();
    assert_eq!(value["full_text"]["text"], part.as_str());
    assert_eq!(value["full_text"]["offset"], 10);
    assert_eq!(value["full_text"]["returned_chars"], 40);
    assert_eq!(value["full_text"]["total_chars"], total);
    assert_eq!(value["full_text"]["truncated"], true);
    assert_eq!(value["full_text"]["next_offset"], 50);
    assert_eq!(value["request"]["max_chars"], 40);
    assert_eq!(value["request"]["offset"], 10);
}

#[test]
fn law_get_current_requests_eflaw_by_id_with_the_key_as_query_only() {
    let run = run_law(
        &["law", "get", "--law-id", "001561"],
        current_law_responses(),
    );
    success(&run);
    let requests = run.law_requests.borrow();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].url, "https://www.law.go.kr/DRF/lawService.do");
    assert_eq!(law_param(&requests[0], "target").as_deref(), Some("eflaw"));
    assert_eq!(law_param(&requests[0], "ID").as_deref(), Some("001561"));
    for request in requests.iter() {
        assert_eq!(law_param(request, "OC").as_deref(), Some(SENTINEL_OC));
        assert!(!request.url.contains(SENTINEL_OC));
    }
}

#[test]
fn law_get_as_of_selects_the_version_and_echoes_the_date() {
    let run = run_law(
        &["law", "get", "--law-id", "001561", "--as-of", "2023-06-01"],
        as_of_law_responses(&sample("law-samples/get-eflaw-mst-efyd.response.json")),
    );
    let value = success(&run);
    assert_eq!(value["request"]["as_of"], "2023-06-01");
    assert_eq!(value["law"]["law_serial_no"], "247439");
    let requests = run.law_requests.borrow();
    let last = requests.last().unwrap();
    assert_eq!(law_param(last, "MST").as_deref(), Some("247439"));
    assert_eq!(law_param(last, "efYd").as_deref(), Some("20230101"));
}

fn extras_sample() -> String {
    sample("law-samples/get-eflaw-id-extras.response.json")
}

/// 부칙·개정문·제개정이유가 든 현행 전문(`get-eflaw-id-extras`)과 시행본 목록.
fn extras_law_responses(body: &str) -> Responses {
    vec![
        json_response(body),
        json_response(&law_fixture("eflaw-lid-001561.json")),
    ]
}

const ALL_INCLUDE_VALUES: [&str; 3] = [
    "supplementary-provisions",
    "amendment-text",
    "revision-reason",
];

#[test]
fn law_get_include_returns_whole_requested_parts_deduplicated_in_a_fixed_order() {
    let run = run_law(
        &[
            "law",
            "get",
            "--law-id",
            "001561",
            "--max-chars",
            "20",
            "--include",
            "revision-reason",
            "--include",
            "supplementary-provisions",
            "--include",
            "revision-reason",
        ],
        extras_law_responses(&extras_sample()),
    );
    let value = success(&run);
    assert_eq!(value["schema_version"], "1.15");
    assert_eq!(
        value["request"]["include"],
        serde_json::json!(["supplementary-provisions", "revision-reason"])
    );
    let provisions = &value["supplementary_provisions"];
    assert_eq!(provisions["status"], "provided");
    assert_eq!(provisions["items"].as_array().unwrap().len(), 3);
    assert_eq!(provisions["items"][0]["key"], "1996123005193");
    assert_eq!(
        provisions["items"][0]["promulgation_date"],
        serde_json::json!({"raw": "19961230", "value": "1996-12-30"})
    );
    assert_eq!(provisions["items"][0]["promulgation_no"], "05193");
    // --max-chars는 본문에만 걸린다. 요청한 항목은 자르지 않는다.
    assert_eq!(value["full_text"]["returned_chars"], 20);
    let first = provisions["items"][0]["text"].as_str().unwrap();
    assert_eq!(first.lines().count(), 37);
    assert_eq!(value["amendment_text"], serde_json::Value::Null);
    assert_eq!(value["revision_reason"]["status"], "provided");
    assert!(
        value["revision_reason"]["text"]
            .as_str()
            .unwrap()
            .starts_with("[일부개정]\n◇ 개정이유\n"),
        "{}",
        value["revision_reason"]
    );
    // 같은 전문 응답에서 꺼내므로 요청이 늘지 않는다.
    assert_eq!(run.law_requests.borrow().len(), 2);
}

#[test]
fn law_get_include_matches_the_contract_example() {
    let mut args = vec!["law", "get", "--law-id", "001561", "--max-chars", "300"];
    for value in ALL_INCLUDE_VALUES {
        args.extend(["--include", value]);
    }
    let mut value = success(&run_law(&args, extras_law_responses(&extras_sample())));
    let mut expected = example("law-document-extras.json");
    // 예시는 실측 출력에서 부칙을 표본과 같은 3건만 남겼다. 시각·진단과 본문 길이는 실행마다 다르다.
    for key in ["retrieved_at", "diagnostics", "full_text"] {
        value[key].take();
        expected[key].take();
    }
    assert_eq!(value, expected);
}

#[test]
fn law_get_without_include_echoes_an_empty_list_and_null_parts() {
    let run = run_law(
        &["law", "get", "--law-id", "001561"],
        extras_law_responses(&extras_sample()),
    );
    let value = success(&run);
    assert_eq!(value["request"]["include"], serde_json::json!([]));
    for key in [
        "supplementary_provisions",
        "amendment_text",
        "revision_reason",
    ] {
        assert!(value.as_object().unwrap().contains_key(key), "{key}");
        assert_eq!(value[key], serde_json::Value::Null, "{key}");
    }
}

#[test]
fn law_get_unknown_include_value_is_invalid_argument_listing_allowed_values() {
    let run = run_offline(&["law", "get", "--law-id", "001561", "--include", "appendix"]);
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--include");
    assert_eq!(error["details"]["value"], "appendix");
    assert_eq!(
        error["details"]["allowed_values"],
        serde_json::json!(ALL_INCLUDE_VALUES)
    );
}

#[test]
fn law_get_padded_law_id_suggestion_keeps_the_include_values() {
    let args = [
        "law",
        "get",
        "--law-id",
        "1561",
        "--include",
        "revision-reason",
        "--include",
        "amendment-text",
    ];
    let error = failure(&run_law_without_oc(&args, vec![]));
    assert_eq!(
        error["suggested_commands"],
        serde_json::json!([
            "taxsift-ingest law get --law-id 001561 --include amendment-text --include revision-reason"
        ])
    );
    let run = run_suggested(&error, extras_law_responses(&extras_sample()));
    let value = success(&run);
    assert_eq!(
        value["request"]["include"],
        serde_json::json!(["amendment-text", "revision-reason"])
    );
}

#[test]
fn text_law_get_prints_requested_parts_after_the_body() {
    let mut body: serde_json::Value = serde_json::from_str(&extras_sample()).unwrap();
    body["법령"].as_object_mut().unwrap().remove("개정문");
    let body = body.to_string();
    let mut args = vec!["law", "get", "--law-id", "001561", "--max-chars", "20"];
    for value in ALL_INCLUDE_VALUES {
        args.extend(["--include", value]);
    }
    let json_value = success(&run_law(&args, extras_law_responses(&body)));
    assert_eq!(
        json_value["amendment_text"],
        serde_json::json!({"status": "not_provided", "text": null})
    );
    let text = |pointer: &str| {
        json_value
            .pointer(pointer)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_else(|| panic!("{pointer}"))
            .to_string()
    };
    let head = format!(
        "법령명: {}\n구분: {}\n시행일자: {}\n법령ID: 001561\n\n",
        text("/law/name"),
        text("/law/law_kind"),
        text("/law/effective_date/value")
    );
    let provisions: Vec<String> = (0..3)
        .map(|i| text(&format!("/supplementary_provisions/items/{i}/text")))
        .collect();
    args.extend(["--format", "text"]);
    let run = run_law(&args, extras_law_responses(&body));
    assert_eq!(run.outcome.exit_code, 0);
    assert_eq!(run.outcome.stderr, "");
    assert_eq!(
        run.outcome.stdout,
        format!(
            "{head}{}\n(본문이 잘렸다. 이어 읽기: --offset 20)\n\
             \n[부칙 3건]\n{}\n\n{}\n\n{}\n\
             \n[개정문] 원천이 주지 않았다\n\
             \n[제개정이유]\n{}\n\
             출처: 법제처 국가법령정보센터\n",
            text("/full_text/text"),
            provisions[0],
            provisions[1],
            provisions[2],
            text("/revision_reason/text")
        )
    );
}

#[test]
fn capabilities_lists_the_law_get_include_values_and_its_repeat_rule() {
    let caps = success(&run_offline(&["capabilities"]));
    let get = caps["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "law get")
        .unwrap();
    let include = get["arguments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "--include")
        .unwrap_or_else(|| panic!("{get}"));
    assert_eq!(include["kind"], "option");
    assert_eq!(include["value_type"], "enum");
    assert_eq!(include["required"], false);
    assert_eq!(include["default"], serde_json::Value::Null);
    assert_eq!(include["values"], serde_json::json!(ALL_INCLUDE_VALUES));
    assert!(
        get["constraints"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c.as_str().unwrap().starts_with("--include is repeatable")),
        "{get}"
    );
}

#[test]
fn law_get_offset_beyond_body_is_invalid_argument_after_the_response() {
    let run = run_law(
        &["law", "get", "--law-id", "001561", "--offset", "999999"],
        current_law_responses(),
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--offset");
    assert!(error["hint"].as_str().unwrap().contains('자'), "{error}");
}

#[test]
fn law_get_argument_errors_come_before_the_key_lookup() {
    let cases: [(&[&str], &str); 5] = [
        (&["law", "get", "--law-id", "ABC123"], "--law-id"),
        (&["law", "get", "--law-id", "0015610"], "--law-id"),
        (
            &["law", "get", "--law-id", "001561", "--as-of", "2023-02-30"],
            "--as-of",
        ),
        (
            &["law", "get", "--law-id", "001561", "--as-of", "20230601"],
            "--as-of",
        ),
        (
            &["law", "get", "--law-id", "001561", "--max-chars", "0"],
            "--max-chars",
        ),
    ];
    for (args, argument) in cases {
        let run = run_law_without_oc(args, vec![]);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2, "{args:?}");
        assert_eq!(error["code"], "invalid_argument", "{args:?}");
        assert_eq!(error["details"]["argument"], argument, "{args:?}");
        assert_eq!(run.oc_calls.get(), 0, "{args:?}");
    }
}

#[test]
fn law_id_without_leading_zeros_is_rejected_with_the_padded_value_in_hint() {
    let run = run_law_without_oc(&["law", "get", "--law-id", "1561"], vec![]);
    let error = failure(&run);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--law-id");
    assert_eq!(error["details"]["value"], "1561");
    assert!(
        error["hint"].as_str().unwrap().contains("001561"),
        "{error}"
    );
    assert!(
        error["message"].as_str().unwrap().contains("001561"),
        "{error}"
    );
}

#[test]
fn missing_law_id_or_article_is_invalid_argument_naming_the_option() {
    let run = run_offline(&["law", "get"]);
    let error = failure(&run);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--law-id");
    let run = run_offline(&["law", "article", "--law-id", "001561"]);
    let error = failure(&run);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--article");
    assert_eq!(run.oc_calls.get(), 0);
}

#[test]
fn law_article_success_matches_the_contract_example() {
    let run = run_law(
        &["law", "article", "--law-id", "001561", "--article", "제1조"],
        current_law_responses(),
    );
    let value = success(&run);
    let mut expected = example("law-article.json");
    expected["retrieved_at"] = serde_json::json!(T0);
    // 예시는 diagnostics를 줄여 둔다. 요청 수는 이 명령이 보내는 수이고, 둘째 요청 앞의 간격 대기(2초)가 소요 시간이다.
    expected["diagnostics"] =
        serde_json::json!({"requests": 2, "retries": 0, "cache": "none", "elapsed_ms": 2000});
    assert_eq!(value, expected);
}

#[test]
fn law_article_accepts_the_four_forms_and_echoes_the_input() {
    for input in ["1", "제1조"] {
        let run = run_law(
            &["law", "article", "--law-id", "001561", "--article", input],
            current_law_responses(),
        );
        let value = success(&run);
        assert_eq!(value["request"]["article"], input);
        assert_eq!(value["article"]["label"], "제1조");
        assert_eq!(value["article"]["jo"], "000100");
    }
}

#[test]
fn law_article_as_of_requests_the_selected_version_with_jo() {
    let run = run_law(
        &[
            "law",
            "article",
            "--law-id",
            "001561",
            "--article",
            "제18조의2",
            "--as-of",
            "2023-06-01",
        ],
        as_of_law_responses(&sample(
            "law-samples/article-eflaw-mst-efyd-jo.response.json",
        )),
    );
    let value = success(&run);
    assert_eq!(
        value["request"],
        serde_json::json!({"law_id": "001561", "article": "제18조의2", "as_of": "2023-06-01"})
    );
    assert_eq!(value["article"]["jo"], "001802");
    assert_eq!(value["article"]["branch"], 2);
    assert_eq!(value["law"]["law_serial_no"], "247439");
    let requests = run.law_requests.borrow();
    let last = requests.last().unwrap();
    assert_eq!(law_param(last, "JO").as_deref(), Some("001802"));
    assert_eq!(law_param(last, "MST").as_deref(), Some("247439"));
}

#[test]
fn law_article_text_is_not_truncated() {
    let run = run_law(
        &[
            "law",
            "article",
            "--law-id",
            "001561",
            "--article",
            "18의2",
            "--as-of",
            "2023-06-01",
        ],
        as_of_law_responses(&sample(
            "law-samples/article-eflaw-mst-efyd-jo.response.json",
        )),
    );
    let value = success(&run);
    assert!(value["article"]["text"].as_str().unwrap().chars().count() > 2000);
}

#[test]
fn law_article_argument_errors_come_before_the_key_lookup() {
    let cases: [(&str, &str); 5] = [
        ("18-2", "--article"),
        ("제18조제1항", "--article"),
        ("제18조 의2", "--article"),
        ("0", "--article"),
        ("", "--article"),
    ];
    for (article, argument) in cases {
        let run = run_law_without_oc(
            &["law", "article", "--law-id", "001561", "--article", article],
            vec![],
        );
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2, "{article}");
        assert_eq!(error["code"], "invalid_argument", "{article}");
        assert_eq!(error["details"]["argument"], argument, "{article}");
        assert_eq!(run.oc_calls.get(), 0, "{article}");
        assert!(
            error["hint"].as_str().unwrap().contains("제18조의2"),
            "허용 형식을 알려야 한다: {error}"
        );
    }
}

#[test]
fn law_article_bad_law_id_or_date_is_invalid_before_the_key_lookup() {
    let run = run_law_without_oc(
        &["law", "article", "--law-id", "1561", "--article", "18"],
        vec![],
    );
    let error = failure(&run);
    assert_eq!(error["details"]["argument"], "--law-id");
    assert!(error["hint"].as_str().unwrap().contains("001561"));
    let run = run_law_without_oc(
        &[
            "law",
            "article",
            "--law-id",
            "001561",
            "--article",
            "18",
            "--as-of",
            "1899-12-31",
        ],
        vec![],
    );
    assert_eq!(failure(&run)["details"]["argument"], "--as-of");
    assert_eq!(run.oc_calls.get(), 0);
}

#[test]
fn missing_law_is_not_found_law_with_exit_four() {
    let run = run_law(
        &["law", "get", "--law-id", "999999"],
        vec![json_response(&sample(
            "law-samples/get-law-missing-id.response.json",
        ))],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 4);
    assert_eq!(error["code"], "not_found");
    assert_eq!(
        error["details"],
        serde_json::json!({"target": "law", "law_id": "999999"})
    );
}

#[test]
fn missing_article_is_not_found_article_with_exit_four() {
    let run = run_law(
        &["law", "article", "--law-id", "001561", "--article", "999"],
        current_law_responses(),
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 4);
    assert_eq!(
        error["details"],
        serde_json::json!({"target": "article", "law_id": "001561", "article": "999"})
    );
}

#[test]
fn as_of_before_the_first_version_is_not_found_version() {
    let run = run_law(
        &["law", "get", "--law-id", "001561", "--as-of", "2000-01-01"],
        vec![json_response(&law_fixture("eflaw-lid-001561.json"))],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 4);
    assert_eq!(
        error["details"],
        serde_json::json!({"target": "version", "law_id": "001561", "as_of": "2000-01-01"})
    );
}

#[test]
fn law_auth_failure_is_source_auth_exit_six_without_leaking_the_key() {
    let run = run_law(
        &law_search_args(),
        vec![json_response(&sample(
            "law-samples/error-auth-failed.response.json",
        ))],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 6);
    assert_eq!(error["code"], "source_auth");
    assert_eq!(error["retryable"], false);
    assert_eq!(error["details"]["source"], "law.go.kr");
    assert_eq!(
        error["details"]["source_result"],
        "사용자 정보 검증에 실패하였습니다."
    );
    for text in [&run.outcome.stdout, &run.outcome.stderr] {
        assert!(!text.contains(SENTINEL_OC), "인증키가 출력에 있다: {text}");
    }
}

#[test]
fn law_auth_failure_that_echoes_the_key_is_blanked_and_never_printed() {
    let body = serde_json::json!({
        "result": format!("사용자 정보 검증에 실패하였습니다. OC={SENTINEL_OC}"),
        "msg": format!("등록해 주세요 {SENTINEL_OC}"),
    })
    .to_string();
    let run = run_law(&law_search_args(), vec![json_response(&body)]);
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 6);
    assert_eq!(error["code"], "source_auth");
    assert_eq!(error["details"]["source_result"], "");
    assert!(error["details"]["source_message"].is_null());
    for text in [&run.outcome.stdout, &run.outcome.stderr] {
        assert!(!text.contains(SENTINEL_OC), "인증키가 출력에 있다: {text}");
    }
}

#[test]
fn law_html_response_is_source_format_not_json_exit_seven() {
    let run = run_law(
        &law_search_args(),
        vec![raw_response(
            200,
            "text/html",
            &sample("law-samples/error-html-page.response.html"),
        )],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 7);
    assert_eq!(error["code"], "source_format");
    assert_eq!(error["retryable"], true);
    assert_eq!(error["details"]["source"], "law.go.kr");
    assert_eq!(error["details"]["reason"], "not_json");
}

#[test]
fn law_transport_failure_is_network_exit_eight_naming_law_go_kr() {
    let run = run_law(
        &law_search_args(),
        // 일시적 실패는 세 번까지 시도한다.
        vec![
            Err(taxsift_ingest_core::http::TransportError::Timeout),
            Err(taxsift_ingest_core::http::TransportError::Timeout),
            Err(taxsift_ingest_core::http::TransportError::Timeout),
        ],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 8);
    assert_eq!(error["code"], "network");
    assert_eq!(error["details"]["source"], "law.go.kr");
    assert_eq!(error["details"]["reason"], "timeout");
}

#[test]
fn source_echoing_the_key_is_rejected_and_never_printed() {
    // 원천이 응답 필드에 인증키를 되돌려 보내도 출력에 나오지 않는다(run_full이 모든 출력을 검사한다).
    let mut body: serde_json::Value = serde_json::from_str(&law_search_body()).unwrap();
    body["LawSearch"]["law"][0]["법령명한글"] = serde_json::json!(format!("상속세 {SENTINEL_OC}"));
    let run = run_law(&law_search_args(), vec![json_response(&body.to_string())]);
    let error = failure(&run);
    assert_eq!(error["code"], "source_format");
    assert_eq!(run.outcome.exit_code, 7);
}

#[test]
fn text_law_search_prints_one_line_per_law_and_page_info() {
    let run = run_law(
        &["law", "search", "상속세 및 증여세법", "--format", "text"],
        vec![json_response(&law_search_body())],
    );
    assert_eq!(run.outcome.exit_code, 0);
    assert_eq!(run.outcome.stderr, "");
    assert_eq!(
        run.outcome.stdout,
        "001561  상속세 및 증여세법  법률  시행 2026-01-02\n\
         003814  상속세 및 증여세법 시행령  대통령령  시행 2026-10-01\n\
         007388  상속세 및 증여세법 시행규칙  재정경제부령  시행 2026-03-20\n\
         페이지 1 (이번 3건, 전체 3건, 다음 페이지 없음)\n\
         출처: 법제처 국가법령정보센터\n"
    );
}

#[test]
fn text_law_get_prints_header_blank_line_body_and_continuation_hint() {
    let args = ["law", "get", "--law-id", "001561", "--max-chars", "20"];
    let json_run = run_law(&args, current_law_responses());
    let body = success(&json_run)["full_text"]["text"]
        .as_str()
        .unwrap()
        .to_string();
    let mut text_args = args.to_vec();
    text_args.extend(["--format", "text"]);
    let run = run_law(&text_args, current_law_responses());
    assert_eq!(run.outcome.exit_code, 0);
    assert_eq!(run.outcome.stderr, "");
    let head = "법령명: 상속세 및 증여세법\n\
        구분: 법률\n\
        시행일자: 2026-01-02\n\
        법령ID: 001561\n\n";
    assert_eq!(
        run.outcome.stdout,
        format!(
            "{head}{body}\n(본문이 잘렸다. 이어 읽기: --offset 20)\n출처: 법제처 국가법령정보센터\n"
        )
    );
}

#[test]
fn text_law_article_prints_label_title_and_the_whole_text() {
    let run = run_law(
        &[
            "law",
            "article",
            "--law-id",
            "001561",
            "--article",
            "제1조",
            "--format",
            "text",
        ],
        current_law_responses(),
    );
    assert_eq!(run.outcome.exit_code, 0);
    assert_eq!(run.outcome.stderr, "");
    let expected_text = example("law-article.json")["article"]["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        run.outcome.stdout,
        format!(
            "법령명: 상속세 및 증여세법\n\
             법령ID: 001561\n\
             조문: 제1조 목적\n\
             시행일자: 2026-01-02\n\n\
             {expected_text}\n\
             출처: 법제처 국가법령정보센터\n"
        )
    );
}

#[test]
fn text_law_output_escapes_terminal_control_characters_from_the_source() {
    let mut body: serde_json::Value = serde_json::from_str(&law_search_body()).unwrap();
    body["LawSearch"]["law"][0]["법령명한글"] = serde_json::json!("상속세\u{1b}[2J법");
    let run = run_law(
        &["law", "search", "상속세", "--format", "text"],
        vec![json_response(&body.to_string())],
    );
    assert_eq!(run.outcome.exit_code, 0);
    assert!(
        !run.outcome.stdout.contains('\u{1b}'),
        "{}",
        run.outcome.stdout
    );
    assert!(run.outcome.stdout.contains("\\u{1b}[2J"));
}

#[test]
fn law_errors_in_text_format_go_to_stderr_as_text() {
    let run = run_law_without_oc(&["law", "search", "상속세", "--format", "text"], vec![]);
    assert_eq!(run.outcome.stdout, "");
    assert_eq!(run.outcome.exit_code, 3);
    assert!(
        run.outcome.stderr.starts_with("오류(config_missing): "),
        "{}",
        run.outcome.stderr
    );
}

fn run_suggested(error: &serde_json::Value, responses: Responses) -> Run {
    let suggested = error["suggested_commands"].as_array().unwrap();
    assert_eq!(suggested.len(), 1, "{error}");
    let words = shell_words(suggested[0].as_str().unwrap());
    assert_eq!(words[0], "taxsift-ingest");
    let again: Vec<&str> = words[1..].iter().map(String::as_str).collect();
    run_law(&again, responses)
}

#[test]
fn law_search_clamped_command_parses_back_and_succeeds() {
    // 따옴표가 든 검색어와, 옵션처럼 보여 `--` 뒤에 둬야 하는 검색어.
    let cases: [&[&str]; 3] = [
        &["law", "search", "상속세 및 증여세법", "--limit", "500"],
        &["law", "search", "상속 주택's", "--page", "0"],
        &["law", "search", "--limit", "101", "--", "-상속"],
    ];
    for args in cases {
        let error = failure(&run_law_without_oc(args, vec![]));
        let run = run_suggested(&error, vec![json_response(&law_search_body())]);
        assert_eq!(run.outcome.exit_code, 0, "{args:?}: {}", run.outcome.stderr);
    }
}

#[test]
fn law_id_without_zeros_suggests_the_padded_command_that_runs() {
    let get = ["law", "get", "--law-id", "1561", "--max-chars", "300"];
    let error = failure(&run_law_without_oc(&get, vec![]));
    assert_eq!(
        error["suggested_commands"],
        serde_json::json!(["taxsift-ingest law get --law-id 001561 --max-chars 300"])
    );
    let run = run_suggested(&error, current_law_responses());
    assert_eq!(run.outcome.exit_code, 0, "{}", run.outcome.stderr);

    let article = [
        "law",
        "article",
        "--law-id",
        "1561",
        "--article",
        "제1조",
        "--as-of",
        "2026-06-01",
    ];
    let error = failure(&run_law_without_oc(&article, vec![]));
    assert_eq!(
        error["suggested_commands"],
        serde_json::json!([
            "taxsift-ingest law article --law-id 001561 --article 제1조 --as-of 2026-06-01"
        ])
    );
    let run = run_suggested(
        &error,
        as_of_law_responses(&sample(
            "law-samples/article-eflaw-mst-efyd-jo.response.json",
        )),
    );
    // 표본 시행본 목록에 따라 결과가 달라질 수 있어 명령이 해석되어 요청까지 갔는지만 본다.
    assert!(
        !run.law_requests.borrow().is_empty(),
        "{}",
        run.outcome.stderr
    );
}

#[test]
fn padded_law_id_suggestion_is_withheld_when_another_argument_is_invalid() {
    let error = failure(&run_law_without_oc(
        &["law", "get", "--law-id", "1561", "--as-of", "2023-02-30"],
        vec![],
    ));
    assert_eq!(error["details"]["argument"], "--law-id");
    assert_eq!(error["suggested_commands"], serde_json::json!([]));
}

#[test]
fn text_law_single_line_fields_keep_one_line_when_the_source_has_newlines() {
    // 원천 법령명의 줄바꿈·탭이 가짜 줄을 끼워 넣지 못하고 글자로 남는다. 본문의 줄바꿈은 그대로다.
    let mut body: serde_json::Value = serde_json::from_str(&law_search_body()).unwrap();
    body["LawSearch"]["law"][0]["법령명한글"] = serde_json::json!("상속세\n003814  가짜 법령\t끝");
    let run = run_law(
        &["law", "search", "상속세", "--format", "text"],
        vec![json_response(&body.to_string())],
    );
    assert_eq!(run.outcome.exit_code, 0);
    let first = run.outcome.stdout.lines().next().unwrap();
    assert!(
        first.starts_with("001561  상속세\\n003814  가짜 법령\\t끝  법률"),
        "{first}"
    );
    // 법령 3줄, 페이지 정보, 출처.
    assert_eq!(run.outcome.stdout.lines().count(), 5);

    let run = run_law(
        &[
            "law",
            "get",
            "--law-id",
            "001561",
            "--max-chars",
            "20",
            "--format",
            "text",
        ],
        current_law_responses(),
    );
    assert!(run.outcome.stdout.contains("\n\n"), "본문 앞 빈 줄");
}

#[test]
fn law_text_outputs_end_with_the_attribution_line() {
    // cli-spec 9절: 법령 출력에는 출처(법제처 국가법령정보센터)를 남긴다. text 형식도 같다.
    let cases: [(&[&str], Responses); 3] = [
        (
            &["law", "search", "상속세 및 증여세법", "--format", "text"],
            vec![json_response(&law_search_body())],
        ),
        (
            &[
                "law",
                "get",
                "--law-id",
                "001561",
                "--max-chars",
                "20",
                "--format",
                "text",
            ],
            current_law_responses(),
        ),
        (
            &[
                "law",
                "article",
                "--law-id",
                "001561",
                "--article",
                "제1조",
                "--format",
                "text",
            ],
            current_law_responses(),
        ),
    ];
    for (args, responses) in cases {
        let run = run_law(args, responses);
        assert_eq!(run.outcome.exit_code, 0, "{args:?}: {}", run.outcome.stderr);
        assert!(
            run.outcome
                .stdout
                .ends_with("출처: 법제처 국가법령정보센터\n"),
            "{args:?}: {:?}",
            run.outcome.stdout
        );
    }
}

#[test]
fn nts_json_outputs_carry_the_nts_attribution() {
    // #88: 국세 검색·상세 출력은 법령·의안처럼 최상위 attribution을 항상 담는다.
    let cases: [(&[&str], String); 4] = [
        (
            &[
                "ruling",
                "search",
                "상속주택",
                "--type",
                "inquiry",
                "--limit",
                "2",
            ],
            inquiry_page1(),
        ),
        (&["ruling", "get", "--id", DETAIL_ID], detail_body("02")),
        (
            &[
                "precedent",
                "search",
                "부당행위계산부인",
                "--type",
                "court",
                "--limit",
                "3",
            ],
            sample("source-samples/search-court.response.json"),
        ),
        (&["precedent", "get", "--id", DETAIL_ID], detail_body("08")),
    ];
    for (args, body) in cases {
        let run = run_with(args, vec![json_response(&body)]);
        let value = success(&run);
        assert_eq!(
            value["attribution"], "국세청 국세법령정보시스템",
            "{args:?}"
        );
        assert_eq!(value["schema_version"], "1.15", "{args:?}");
    }
}

// ---------- 검색 필터·정렬(#9) ----------

const ALL_TAX_LABELS: [&str; 15] = [
    "국세기본",
    "국세징수",
    "법인세",
    "종합소득세",
    "부가가치세",
    "양도소득세",
    "상속증여세",
    "조세특례",
    "국제조세",
    "종합부동산세",
    "원천세",
    "소비세",
    "주세",
    "교육세",
    "기타",
];

fn filtered_args<'a>() -> Vec<&'a str> {
    vec![
        "ruling",
        "search",
        "상속주택",
        "--type",
        "inquiry",
        "--exclude",
        " 증여 ",
        "--exclude",
        "양도",
        "--exclude",
        "증여",
        "--tax",
        "양도소득세",
        "--tax",
        "상속증여세",
        "--tax",
        "양도소득세",
        "--date-field",
        "registered",
        "--from",
        "2025-01-01",
        "--to",
        "2025-12-31",
        "--sort",
        "registered-asc",
    ]
}

#[test]
fn filters_reach_the_source_request_and_the_echoed_request() {
    let run = run_with(&filtered_args(), vec![json_response(&inquiry_page1())]);
    let value = success(&run);
    assert_eq!(
        value["request"],
        serde_json::json!({
            "group": "ruling", "type": "inquiry", "query": "상속주택",
            "page": 1, "limit": 10,
            "sort": "registered-asc",
            "from": "2025-01-01", "to": "2025-12-31",
            "exclude": ["증여", "양도"],
            "tax": ["양도소득세", "상속증여세"],
            "date_field": "registered",
        })
    );
    let requests = run.requests.borrow();
    let param = param_data(&requests[0]);
    assert_eq!(param["exclVcbCtl"], serde_json::json!(["증여", "양도"]));
    assert_eq!(param["ntstTlawClCdList"], serde_json::json!(["307", "308"]));
    assert_eq!(param["schDtBase"], "FRS_RGT_DTM");
    assert_eq!(param["sortField"], "FRS_RGT_DTM/ASC");
    assert_eq!(param["bltnStrtDt"], "20250101");
}

#[test]
fn search_without_filters_echoes_empty_filters_and_defaults() {
    let run = run_with(
        &["ruling", "search", "상속주택", "--type", "inquiry"],
        vec![json_response(&inquiry_page1())],
    );
    let value = success(&run);
    assert_eq!(value["request"]["exclude"], serde_json::json!([]));
    assert_eq!(value["request"]["tax"], serde_json::json!([]));
    assert_eq!(value["request"]["date_field"], "produced");
    assert_eq!(value["request"]["sort"], "produced-desc");
    let requests = run.requests.borrow();
    let param = param_data(&requests[0]);
    assert_eq!(param["schDtBase"], "DCM_RGT_DTM");
    assert_eq!(param["sortField"], "DCM_RGT_DTM/DESC");
    assert_eq!(param["exclVcbCtl"], serde_json::json!([]));
}

#[test]
fn every_sort_value_maps_to_its_source_sort_field() {
    for (value, field) in [
        ("produced-desc", "DCM_RGT_DTM/DESC"),
        ("produced-asc", "DCM_RGT_DTM/ASC"),
        ("registered-desc", "FRS_RGT_DTM/DESC"),
        ("registered-asc", "FRS_RGT_DTM/ASC"),
    ] {
        let run = run_with(
            &[
                "ruling",
                "search",
                "상속주택",
                "--type",
                "inquiry",
                "--sort",
                value,
            ],
            vec![json_response(&inquiry_page1())],
        );
        let output = success(&run);
        assert_eq!(output["request"]["sort"], value);
        assert_eq!(param_data(&run.requests.borrow()[0])["sortField"], field);
    }
}

#[test]
fn explicit_date_field_without_dates_is_invalid_argument_before_any_request() {
    for value in ["produced", "registered"] {
        let run = run_offline(&[
            "ruling",
            "search",
            "상속주택",
            "--type",
            "inquiry",
            "--date-field",
            value,
        ]);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2, "{value}");
        assert_eq!(error["code"], "invalid_argument", "{value}");
        assert_eq!(error["details"]["argument"], "--date-field");
        assert_eq!(error["details"]["value"], value);
        assert!(
            error["message"].as_str().unwrap().contains("--from"),
            "{error}"
        );
    }
}

#[test]
fn explicit_date_field_with_only_one_bound_is_accepted() {
    for bound in ["--from", "--to"] {
        let run = run_with(
            &[
                "ruling",
                "search",
                "상속주택",
                "--type",
                "inquiry",
                "--date-field",
                "registered",
                bound,
                "2025-06-30",
            ],
            vec![json_response(&inquiry_page1())],
        );
        assert_eq!(
            success(&run)["request"]["date_field"],
            "registered",
            "{bound}"
        );
    }
}

#[test]
fn unknown_tax_label_is_invalid_argument_listing_the_fifteen_labels() {
    for value in ["income", "양도", "양도소득세 "] {
        let run = run_offline(&[
            "ruling",
            "search",
            "상속주택",
            "--type",
            "inquiry",
            "--tax",
            value,
        ]);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2, "{value}");
        assert_eq!(error["code"], "invalid_argument", "{value}");
        assert_eq!(error["details"]["argument"], "--tax");
        assert_eq!(error["details"]["value"], value);
        assert_eq!(
            error["details"]["allowed_values"],
            serde_json::json!(ALL_TAX_LABELS),
            "{value}"
        );
    }
}

#[test]
fn every_tax_label_is_accepted_and_sent_as_its_code() {
    let codes = [
        "301", "302", "303", "305", "306", "307", "308", "309", "310", "311", "312", "313", "314",
        "315", "999",
    ];
    for (label, code) in ALL_TAX_LABELS.into_iter().zip(codes) {
        let run = run_with(
            &[
                "ruling",
                "search",
                "상속주택",
                "--type",
                "inquiry",
                "--tax",
                label,
            ],
            vec![json_response(&inquiry_page1())],
        );
        let output = success(&run);
        assert_eq!(output["request"]["tax"], serde_json::json!([label]));
        assert_eq!(
            param_data(&run.requests.borrow()[0])["ntstTlawClCdList"],
            serde_json::json!([code])
        );
    }
}

#[test]
fn invalid_exclude_words_are_invalid_argument_naming_the_range() {
    let too_long = "가".repeat(51);
    let eleven: Vec<String> = (0..11).map(|i| format!("제외{i}")).collect();
    let mut cases: Vec<(Vec<&str>, &str)> = vec![
        (vec!["--exclude", "   "], "1자 이상 50자 이하"),
        (vec!["--exclude", &too_long], "1자 이상 50자 이하"),
    ];
    let mut many = Vec::new();
    for word in &eleven {
        many.push("--exclude");
        many.push(word.as_str());
    }
    cases.push((many, "10개 이하"));
    for (extra, range) in cases {
        let mut args = vec!["ruling", "search", "상속주택", "--type", "inquiry"];
        args.extend(extra);
        let run = run_offline(&args);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2, "{range}");
        assert_eq!(error["code"], "invalid_argument", "{range}");
        assert_eq!(error["details"]["argument"], "--exclude");
        assert!(error["hint"].as_str().unwrap().contains(range), "{error}");
        // details의 범위: 글자 수 위반은 1~50, 개수 위반(`value`가 개수)은 1~10.
        let max = if range.contains("개") { 10 } else { 50 };
        assert_eq!(error["details"]["min"], 1, "{error}");
        assert_eq!(error["details"]["max"], max, "{error}");
    }
}

#[test]
fn ruling_search_has_no_planned_arguments_and_exposes_filter_limits() {
    let caps = success(&run_offline(&["capabilities"]));
    let commands = caps["commands"].as_array().unwrap();
    let find = |name: &str| commands.iter().find(|c| c["name"] == name).unwrap();
    let ruling = find("ruling search");
    let arg = |name: &str| {
        ruling["arguments"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["name"] == name)
            .unwrap_or_else(|| panic!("{name}"))
            .clone()
    };
    for a in ruling["arguments"].as_array().unwrap() {
        assert_eq!(a["status"], "supported", "{a}");
        assert_eq!(a["issue"], serde_json::Value::Null, "{a}");
    }
    assert_eq!(arg("--tax")["values"], serde_json::json!(ALL_TAX_LABELS));
    assert_eq!(arg("--tax")["value_type"], "enum");
    assert_eq!(arg("--exclude")["min"], 1);
    assert_eq!(arg("--exclude")["max"], 50);
    assert_eq!(
        arg("--sort")["values"],
        serde_json::json!([
            "produced-desc",
            "produced-asc",
            "registered-desc",
            "registered-asc"
        ])
    );
    // clap에는 기본값이 없지만(직접 줬는지 구별해야 한다) 안 주면 produced로 동작하므로 그렇게 알린다.
    assert_eq!(arg("--date-field")["default"], "produced");
    let constraints: Vec<&str> = ruling["constraints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap())
        .collect();
    for needle in ["--exclude", "--tax", "--date-field"] {
        assert!(
            constraints.iter().any(|c| c.contains(needle)),
            "{needle}: {constraints:?}"
        );
    }
    // precedent search도 같은 옵션을 갖고 모두 지원한다(#12).
    let precedent = find("precedent search");
    assert!(
        precedent["arguments"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["status"] == "supported" && a["issue"].is_null())
    );
    assert!(
        precedent["arguments"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["name"] == "--tax")
    );
}

#[test]
fn schema_version_is_one_point_twelve_in_every_output_kind() {
    let search = success(&run_with(
        &["ruling", "search", "상속주택", "--type", "inquiry"],
        vec![json_response(&inquiry_page1())],
    ));
    let caps = success(&run_offline(&["capabilities"]));
    let error = serde_json::from_str::<serde_json::Value>(
        &run_offline(&["ruling", "search", "상속주택"])
            .outcome
            .stderr,
    )
    .unwrap();
    for (kind, value) in [
        ("search", &search),
        ("capabilities", &caps),
        ("error", &error),
    ] {
        assert_eq!(value["schema_version"], "1.15", "{kind}");
    }
}

#[test]
fn suggested_command_keeps_every_non_default_filter_and_parses_back() {
    // 한국어 세목, 공백이 든 제외어, `-`로 시작하는 제외어, 작은따옴표가 든 제외어.
    let error = failure(&run_offline(&[
        "ruling",
        "search",
        "상속 주택",
        "--type",
        "inquiry",
        "--limit",
        "500",
        "--exclude",
        "증여 취득",
        "--exclude=-양도",
        "--exclude",
        "it's",
        "--tax",
        "양도소득세",
        "--tax",
        "상속증여세",
        "--date-field",
        "registered",
        "--from",
        "2025-01-01",
        "--to",
        "2025-12-31",
        "--sort",
        "registered-asc",
    ]));
    let suggested = error["suggested_commands"].as_array().unwrap();
    assert_eq!(suggested.len(), 1, "{error}");
    let command = suggested[0].as_str().unwrap();
    for needle in [
        "--exclude",
        "--tax 양도소득세",
        "--tax 상속증여세",
        "--date-field registered",
        "--sort registered-asc",
    ] {
        assert!(command.contains(needle), "{needle}: {command}");
    }
    let words = shell_words(command);
    assert_eq!(words[0], "taxsift-ingest");
    let again: Vec<&str> = words[1..].iter().map(String::as_str).collect();
    let run = run_with(&again, vec![json_response(&inquiry_page1())]);
    let output = success(&run);
    assert_eq!(
        output["request"],
        serde_json::json!({
            "group": "ruling", "type": "inquiry", "query": "상속 주택",
            "page": 1, "limit": 50,
            "sort": "registered-asc",
            "from": "2025-01-01", "to": "2025-12-31",
            "exclude": ["증여 취득", "-양도", "it's"],
            "tax": ["양도소득세", "상속증여세"],
            "date_field": "registered",
        })
    );
}

#[test]
fn suggested_command_omits_default_filters() {
    let error = failure(&run_offline(&[
        "ruling",
        "search",
        "상속주택",
        "--type",
        "inquiry",
        "--limit",
        "500",
        "--sort",
        "produced-desc",
    ]));
    assert_eq!(
        error["suggested_commands"],
        serde_json::json!(["taxsift-ingest ruling search 상속주택 --type inquiry --limit 50"])
    );
}

#[test]
fn clamped_limit_suggestion_keeps_the_type_and_the_filters() {
    let error = failure(&run_offline(&[
        "ruling",
        "search",
        "상속주택",
        "--type",
        "advance-ruling",
        "--limit",
        "500",
        "--exclude",
        "증여",
        "--tax",
        "법인세",
    ]));
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(
        error["suggested_commands"],
        serde_json::json!([
            "taxsift-ingest ruling search 상속주택 --type advance-ruling --limit 50 --exclude 증여 --tax 법인세"
        ])
    );
}

#[test]
fn exclude_length_violation_of_a_numeric_word_is_a_length_error_not_a_count_error() {
    // 0을 51개 이은 제외어는 숫자로 읽히지만 글자 수 위반이다.
    let word = "0".repeat(51);
    let run = run_offline(&[
        "ruling",
        "search",
        "상속주택",
        "--type",
        "inquiry",
        "--exclude",
        &word,
    ]);
    let error = failure(&run);
    assert_eq!(error["details"]["argument"], "--exclude");
    assert_eq!(error["details"]["min"], 1, "{error}");
    assert_eq!(error["details"]["max"], 50, "{error}");
    assert!(
        error["hint"]
            .as_str()
            .unwrap()
            .contains("1자 이상 50자 이하"),
        "{error}"
    );
}

#[test]
fn exclude_count_violation_reports_the_count_range_even_with_a_numeric_looking_value() {
    let mut args = vec!["ruling", "search", "상속주택", "--type", "inquiry"];
    for _ in 0..11 {
        args.extend(["--exclude", "7"]);
    }
    let error = failure(&run_offline(&args));
    assert_eq!(error["details"]["max"], 10, "{error}");
    assert!(
        error["hint"].as_str().unwrap().contains("10개 이하"),
        "{error}"
    );
}

#[test]
fn suggested_command_drops_an_explicit_date_field_equal_to_the_default() {
    let error = failure(&run_offline(&[
        "ruling",
        "search",
        "상속주택",
        "--type",
        "inquiry",
        "--limit",
        "500",
        "--date-field",
        "produced",
        "--from",
        "2025-01-01",
    ]));
    assert_eq!(
        error["suggested_commands"],
        serde_json::json!([
            "taxsift-ingest ruling search 상속주택 --type inquiry --limit 50 --from 2025-01-01"
        ])
    );
}

#[test]
fn core_argument_errors_put_the_actual_reason_in_the_hint() {
    // 범위·날짜 형식이 아닌 core 인자 오류도 hint가 실제 원인을 말한다(capabilities 안내만으로는 고칠 수 없다).
    let cases: [(&[&str], &str); 2] = [
        (
            &[
                "ruling",
                "search",
                "상속",
                "--type",
                "inquiry",
                "--date-field",
                "registered",
            ],
            "--from이나 --to와 함께 써야 한다",
        ),
        (
            &["ruling", "get", "--number", "   "],
            "문서번호는 1자 이상이어야 한다",
        ),
    ];
    for (args, reason) in cases {
        let hint = failure(&run_offline(args))["hint"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(hint.contains(reason), "{args:?}: {hint}");
    }
}

// ---------- law versions (#53) ----------

/// 시행 전인 법령 014989: 공포본 둘이 각각 시행일 두 개로 와서 4행이다(실측 표본).
fn versions_two_dates_body() -> String {
    sample("law-samples/versions-eflaw-lid-two-dates.response.json")
}

#[test]
fn law_versions_success_matches_the_contract_example() {
    let run = run_law(
        &["law", "versions", "--law-id", "014989"],
        vec![json_response(&versions_two_dates_body())],
    );
    let value = success(&run);
    let mut expected = example("law-versions.json");
    expected["retrieved_at"] = serde_json::json!(T0);
    assert_eq!(value, expected);
    assert_eq!(run.oc_calls.get(), 1);
}

#[test]
fn law_versions_request_lists_every_status_by_law_id_with_the_key_only_in_the_query() {
    let run = run_law(
        &["law", "versions", "--law-id", "014989"],
        vec![json_response(&versions_two_dates_body())],
    );
    success(&run);
    let requests = run.law_requests.borrow();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url, "https://www.law.go.kr/DRF/lawSearch.do");
    assert_eq!(law_param(&requests[0], "target").as_deref(), Some("eflaw"));
    assert_eq!(law_param(&requests[0], "LID").as_deref(), Some("014989"));
    assert_eq!(law_param(&requests[0], "nw").as_deref(), Some("1,2,3"));
    assert_eq!(law_param(&requests[0], "OC").as_deref(), Some(SENTINEL_OC));
    assert!(!requests[0].url.contains(SENTINEL_OC));
    assert!(run.requests.borrow().is_empty(), "국세 전송을 쓰면 안 된다");
}

#[test]
fn law_versions_argument_errors_come_before_the_key_lookup() {
    let cases: [&[&str]; 3] = [
        &["law", "versions", "--law-id", "1561"],
        &["law", "versions", "--law-id", "ABC123"],
        &["law", "versions"],
    ];
    for args in cases {
        let run = run_law_without_oc(args, vec![]);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2, "{args:?}");
        assert_eq!(error["code"], "invalid_argument", "{args:?}");
        assert_eq!(error["details"]["argument"], "--law-id", "{args:?}");
        assert_eq!(run.oc_calls.get(), 0, "{args:?}");
        assert!(run.law_requests.borrow().is_empty(), "{args:?}");
    }
}

#[test]
fn law_versions_without_key_is_config_missing_before_any_request() {
    let run = run_law_without_oc(&["law", "versions", "--law-id", "014989"], vec![]);
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 3);
    assert_eq!(error["code"], "config_missing");
    assert!(run.law_requests.borrow().is_empty());
}

#[test]
fn law_versions_of_a_missing_law_is_not_found_exit_four() {
    let run = run_law(
        &["law", "versions", "--law-id", "999999"],
        vec![json_response(&sample(
            "law-samples/versions-eflaw-lid-missing.response.json",
        ))],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 4);
    assert_eq!(error["code"], "not_found");
    assert_eq!(
        error["details"],
        serde_json::json!({"target": "law", "law_id": "999999"})
    );
}

#[test]
fn law_versions_unpadded_law_id_suggests_the_padded_command() {
    let run = run_law_without_oc(&["law", "versions", "--law-id", "14989"], vec![]);
    let error = failure(&run);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(
        error["suggested_commands"],
        serde_json::json!(["taxsift-ingest law versions --law-id 014989"])
    );
}

#[test]
fn law_versions_list_that_cannot_be_completed_is_source_format_exit_seven() {
    let body: serde_json::Value = serde_json::from_str(&versions_two_dates_body()).unwrap();
    let rows = body["LawSearch"]["law"].as_array().unwrap().clone();
    let page = |n: &str| {
        serde_json::json!({"LawSearch": {"totalCnt": "6", "page": n, "law": rows}}).to_string()
    };
    // 6건이라는데 두 쪽 모두 같은 4행이다.
    let run = run_law(
        &["law", "versions", "--law-id", "014989"],
        vec![json_response(&page("1")), json_response(&page("2"))],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 7);
    assert_eq!(error["code"], "source_format");
    assert_eq!(error["details"]["reason"], "unexpected_structure");
    assert!(run.outcome.stdout.is_empty());
}

#[test]
fn law_versions_rejects_no_cache_naming_the_command() {
    let run = run_offline(&["law", "versions", "--law-id", "014989", "--no-cache"]);
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--no-cache");
    assert!(
        error["message"].as_str().unwrap().contains("law versions"),
        "{error}"
    );
}

#[test]
fn text_law_versions_prints_one_line_per_version_and_the_count() {
    let run = run_law(
        &["law", "versions", "--law-id", "014989", "--format", "text"],
        vec![json_response(&versions_two_dates_body())],
    );
    assert_eq!(run.outcome.exit_code, 0);
    assert_eq!(run.outcome.stderr, "");
    assert_eq!(
        run.outcome.stdout,
        "법령명: 공급망 위험 대응을 위한 필수농자재등 지원에 관한 법률\n\
         법령ID: 014989\n\n\
         시행 2027-12-17  시행예정  공포 2026-03-17 제21467호  타법개정  법령일련번호 284341\n\
         시행 2027-12-17  시행예정  공포 2025-12-16 제21201호  제정  법령일련번호 280265\n\
         시행 2026-12-17  시행예정  공포 2026-03-17 제21467호  타법개정  법령일련번호 284341\n\
         시행 2026-12-17  시행예정  공포 2025-12-16 제21201호  제정  법령일련번호 280265\n\
         시행본 4건\n\
         출처: 법제처 국가법령정보센터\n"
    );
}

// ---------- law history (#92) ----------

/// 국세기본법 제30조(삭제된 조문)의 변경 이력 13행(실측 표본).
fn history_deleted_body() -> String {
    sample("law-samples/jo-history-001586-003000-deleted.response.json")
}

const HISTORY: [&str; 6] = [
    "law",
    "history",
    "--law-id",
    "001586",
    "--article",
    "제30조",
];

/// 국세기본법 시행본 목록에서 첫 행만 남긴 `display=1` 응답.
fn one_version_of_001586() -> String {
    let mut body: serde_json::Value = serde_json::from_str(&sample(
        "law-samples/versions-eflaw-lid-001586-p1.response.json",
    ))
    .unwrap();
    let first = body["LawSearch"]["law"][0].clone();
    body["LawSearch"]["law"] = serde_json::json!([first]);
    body.to_string()
}

#[test]
fn law_history_success_matches_the_contract_example() {
    let run = run_law(&HISTORY, vec![json_response(&history_deleted_body())]);
    let value = success(&run);
    let mut expected = example("law-history.json");
    expected["retrieved_at"] = serde_json::json!(T0);
    assert_eq!(value, expected);
    assert_eq!(run.oc_calls.get(), 1);
}

#[test]
fn law_history_requests_the_article_history_with_the_key_only_in_the_query() {
    let run = run_law(&HISTORY, vec![json_response(&history_deleted_body())]);
    success(&run);
    let requests = run.law_requests.borrow();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url, "https://www.law.go.kr/DRF/lawService.do");
    assert_eq!(
        law_param(&requests[0], "target").as_deref(),
        Some("lsJoHstInf")
    );
    assert_eq!(law_param(&requests[0], "ID").as_deref(), Some("001586"));
    assert_eq!(law_param(&requests[0], "JO").as_deref(), Some("003000"));
    assert_eq!(law_param(&requests[0], "OC").as_deref(), Some(SENTINEL_OC));
    assert!(!requests[0].url.contains(SENTINEL_OC));
    assert!(run.requests.borrow().is_empty(), "국세 전송을 쓰면 안 된다");
}

#[test]
fn law_history_normalizes_the_article_in_the_request() {
    // output-contract.md 7절: request.article은 `제N조의M` 꼴로 정규화한 값이다.
    let run = run_law(
        &["law", "history", "--law-id", "001586", "--article", "30"],
        vec![json_response(&history_deleted_body())],
    );
    let value = success(&run);
    assert_eq!(value["request"]["article"], "제30조");
    assert_eq!(value["article"]["jo"], "003000");
}

#[test]
fn law_history_argument_errors_come_before_the_key_lookup() {
    let cases: [(&[&str], &str); 5] = [
        (
            &["law", "history", "--law-id", "1586", "--article", "30"],
            "--law-id",
        ),
        (
            &["law", "history", "--law-id", "ABC123", "--article", "30"],
            "--law-id",
        ),
        (
            &["law", "history", "--law-id", "001586", "--article", "26-2"],
            "--article",
        ),
        (&["law", "history", "--article", "30"], "--law-id"),
        (&["law", "history", "--law-id", "001586"], "--article"),
    ];
    for (args, argument) in cases {
        let run = run_law_without_oc(args, vec![]);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2, "{args:?}");
        assert_eq!(error["code"], "invalid_argument", "{args:?}");
        assert_eq!(error["details"]["argument"], argument, "{args:?}");
        assert_eq!(run.oc_calls.get(), 0, "{args:?}");
        assert!(run.law_requests.borrow().is_empty(), "{args:?}");
    }
}

#[test]
fn law_history_unpadded_law_id_suggests_the_padded_command() {
    let run = run_law_without_oc(
        &[
            "law",
            "history",
            "--law-id",
            "1586",
            "--article",
            "제26조의2",
        ],
        vec![],
    );
    let error = failure(&run);
    assert_eq!(
        error["suggested_commands"],
        serde_json::json!(["taxsift-ingest law history --law-id 001586 --article 제26조의2"])
    );
}

#[test]
fn law_history_without_key_is_config_missing_before_any_request() {
    let run = run_law_without_oc(&HISTORY, vec![]);
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 3);
    assert_eq!(error["code"], "config_missing");
    assert!(run.law_requests.borrow().is_empty());
}

#[test]
fn law_history_of_a_missing_law_is_not_found_law_exit_four() {
    let run = run_law(
        &["law", "history", "--law-id", "999999", "--article", "1"],
        vec![
            json_response(&sample("law-samples/jo-history-missing-law.response.json")),
            json_response(&sample(
                "law-samples/versions-eflaw-lid-missing.response.json",
            )),
        ],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 4);
    assert_eq!(error["code"], "not_found");
    assert_eq!(
        error["details"],
        serde_json::json!({"target": "law", "law_id": "999999"})
    );
    assert_eq!(run.law_requests.borrow().len(), 2);
}

#[test]
fn law_history_of_a_missing_article_is_not_found_article_exit_four() {
    let run = run_law(
        &["law", "history", "--law-id", "001586", "--article", "9999"],
        vec![
            json_response(&sample("law-samples/jo-history-missing-jo.response.json")),
            json_response(&one_version_of_001586()),
        ],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 4);
    assert_eq!(
        error["details"],
        serde_json::json!({"target": "article", "law_id": "001586", "article": "제9999조"})
    );
}

#[test]
fn law_history_rejects_no_cache_naming_the_command() {
    let mut args = HISTORY.to_vec();
    args.push("--no-cache");
    let run = run_offline(&args);
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(error["details"]["argument"], "--no-cache");
    assert!(
        error["message"].as_str().unwrap().contains("law history"),
        "{error}"
    );
}

#[test]
fn text_law_history_prints_one_line_per_change_and_the_count() {
    let mut args = HISTORY.to_vec();
    args.extend(["--format", "text"]);
    let run = run_law(&args, vec![json_response(&history_deleted_body())]);
    assert_eq!(run.outcome.exit_code, 0);
    assert_eq!(run.outcome.stderr, "");
    assert_eq!(
        run.outcome.stdout,
        "법령명: 국세기본법\n\
         법령ID: 001586\n\
         조문: 제30조\n\n\
         변경 1975-01-01  제정  공포 1974-12-21 제02679호  제정  법령일련번호 58382\n\
         변경 1977-01-01  조문변경  공포 1976-12-22 제02925호  일부개정  법령일련번호 58380\n\
         변경 1993-12-31  조문변경  공포 1993-12-31 제04672호  일부개정  법령일련번호 58365\n\
         변경 1994-01-01  조문변경  공포 1993-06-11 제04561호  타법개정  법령일련번호 58364\n\
         변경 1994-07-01  조문변경  공포 1994-03-24 제04743호  타법개정  법령일련번호 58375\n\
         변경 2003-12-30  조문변경  공포 2003-12-30 제07008호  일부개정  법령일련번호 2067\n\
         변경 2010-01-01  조문변경  공포 2010-01-01 제09911호  일부개정  법령일련번호 98313\n\
         변경 2012-01-01  조문변경  공포 2008-12-26 제09259호  타법개정  법령일련번호 90453\n\
         변경 2012-01-01  조문변경  공포 2011-12-31 제11124호  일부개정  법령일련번호 120462\n\
         변경 2012-07-01  조문변경  공포 2011-12-31 제11124호  일부개정  법령일련번호 120462  법령 시행 2012-01-01\n\
         변경 2021-01-01  조문변경  공포 2020-12-22 제17650호  일부개정  법령일련번호 224309\n\
         변경 2021-01-01  조문변경  공포 2020-12-22 제17651호  타법개정  법령일련번호 224313\n\
         변경 2021-01-01  조문변경  공포 2020-12-29 제17758호  타법개정  법령일련번호 224819\n\
         변경 이력 13건\n\
         출처: 법제처 국가법령정보센터\n"
    );
}

// ---------- law delegation (#100) ----------

/// 소득세법 위임조문 3단비교(실측 표본, 39행).
fn delegation_body() -> String {
    sample("law-samples/thdcmp-001565-knd2.response.json")
}

/// 3단비교 뒤에 하위 법령 이름 검색 두 번(시행령, 시행규칙). 둘 다 "소득세법" 검색 표본에 이름이 같은 행이 있다.
fn delegation_responses() -> Responses {
    vec![
        json_response(&delegation_body()),
        json_response(&sample(
            "law-samples/search-law-income-decree.response.json",
        )),
        json_response(&sample("law-samples/search-law-income.response.json")),
    ]
}

const DELEGATION: [&str; 6] = [
    "law",
    "delegation",
    "--law-id",
    "001565",
    "--article",
    "제20조의3",
];

#[test]
fn law_delegation_success_matches_the_contract_example() {
    let run = run_law(&DELEGATION, delegation_responses());
    let value = success(&run);
    let mut expected = example("law-delegation.json");
    expected["retrieved_at"] = serde_json::json!(T0);
    // 원천 읽기 3회 사이에 요청 간격(2초)을 두 번 기다린다. 예시의 elapsed_ms는 예시 값이다.
    expected["diagnostics"]["elapsed_ms"] = serde_json::json!(4000);
    assert_eq!(value, expected);
    assert_eq!(run.oc_calls.get(), 1);
}

/// 위임조문(`knd=2`), 인용조문(`knd=1`), 하위 법령 이름 검색 두 번.
fn delegation_admin_rules_responses() -> Responses {
    vec![
        json_response(&delegation_body()),
        json_response(&sample(
            "law-samples/thdcmp-001565-knd1-admrule.response.json",
        )),
        json_response(&sample(
            "law-samples/search-law-income-decree.response.json",
        )),
        json_response(&sample("law-samples/search-law-income.response.json")),
    ]
}

const DELEGATION_ADMIN_RULES: [&str; 8] = [
    "law",
    "delegation",
    "--law-id",
    "001565",
    "--article",
    "제12조",
    "--include",
    "admin-rules",
];

#[test]
fn law_delegation_with_admin_rules_matches_the_contract_example() {
    let run = run_law(&DELEGATION_ADMIN_RULES, delegation_admin_rules_responses());
    let value = success(&run);
    let mut expected = example("law-delegation-admin-rules.json");
    expected["retrieved_at"] = serde_json::json!(T0);
    // 원천 읽기 4회 사이에 요청 간격(2초)을 세 번 기다린다.
    expected["diagnostics"]["elapsed_ms"] = serde_json::json!(6000);
    assert_eq!(value, expected);
    assert_eq!(
        value["request"]["include"],
        serde_json::json!(["admin-rules"])
    );
    assert_eq!(
        value["articles"][0]["admin_rules"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
}

#[test]
fn law_delegation_with_admin_rules_reads_the_citation_comparison_second() {
    let run = run_law(&DELEGATION_ADMIN_RULES, delegation_admin_rules_responses());
    success(&run);
    let requests = run.law_requests.borrow();
    assert_eq!(requests.len(), 4);
    assert_eq!(law_param(&requests[1], "target").as_deref(), Some("thdCmp"));
    assert_eq!(law_param(&requests[1], "knd").as_deref(), Some("1"));
    assert_eq!(law_param(&requests[1], "ID").as_deref(), Some("001565"));
    assert_eq!(law_param(&requests[1], "OC").as_deref(), Some(SENTINEL_OC));
}

#[test]
fn law_delegation_include_is_deduplicated_and_empty_without_the_option() {
    let mut args = DELEGATION_ADMIN_RULES.to_vec();
    args.extend(["--include", "admin-rules"]);
    let run = run_law(&args, delegation_admin_rules_responses());
    assert_eq!(
        success(&run)["request"]["include"],
        serde_json::json!(["admin-rules"])
    );
    let run = run_law(&DELEGATION, delegation_responses());
    let value = success(&run);
    assert_eq!(value["request"]["include"], serde_json::json!([]));
    assert_eq!(value["articles"][0]["admin_rules"], serde_json::Value::Null);
    assert_eq!(run.law_requests.borrow().len(), 3);
}

#[test]
fn law_delegation_unknown_include_is_invalid_argument_before_the_key_lookup() {
    let run = run_law_without_oc(
        &[
            "law",
            "delegation",
            "--law-id",
            "001565",
            "--include",
            "appendix",
        ],
        vec![],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--include");
    assert_eq!(
        error["details"]["allowed_values"],
        serde_json::json!(["admin-rules"])
    );
    assert_eq!(run.oc_calls.get(), 0);
    assert!(run.law_requests.borrow().is_empty());
}

#[test]
fn text_law_delegation_with_admin_rules_adds_one_line_per_rule() {
    let mut args = DELEGATION_ADMIN_RULES.to_vec();
    args.extend(["--format", "text"]);
    let run = run_law(&args, delegation_admin_rules_responses());
    assert_eq!(run.outcome.exit_code, 0);
    let stdout = &run.outcome.stdout;
    assert!(
        stdout.contains("제12조 ⇒ 한국표준산업분류 (제9조의5)\n"),
        "{stdout}"
    );
    assert!(
        stdout.contains("제12조 ⇒ 국민연금 재평가율 및 연금액 조정 (제40조)\n"),
        "{stdout}"
    );
    assert_eq!(stdout.matches(" ⇒ ").count(), 5, "{stdout}");
}

#[test]
fn law_delegation_requests_the_comparison_then_one_search_per_sub_law_with_the_key_only_in_the_query()
 {
    let run = run_law(&DELEGATION, delegation_responses());
    success(&run);
    let requests = run.law_requests.borrow();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0].url, "https://www.law.go.kr/DRF/lawService.do");
    assert_eq!(law_param(&requests[0], "target").as_deref(), Some("thdCmp"));
    assert_eq!(law_param(&requests[0], "knd").as_deref(), Some("2"));
    assert_eq!(law_param(&requests[0], "ID").as_deref(), Some("001565"));
    for (request, name) in requests[1..]
        .iter()
        .zip(["소득세법 시행령", "소득세법 시행규칙"])
    {
        assert_eq!(request.url, "https://www.law.go.kr/DRF/lawSearch.do");
        assert_eq!(law_param(request, "query").as_deref(), Some(name));
    }
    for request in requests.iter() {
        assert_eq!(law_param(request, "OC").as_deref(), Some(SENTINEL_OC));
        assert!(!request.url.contains(SENTINEL_OC));
    }
    assert!(run.requests.borrow().is_empty(), "국세 전송을 쓰면 안 된다");
}

#[test]
fn law_delegation_without_article_has_a_null_request_article_and_every_article() {
    let run = run_law(
        &["law", "delegation", "--law-id", "001565"],
        delegation_responses(),
    );
    let value = success(&run);
    assert_eq!(value["request"]["article"], serde_json::Value::Null);
    assert_eq!(value["articles"].as_array().unwrap().len(), 9);
    assert_eq!(value["diagnostics"]["requests"], 3);
}

#[test]
fn law_delegation_normalizes_the_article_in_the_request() {
    let run = run_law(
        &[
            "law",
            "delegation",
            "--law-id",
            "001565",
            "--article",
            "20의3",
        ],
        delegation_responses(),
    );
    let value = success(&run);
    assert_eq!(value["request"]["article"], "제20조의3");
}

#[test]
fn law_delegation_argument_errors_come_before_the_key_lookup() {
    let cases: [(&[&str], &str); 4] = [
        (&["law", "delegation", "--law-id", "1565"], "--law-id"),
        (
            &[
                "law",
                "delegation",
                "--law-id",
                "001565",
                "--article",
                "20-3",
            ],
            "--article",
        ),
        (&["law", "delegation"], "--law-id"),
        (
            &[
                "law",
                "delegation",
                "--law-id",
                "001565",
                "--as-of",
                "2024-01-01",
            ],
            "--as-of",
        ),
    ];
    for (args, argument) in cases {
        let run = run_law_without_oc(args, vec![]);
        let error = failure(&run);
        assert_eq!(run.outcome.exit_code, 2, "{args:?}");
        assert_eq!(error["code"], "invalid_argument", "{args:?}");
        assert_eq!(error["details"]["argument"], argument, "{args:?}");
        assert_eq!(run.oc_calls.get(), 0, "{args:?}");
        assert!(run.law_requests.borrow().is_empty(), "{args:?}");
    }
}

#[test]
fn law_delegation_unpadded_law_id_suggests_the_padded_command() {
    let run = run_law_without_oc(
        &[
            "law",
            "delegation",
            "--law-id",
            "1565",
            "--article",
            "제20조",
        ],
        vec![],
    );
    let error = failure(&run);
    assert_eq!(
        error["suggested_commands"],
        serde_json::json!(["taxsift-ingest law delegation --law-id 001565 --article 제20조"])
    );
}

#[test]
fn law_delegation_of_a_decree_law_id_is_invalid_argument_after_the_response() {
    let run = run_law(
        &["law", "delegation", "--law-id", "003956"],
        vec![json_response(&sample(
            "law-samples/thdcmp-003956-knd2.response.json",
        ))],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--law-id");
    assert_eq!(error["details"]["value"], "003956");
    assert_eq!(error["suggested_commands"], serde_json::json!([]));
    assert_eq!(run.law_requests.borrow().len(), 1);
}

#[test]
fn law_delegation_of_a_missing_law_is_not_found_law_exit_four() {
    let run = run_law(
        &["law", "delegation", "--law-id", "999999"],
        vec![
            json_response(""),
            json_response(&sample(
                "law-samples/versions-eflaw-lid-missing.response.json",
            )),
        ],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 4);
    assert_eq!(
        error["details"],
        serde_json::json!({"target": "law", "law_id": "999999"})
    );
}

#[test]
fn law_delegation_of_a_missing_article_is_not_found_article_exit_four() {
    let run = run_law(
        &[
            "law",
            "delegation",
            "--law-id",
            "001565",
            "--article",
            "9999",
        ],
        vec![json_response(&delegation_body())],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 4);
    assert_eq!(
        error["details"],
        serde_json::json!({"target": "article", "law_id": "001565", "article": "제9999조"})
    );
    assert_eq!(run.law_requests.borrow().len(), 1);
}

#[test]
fn law_delegation_without_a_comparison_is_unavailable() {
    let run = run_law(
        &["law", "delegation", "--law-id", "001444"],
        vec![json_response(&sample(
            "law-samples/thdcmp-001444-knd2.response.json",
        ))],
    );
    let value = success(&run);
    assert_eq!(value["available"], false);
    assert_eq!(value["articles"], serde_json::json!([]));
    assert_matches_schema(&value);
}

#[test]
fn law_delegation_rejects_no_cache_naming_the_command() {
    let mut args = DELEGATION.to_vec();
    args.push("--no-cache");
    let run = run_offline(&args);
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(error["details"]["argument"], "--no-cache");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("law delegation"),
        "{error}"
    );
}

#[test]
fn text_law_delegation_prints_one_line_per_chain_and_the_current_only_note() {
    let mut args = DELEGATION.to_vec();
    args.extend(["--format", "text"]);
    let run = run_law(&args, delegation_responses());
    assert_eq!(run.outcome.exit_code, 0);
    assert_eq!(run.outcome.stderr, "");
    assert_eq!(
        run.outcome.stdout,
        "법령명: 소득세법\n\
         법령ID: 001565\n\
         기준: 현행(3단비교 시행일 2026-01-01)\n\n\
         제20조의3 → 소득세법 시행령(003956) 제40조\n\
         제20조의3 → 소득세법 시행령(003956) 제40조의2 → 소득세법 시행규칙(007507) 제100조\n\
         제20조의3 → 소득세법 시행령(003956) 제40조의2 → 소득세법 시행규칙(007507) 제16조의2\n\
         제20조의3 → 소득세법 시행령(003956) 제40조의3\n\
         제20조의3 → 소득세법 시행령(003956) 제40조의4 → 소득세법 시행규칙(007507) 제100조\n\
         출처: 법제처 국가법령정보센터\n"
    );
}

#[test]
fn text_law_delegation_marks_direct_rules_unknown_ids_and_articles_without_delegation() {
    // 제12조는 시행규칙에 직접 위임한 조문(제10조의2)이 있고, 제20조의2는 위임한 조문이 없다.
    // 시행규칙 이름 검색이 0건이면 법령ID 자리에 ?를 쓴다.
    let run = run_law(
        &[
            "law",
            "delegation",
            "--law-id",
            "001565",
            "--format",
            "text",
        ],
        vec![
            json_response(&delegation_body()),
            json_response(&sample(
                "law-samples/search-law-income-decree.response.json",
            )),
            json_response(&sample("law-samples/search-law-empty.response.json")),
        ],
    );
    let stdout = &run.outcome.stdout;
    assert!(
        stdout.contains("제12조 → 소득세법 시행규칙(?) 제10조의2\n"),
        "{stdout}"
    );
    assert!(stdout.contains("제20조의2 → 없음\n"), "{stdout}");
}

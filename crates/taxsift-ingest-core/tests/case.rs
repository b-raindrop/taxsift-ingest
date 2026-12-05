mod support;

use serde_json::{Value, json};
use support::{FakeTransport, response, sample};
use taxsift_ingest_core::config::{LawOc, resolve_law_oc};
use taxsift_ingest_core::http::{Request, TransportError};
use taxsift_ingest_core::law::{
    CaseScope, CaseType, LawClient, normalize_case_number, validate_case_id, validate_case_search,
};
use taxsift_ingest_core::model::Source;
use taxsift_ingest_core::{Error, FormatReason, NotFoundTarget};

const OC: &str = "TEST-OC-9f3a71";
const BASE: &str = "https://law.test";

fn oc() -> LawOc {
    resolve_law_oc(|k| (k == "LAW_OC").then(|| OC.to_string()), None).unwrap()
}

fn client(fake: FakeTransport) -> LawClient<FakeTransport> {
    LawClient::new(fake, BASE, oc())
}

fn json_ok(body: &str) -> Result<taxsift_ingest_core::http::Response, TransportError> {
    Ok(response(200, Some("application/json;charset=UTF-8"), body))
}

fn sample_ok(name: &str) -> Result<taxsift_ingest_core::http::Response, TransportError> {
    json_ok(&sample(&format!("law-samples/{name}.response.json")))
}

fn param<'a>(request: &'a Request, key: &str) -> Option<&'a str> {
    request
        .query
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

fn requests(fake: &FakeTransport) -> Vec<Request> {
    fake.requests.borrow().clone()
}

fn assert_oc_only_as_query(fake: &FakeTransport) {
    for request in fake.requests.borrow().iter() {
        assert_eq!(param(request, "OC"), Some(OC));
        assert_eq!(param(request, "type"), Some("JSON"));
        assert!(!request.url.contains(OC), "{}", request.url);
    }
}

fn assert_unexpected_structure(error: Error) {
    assert!(
        matches!(
            error,
            Error::SourceFormat {
                system: Source::Law,
                reason: FormatReason::UnexpectedStructure,
                ..
            }
        ),
        "{error:?}"
    );
}

fn invalid_argument(error: Error) -> &'static str {
    match error {
        Error::InvalidArgument { argument, .. } => argument,
        other => panic!("InvalidArgument가 아니다: {other:?}"),
    }
}

// ---------- 인자 검증 ----------

#[test]
fn query_is_trimmed_and_bounded_after_trim() {
    assert_eq!(validate_case_search("  상속세  ", 1, 10).unwrap(), "상속세");
    let two_hundred = "가".repeat(200);
    assert!(validate_case_search(&format!(" {two_hundred} "), 1, 10).is_ok());
    assert_eq!(
        invalid_argument(validate_case_search(&"가".repeat(201), 1, 10).unwrap_err()),
        "<QUERY>"
    );
    assert_eq!(
        invalid_argument(validate_case_search("   ", 1, 10).unwrap_err()),
        "<QUERY>"
    );
}

#[test]
fn page_and_limit_ranges() {
    assert!(validate_case_search("a", 1000, 100).is_ok());
    for page in [0, 1001] {
        assert_eq!(
            invalid_argument(validate_case_search("a", page, 10).unwrap_err()),
            "--page"
        );
    }
    for limit in [0, 101] {
        assert_eq!(
            invalid_argument(validate_case_search("a", 1, limit).unwrap_err()),
            "--limit"
        );
    }
}

#[test]
fn id_is_one_to_ten_digits_and_keeps_leading_zeros() {
    assert!(validate_case_id("618305").is_ok());
    assert!(validate_case_id("0000000001").is_ok());
    for bad in ["", "12345678901", "12a", "-1", " 1", "１２"] {
        assert_eq!(
            invalid_argument(validate_case_id(bad).unwrap_err()),
            "--id",
            "{bad:?}"
        );
    }
}

#[test]
fn number_has_all_whitespace_removed_and_is_bounded() {
    assert_eq!(
        normalize_case_number(" 2021 두\t55364 ").unwrap(),
        "2021두55364"
    );
    assert!(normalize_case_number(&"가".repeat(50)).is_ok());
    for bad in [String::new(), " \t ".to_string(), "가".repeat(51)] {
        assert_eq!(
            invalid_argument(normalize_case_number(&bad).unwrap_err()),
            "--number"
        );
    }
}

// ---------- 검색 ----------

fn search_court(body_sample: &str) -> (LawClient<FakeTransport>, Value) {
    let client = client(FakeTransport::new(vec![sample_ok(body_sample)]));
    let result = client
        .case_search(CaseType::Court, " 2022두53921 ", CaseScope::Name, 1, 10)
        .unwrap();
    let value = serde_json::to_value(&result).unwrap();
    (client, value)
}

#[test]
fn court_name_search_sends_prec_with_daebeobwon_source_and_no_search_param() {
    let (client, _) = search_court("prec-search-single");

    let sent = requests(client.transport());
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].url, "https://law.test/DRF/lawSearch.do");
    assert_eq!(param(&sent[0], "target"), Some("prec"));
    assert_eq!(param(&sent[0], "datSrcNm"), Some("대법원"));
    assert_eq!(param(&sent[0], "query"), Some("2022두53921"));
    assert_eq!(param(&sent[0], "search"), None);
    assert_eq!(param(&sent[0], "display"), Some("10"));
    assert_eq!(param(&sent[0], "page"), Some("1"));
    assert_oc_only_as_query(client.transport());
}

#[test]
fn court_body_scope_sends_search_2() {
    let client = client(FakeTransport::new(vec![sample_ok("prec-search-empty")]));
    client
        .case_search(CaseType::Court, "에누리액", CaseScope::Body, 2, 100)
        .unwrap();

    let sent = requests(client.transport());
    assert_eq!(param(&sent[0], "search"), Some("2"));
    assert_eq!(param(&sent[0], "display"), Some("100"));
    assert_eq!(param(&sent[0], "page"), Some("2"));
}

#[test]
fn constitutional_search_sends_detc_without_source_filter() {
    let client = client(FakeTransport::new(vec![sample_ok("detc-search-empty")]));
    client
        .case_search(CaseType::Constitutional, "상속세", CaseScope::Name, 1, 10)
        .unwrap();

    let sent = requests(client.transport());
    assert_eq!(sent[0].url, "https://law.test/DRF/lawSearch.do");
    assert_eq!(param(&sent[0], "target"), Some("detc"));
    assert_eq!(param(&sent[0], "datSrcNm"), None);
    assert_eq!(param(&sent[0], "search"), None);
}

#[test]
fn invalid_search_arguments_send_no_request() {
    let client = client(FakeTransport::new(vec![]));
    let error = client
        .case_search(CaseType::Court, "  ", CaseScope::Name, 1, 10)
        .unwrap_err();
    assert_eq!(invalid_argument(error), "<QUERY>");
    assert!(requests(client.transport()).is_empty());
}

#[test]
fn single_object_row_is_treated_as_one_item_and_maps_all_fields() {
    let (_, value) = search_court("prec-search-single");

    assert_eq!(
        value["items"],
        json!([{
            "type": "court",
            "id": "618289",
            "case_number": "2022두53921",
            "case_name": "법인세부과처분취소",
            "court_name": "대법원",
            "decided_date": {"value": "2025-11-06", "raw": "2025.11.06"},
            "decision_type": "판결",
            "case_type_name": "일반행정"
        }])
    );
    assert_eq!(value["pagination"]["total"], 1);
    assert_eq!(value["pagination"]["returned"], 1);
    assert_eq!(value["pagination"]["has_more"], false);
}

#[test]
fn multiple_rows_keep_source_order() {
    let client = client(FakeTransport::new(vec![sample_ok("prec-search-nb")]));
    let result = client
        .case_search(CaseType::Court, "2021두55364", CaseScope::Name, 1, 10)
        .unwrap();

    let ids: Vec<&str> = result.items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["613141", "618305"]);
}

#[test]
fn empty_search_is_success_with_no_items() {
    let client = client(FakeTransport::new(vec![sample_ok("prec-search-empty")]));
    let result = client
        .case_search(CaseType::Court, "없는", CaseScope::Name, 1, 10)
        .unwrap();

    assert!(result.items.is_empty());
    assert_eq!(result.pagination.total, Some(0));
    assert_eq!(result.pagination.has_more, Some(false));
}

#[test]
fn constitutional_empty_search_is_success_with_no_items() {
    let client = client(FakeTransport::new(vec![sample_ok("detc-search-empty")]));
    let result = client
        .case_search(CaseType::Constitutional, "없는", CaseScope::Name, 1, 10)
        .unwrap();

    assert!(result.items.is_empty());
}

#[test]
fn constitutional_item_has_null_court_fields_and_dates_without_value_when_unparsable() {
    let client = client(FakeTransport::new(vec![sample_ok("detc-search-nb")]));
    let result = client
        .case_search(
            CaseType::Constitutional,
            "2009헌바146",
            CaseScope::Name,
            1,
            10,
        )
        .unwrap();

    assert_eq!(
        serde_json::to_value(&result.items[0]).unwrap(),
        json!({
            "type": "constitutional",
            "id": "17614",
            "case_number": "2009헌바146",
            "case_name": "구 소득세법 제89조 제3호 등 위헌소원",
            "court_name": null,
            "decided_date": {"value": "2011-11-24", "raw": "2011.11.24"},
            "decision_type": null,
            "case_type_name": null
        })
    );

    let body = sample("law-samples/detc-search-nb.response.json").replace("2011.11.24", "0");
    let client = self::client(FakeTransport::new(vec![json_ok(&body)]));
    let result = client
        .case_search(
            CaseType::Constitutional,
            "2009헌바146",
            CaseScope::Name,
            1,
            10,
        )
        .unwrap();
    assert_eq!(
        serde_json::to_value(&result.items[0].decided_date).unwrap(),
        json!({"value": null, "raw": "0"})
    );
}

#[test]
fn constitutional_body_sample_has_many_rows_and_more_pages() {
    let client = client(FakeTransport::new(vec![sample_ok("detc-search-body-text")]));
    let result = client
        .case_search(CaseType::Constitutional, "상속세", CaseScope::Body, 1, 3)
        .unwrap();

    assert!(!result.items.is_empty());
    assert_eq!(result.pagination.returned as usize, result.items.len());
    assert!(result.pagination.total.unwrap() > 3);
    assert_eq!(result.pagination.has_more, Some(true));
}

#[test]
fn results_never_contain_detail_links_or_the_key() {
    let (_, value) = search_court("prec-search-nb");
    let text = value.to_string();
    assert!(!text.contains("lawService.do"));
    assert!(!text.contains("상세링크"));
    assert!(!text.contains("OC="));
}

#[test]
fn search_response_with_wrong_top_level_key_is_unexpected_structure() {
    let client = client(FakeTransport::new(vec![sample_ok("detc-search-nb")]));
    let error = client
        .case_search(CaseType::Court, "x", CaseScope::Name, 1, 10)
        .unwrap_err();
    assert_unexpected_structure(error);

    let client = self::client(FakeTransport::new(vec![sample_ok("prec-search-nb")]));
    let error = client
        .case_search(CaseType::Constitutional, "x", CaseScope::Name, 1, 10)
        .unwrap_err();
    assert_unexpected_structure(error);
}

#[test]
fn search_row_missing_required_field_is_unexpected_structure() {
    for field in ["판례일련번호", "사건번호", "사건명", "선고일자"] {
        let mut body: Value =
            serde_json::from_str(&sample("law-samples/prec-search-single.response.json")).unwrap();
        body["PrecSearch"]["prec"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        let client = client(FakeTransport::new(vec![json_ok(&body.to_string())]));
        let error = client
            .case_search(CaseType::Court, "x", CaseScope::Name, 1, 10)
            .unwrap_err();
        assert_unexpected_structure(error);
    }
}

#[test]
fn search_total_without_rows_is_unexpected_structure() {
    let mut body: Value =
        serde_json::from_str(&sample("law-samples/prec-search-empty.response.json")).unwrap();
    body["PrecSearch"]["totalCnt"] = json!("3");
    let client = client(FakeTransport::new(vec![json_ok(&body.to_string())]));
    let error = client
        .case_search(CaseType::Court, "x", CaseScope::Name, 1, 10)
        .unwrap_err();
    assert_unexpected_structure(error);
}

#[test]
fn echoed_key_in_a_result_is_rejected() {
    let body = sample("law-samples/prec-search-single.response.json")
        .replace("법인세부과처분취소", &format!("취소{OC}"));
    let client = client(FakeTransport::new(vec![json_ok(&body)]));
    let error = client
        .case_search(CaseType::Court, "x", CaseScope::Name, 1, 10)
        .unwrap_err();
    assert_unexpected_structure(error);
}

#[test]
fn auth_failure_is_source_auth() {
    let client = client(FakeTransport::new(vec![sample_ok("error-auth-failed")]));
    let error = client
        .case_search(CaseType::Court, "x", CaseScope::Name, 1, 10)
        .unwrap_err();
    assert!(matches!(error, Error::SourceAuth { .. }), "{error:?}");
}

// ---------- 본문 조회(--id) ----------

fn get_by_id(
    case_type: CaseType,
    id: &str,
    body: Result<taxsift_ingest_core::http::Response, TransportError>,
    max_chars: usize,
    offset: usize,
) -> (LawClient<FakeTransport>, Result<Value, Error>) {
    let client = client(FakeTransport::new(vec![body]));
    let result = client
        .case_get_by_id(case_type, id, max_chars, offset)
        .map(|document| serde_json::to_value(&document).unwrap());
    (client, result)
}

fn supreme(max_chars: usize, offset: usize) -> Value {
    get_by_id(
        CaseType::Court,
        "618305",
        sample_ok("prec-get-supreme"),
        max_chars,
        offset,
    )
    .1
    .unwrap()
}

/// 샘플 본문에서 한 필드만 바꾼 응답.
fn prec_body_with(key: &str, value: Option<Value>) -> String {
    let mut body: Value =
        serde_json::from_str(&sample("law-samples/prec-get-supreme.response.json")).unwrap();
    let object = body["PrecService"].as_object_mut().unwrap();
    match value {
        Some(value) => object.insert(key.to_string(), value),
        None => object.remove(key),
    };
    body.to_string()
}

#[test]
fn court_get_by_id_sends_prec_service_request() {
    let (client, result) = get_by_id(
        CaseType::Court,
        "618305",
        sample_ok("prec-get-supreme"),
        1000,
        0,
    );
    result.unwrap();

    let sent = requests(client.transport());
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].url, "https://law.test/DRF/lawService.do");
    assert_eq!(param(&sent[0], "target"), Some("prec"));
    assert_eq!(param(&sent[0], "ID"), Some("618305"));
    assert_eq!(param(&sent[0], "datSrcNm"), None);
    assert_oc_only_as_query(client.transport());
}

#[test]
fn constitutional_get_by_id_sends_detc_service_request() {
    let (client, result) = get_by_id(
        CaseType::Constitutional,
        "17614",
        sample_ok("detc-get-tax"),
        1000,
        0,
    );
    result.unwrap();

    let sent = requests(client.transport());
    assert_eq!(param(&sent[0], "target"), Some("detc"));
    assert_eq!(param(&sent[0], "ID"), Some("17614"));
}

#[test]
fn court_document_maps_case_and_cleaned_parts() {
    let value = supreme(1000, 0);

    assert_eq!(
        value["case"],
        json!({
            "type": "court",
            "id": "618305",
            "case_number": "2021두55364",
            "case_name": "취득세등부과처분취소",
            "court_name": "대법원",
            "decided_date": {"value": "2025-12-04", "raw": "20251204"},
            "decision_type": "판결",
            "case_type_name": "일반행정"
        })
    );
    assert_eq!(value["holdings"]["status"], "provided");
    let holdings = value["holdings"]["text"].as_str().unwrap();
    assert!(!holdings.contains("<br"));
    assert!(holdings.starts_with("[1] 구 민간임대주택에 관한 특별법령에 따른"));
    assert!(holdings.contains("(소극)\n[2] 구 민간임대주택에 관한 특별법 시행령"));
    assert!(holdings.lines().all(|l| !l.is_empty() && l == l.trim()));
    assert_eq!(value["referenced_provisions"]["status"], "provided");
    assert_eq!(
        value["summary"],
        json!({"status": "not_provided", "text": null})
    );
    assert_eq!(
        value["referenced_cases"],
        json!({"status": "not_provided", "text": null})
    );
    assert_eq!(value["target_provisions"], Value::Null);
}

#[test]
fn court_document_never_contains_detail_links() {
    let text = supreme(1000, 0).to_string();
    assert!(!text.contains("상세링크"));
    assert!(!text.contains(OC));
}

#[test]
fn constitutional_document_maps_summary_and_target_provisions() {
    let (_, result) = get_by_id(
        CaseType::Constitutional,
        "17614",
        sample_ok("detc-get-tax"),
        100,
        0,
    );
    let value = result.unwrap();

    assert_eq!(
        value["case"],
        json!({
            "type": "constitutional",
            "id": "17614",
            "case_number": "2009헌바146",
            "case_name": "구 소득세법 제89조 제3호 등 위헌소원",
            "court_name": null,
            "decided_date": {"value": "2011-11-24", "raw": "20111124"},
            "decision_type": null,
            "case_type_name": "헌바"
        })
    );
    assert!(
        value["summary"]["text"]
            .as_str()
            .unwrap()
            .starts_with("가. 이 사건 법률조항에 의한 세율이")
    );
    assert!(
        value["target_provisions"]["text"]
            .as_str()
            .unwrap()
            .starts_with("구 소득세법(2003. 12. 30.")
    );
    assert_eq!(value["full_text"]["status"], "provided");
    assert_eq!(value["full_text"]["returned_chars"], 100);
}

#[test]
fn br_variants_become_newlines_and_lines_are_trimmed() {
    let body = prec_body_with(
        "판시사항",
        Some(json!(
            "  첫째 <br/>  <BR> 둘째<br />\t<Br/>셋째 \n 넷째  <br>"
        )),
    );
    let (_, result) = get_by_id(CaseType::Court, "1", json_ok(&body), 1000, 0);

    assert_eq!(
        result.unwrap()["holdings"],
        json!({"status": "provided", "text": "첫째\n둘째\n셋째\n넷째"})
    );
}

#[test]
fn part_with_only_breaks_or_empty_or_null_is_not_provided() {
    for value in [json!(""), json!(" <br/> <br/>"), Value::Null] {
        let body = prec_body_with("판시사항", Some(value));
        let (_, result) = get_by_id(CaseType::Court, "1", json_ok(&body), 1000, 0);
        assert_eq!(
            result.unwrap()["holdings"],
            json!({"status": "not_provided", "text": null})
        );
    }
    let body = prec_body_with("판시사항", None);
    let (_, result) = get_by_id(CaseType::Court, "1", json_ok(&body), 1000, 0);
    assert_eq!(result.unwrap()["holdings"]["status"], "not_provided");
}

#[test]
fn text_part_of_the_wrong_json_type_is_unexpected_structure() {
    let body = prec_body_with("판시사항", Some(json!(5)));
    let (_, result) = get_by_id(CaseType::Court, "1", json_ok(&body), 1000, 0);
    assert_unexpected_structure(result.unwrap_err());
}

#[test]
fn full_text_is_sliced_with_max_chars_and_offset() {
    let all = supreme(200_000, 0);
    let total = all["full_text"]["total_chars"].as_u64().unwrap();
    assert!(total > 100);

    let first = supreme(100, 0);
    assert_eq!(first["full_text"]["status"], "provided");
    assert_eq!(first["full_text"]["returned_chars"], 100);
    assert_eq!(first["full_text"]["truncated"], true);
    assert_eq!(first["full_text"]["next_offset"], 100);

    let second = supreme(100, 100);
    let expected: String = all["full_text"]["text"]
        .as_str()
        .unwrap()
        .chars()
        .skip(100)
        .take(100)
        .collect();
    assert_eq!(second["full_text"]["text"], expected.as_str());
    assert_eq!(second["full_text"]["offset"], 100);
}

#[test]
fn full_text_has_br_cleaned_and_lines_trimmed() {
    let all = supreme(200_000, 0);
    let text = all["full_text"]["text"].as_str().unwrap();
    assert!(!text.contains("<br"));
    assert!(text.starts_with("【원고, 피상고인】"));
    assert!(text.lines().all(|l| !l.is_empty() && l == l.trim()));
}

#[test]
fn offset_at_or_beyond_total_is_invalid_argument() {
    let total = supreme(200_000, 0)["full_text"]["total_chars"]
        .as_u64()
        .unwrap() as usize;
    let (_, result) = get_by_id(
        CaseType::Court,
        "618305",
        sample_ok("prec-get-supreme"),
        10,
        total,
    );
    assert_eq!(invalid_argument(result.unwrap_err()), "--offset");
}

#[test]
fn missing_or_null_full_text_is_not_provided_and_empty_is_provided() {
    for value in [None, Some(Value::Null)] {
        let body = prec_body_with("판례내용", value);
        let (_, result) = get_by_id(CaseType::Court, "1", json_ok(&body), 10, 0);
        let value = result.unwrap();
        assert_eq!(value["full_text"]["status"], "not_provided");
        assert_eq!(value["full_text"]["text"], Value::Null);
    }

    let body = prec_body_with("판례내용", Some(json!("")));
    let (_, result) = get_by_id(CaseType::Court, "1", json_ok(&body), 10, 0);
    let value = result.unwrap();
    assert_eq!(value["full_text"]["status"], "provided");
    assert_eq!(value["full_text"]["total_chars"], 0);
    assert_eq!(value["full_text"]["returned_chars"], 0);
}

#[test]
fn local_tax_source_body_is_readable() {
    let (_, result) = get_by_id(
        CaseType::Court,
        "613141",
        sample_ok("prec-get-local-tax-source"),
        1000,
        0,
    );
    let value = result.unwrap();
    assert_eq!(value["case"]["id"], "613141");
    assert_eq!(value["holdings"]["status"], "not_provided");
    assert_eq!(value["summary"]["status"], "provided");
}

#[test]
fn missing_id_with_law_key_is_not_found_case() {
    let (_, result) = get_by_id(
        CaseType::Court,
        "99999999",
        sample_ok("prec-get-missing"),
        1000,
        0,
    );
    match result.unwrap_err() {
        Error::NotFound {
            target: NotFoundTarget::CaseId { case_type, id },
        } => {
            assert_eq!(case_type, CaseType::Court);
            assert_eq!(id, "99999999");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn nts_source_row_body_is_not_found() {
    let (_, result) = get_by_id(
        CaseType::Court,
        "625493",
        sample_ok("prec-get-nts-row"),
        1000,
        0,
    );
    assert_eq!(result.unwrap_err().code(), "not_found");
}

#[test]
fn zero_byte_body_is_not_json() {
    let (_, result) = get_by_id(
        CaseType::Court,
        "1",
        Ok(response(200, Some("application/json;charset=UTF-8"), "")),
        1000,
        0,
    );
    assert!(matches!(
        result.unwrap_err(),
        Error::SourceFormat {
            system: Source::Law,
            reason: FormatReason::NotJson,
            ..
        }
    ),);
}

#[test]
fn body_with_other_top_level_key_is_unexpected_structure() {
    let (_, result) = get_by_id(CaseType::Court, "17614", sample_ok("detc-get-tax"), 1000, 0);
    assert_unexpected_structure(result.unwrap_err());
    let (_, result) = get_by_id(
        CaseType::Constitutional,
        "618305",
        sample_ok("prec-get-supreme"),
        1000,
        0,
    );
    assert_unexpected_structure(result.unwrap_err());
}

#[test]
fn body_missing_required_field_is_unexpected_structure() {
    for key in ["판례정보일련번호", "사건번호", "사건명", "선고일자"] {
        let body = prec_body_with(key, None);
        let (_, result) = get_by_id(CaseType::Court, "1", json_ok(&body), 1000, 0);
        assert_unexpected_structure(result.unwrap_err());
    }
}

#[test]
fn echoed_key_in_body_is_rejected_even_outside_the_returned_slice() {
    let body = prec_body_with(
        "판례내용",
        Some(json!(format!("{} 뒤쪽 {OC}", "가".repeat(50)))),
    );
    let (_, result) = get_by_id(CaseType::Court, "1", json_ok(&body), 10, 0);
    assert_unexpected_structure(result.unwrap_err());
}

#[test]
fn a_key_that_only_appears_in_a_parsed_prior_date_is_rejected() {
    // #89 보안 리뷰: 원문 `2024. 1. 2.`는 키와 다르지만 나눈 날짜 값 `2024-01-02`는 키와 같다.
    let body = prec_body_with(
        "판례내용",
        Some(json!(
            "【원고】 ○○○<br/>【원심판결】 서울고법 2024. 1. 2. 선고 2023누1 판결<br/>【주    문】"
        )),
    );
    let (_, control) = get_by_id(CaseType::Court, "618305", json_ok(&body), 1000, 0);
    assert_eq!(
        control.unwrap()["prior_decisions"][0]["date"]["value"],
        "2024-01-02"
    );
    let date_key =
        resolve_law_oc(|k| (k == "LAW_OC").then(|| "2024-01-02".to_string()), None).unwrap();
    let client = LawClient::new(FakeTransport::new(vec![json_ok(&body)]), BASE, date_key);
    let error = client
        .case_get_by_id(CaseType::Court, "618305", 1000, 0)
        .unwrap_err();
    assert_unexpected_structure(error);
}

#[test]
fn get_by_id_auth_failure_is_source_auth() {
    let (_, result) = get_by_id(CaseType::Court, "1", sample_ok("error-auth-failed"), 10, 0);
    assert!(matches!(result.unwrap_err(), Error::SourceAuth { .. }));
}

#[test]
fn invalid_get_arguments_send_no_request() {
    let client = client(FakeTransport::new(vec![]));
    for id in ["", "abc", "12345678901"] {
        let error = client
            .case_get_by_id(CaseType::Court, id, 10, 0)
            .unwrap_err();
        assert_eq!(invalid_argument(error), "--id");
    }
    for max_chars in [0, 200_001] {
        let error = client
            .case_get_by_id(CaseType::Court, "1", max_chars, 0)
            .unwrap_err();
        assert_eq!(invalid_argument(error), "--max-chars");
    }
    assert!(requests(client.transport()).is_empty());
}

// ---------- 사건번호 조회(--number) ----------

/// 목록 응답의 행들을 `rows`로, `totalCnt`를 `total`로 바꾼 PrecSearch 응답.
fn prec_list(rows: Vec<Value>, total: u64) -> String {
    json!({"PrecSearch": {"키워드": "*", "page": "1", "target": "prec",
        "prec": rows, "totalCnt": total.to_string(), "section": "evtNm"}})
    .to_string()
}

fn prec_row(id: &str, number: &str) -> Value {
    json!({
        "id": "1", "사건번호": number, "데이터출처명": "대법원", "사건종류명": "일반행정",
        "선고": "선고", "선고일자": "2025.11.06", "판례일련번호": id, "판결유형": "판결",
        "법원명": "대법원", "판례상세링크": format!("/DRF/lawService.do?OC={OC}&target=prec&ID={id}"),
        "사건명": "취소"
    })
}

fn get_by_number(
    case_type: CaseType,
    number: &str,
    responses: Vec<Result<taxsift_ingest_core::http::Response, TransportError>>,
) -> (LawClient<FakeTransport>, Result<Value, Error>) {
    let client = client(FakeTransport::new(responses));
    let result = client
        .case_get_by_number(case_type, number, 1000, 0)
        .map(|document| serde_json::to_value(&document).unwrap());
    (client, result)
}

#[test]
fn single_match_fetches_the_body_by_its_id_with_two_requests() {
    let list = prec_list(vec![prec_row("618305", "2021두55364")], 1);
    let (client, result) = get_by_number(
        CaseType::Court,
        " 2021 두55364 ",
        vec![json_ok(&list), sample_ok("prec-get-supreme")],
    );
    let value = result.unwrap();

    assert_eq!(value["case"]["case_number"], "2021두55364");
    let sent = requests(client.transport());
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].url, "https://law.test/DRF/lawSearch.do");
    assert_eq!(param(&sent[0], "target"), Some("prec"));
    assert_eq!(param(&sent[0], "datSrcNm"), Some("대법원"));
    assert_eq!(param(&sent[0], "nb"), Some("2021두55364"));
    assert_eq!(param(&sent[0], "display"), Some("100"));
    assert_eq!(param(&sent[0], "query"), None);
    assert_eq!(sent[1].url, "https://law.test/DRF/lawService.do");
    assert_eq!(param(&sent[1], "ID"), Some("618305"));
    assert_oc_only_as_query(client.transport());
}

#[test]
fn constitutional_number_lookup_uses_detc_without_source_filter() {
    let (client, result) = get_by_number(
        CaseType::Constitutional,
        "2009헌바146",
        vec![sample_ok("detc-search-nb"), sample_ok("detc-get-tax")],
    );
    assert_eq!(result.unwrap()["case"]["id"], "17614");

    let sent = requests(client.transport());
    assert_eq!(param(&sent[0], "target"), Some("detc"));
    assert_eq!(param(&sent[0], "datSrcNm"), None);
    assert_eq!(param(&sent[0], "nb"), Some("2009헌바146"));
    assert_eq!(param(&sent[0], "display"), Some("100"));
    assert_eq!(param(&sent[1], "target"), Some("detc"));
    assert_eq!(param(&sent[1], "ID"), Some("17614"));
}

#[test]
fn match_ignores_whitespace_in_the_source_case_number() {
    let list = prec_list(vec![prec_row("618305", "2021 두 55364")], 1);
    let (_, result) = get_by_number(
        CaseType::Court,
        "2021두55364",
        vec![json_ok(&list), sample_ok("prec-get-supreme")],
    );
    assert!(result.is_ok());
}

#[test]
fn rows_with_other_case_numbers_are_not_matches() {
    let list = prec_list(
        vec![
            prec_row("1", "2021두553640"),
            prec_row("618305", "2021두55364"),
            prec_row("3", "대법원2021두55364"),
        ],
        3,
    );
    let (client, result) = get_by_number(
        CaseType::Court,
        "2021두55364",
        vec![json_ok(&list), sample_ok("prec-get-supreme")],
    );
    result.unwrap();
    assert_eq!(
        param(&requests(client.transport())[1], "ID"),
        Some("618305")
    );
}

#[test]
fn two_matches_are_ambiguous_with_both_candidates_and_no_body_request() {
    let list = prec_list(
        vec![prec_row("1", "2021두55364"), prec_row("2", "2021두55364")],
        2,
    );
    let (client, result) = get_by_number(CaseType::Court, "2021두55364", vec![json_ok(&list)]);
    let error = result.unwrap_err();

    assert_eq!(error.code(), "ambiguous");
    match error {
        Error::CaseAmbiguous {
            number,
            complete,
            candidates,
        } => {
            assert_eq!(number, "2021두55364");
            assert!(complete);
            let ids: Vec<&str> = candidates.iter().map(|c| c.id.as_str()).collect();
            assert_eq!(ids, ["1", "2"]);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(requests(client.transport()).len(), 1);
}

#[test]
fn two_matches_in_an_incomplete_list_are_ambiguous_with_complete_false() {
    let list = prec_list(
        vec![prec_row("1", "2021두55364"), prec_row("2", "2021두55364")],
        150,
    );
    let (_, result) = get_by_number(CaseType::Court, "2021두55364", vec![json_ok(&list)]);
    match result.unwrap_err() {
        Error::CaseAmbiguous {
            complete,
            candidates,
            ..
        } => {
            assert!(!complete);
            assert_eq!(candidates.len(), 2);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn no_match_in_a_complete_list_is_not_found_with_the_number() {
    let (client, result) = get_by_number(
        CaseType::Court,
        "2099 두 1",
        vec![sample_ok("prec-search-single")],
    );
    match result.unwrap_err() {
        Error::NotFound {
            target: NotFoundTarget::CaseNumber { case_type, number },
        } => {
            assert_eq!(case_type, CaseType::Court);
            assert_eq!(number, "2099두1");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(requests(client.transport()).len(), 1);
}

#[test]
fn empty_list_is_not_found() {
    let (_, result) = get_by_number(
        CaseType::Constitutional,
        "2099헌바1",
        vec![sample_ok("detc-search-empty")],
    );
    assert_eq!(result.unwrap_err().code(), "not_found");
}

#[test]
fn no_match_in_an_incomplete_list_is_lookup_incomplete_without_candidates() {
    let list = prec_list(vec![prec_row("1", "2021두553640")], 150);
    let (client, result) = get_by_number(CaseType::Court, "2021두55364", vec![json_ok(&list)]);
    let error = result.unwrap_err();

    assert_eq!(error.code(), "lookup_incomplete");
    match error {
        Error::CaseLookupIncomplete {
            number,
            collection,
            rows,
            candidates,
        } => {
            assert_eq!(number, "2021두55364");
            assert_eq!(collection, "prec");
            assert_eq!(rows, 1);
            assert!(candidates.is_empty());
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(requests(client.transport()).len(), 1);
}

#[test]
fn one_match_in_an_incomplete_list_is_lookup_incomplete_with_that_candidate() {
    let list = prec_list(
        vec![prec_row("618305", "2021두55364"), prec_row("2", "다른번호")],
        150,
    );
    let (client, result) = get_by_number(CaseType::Court, "2021두55364", vec![json_ok(&list)]);
    match result.unwrap_err() {
        Error::CaseLookupIncomplete {
            rows, candidates, ..
        } => {
            assert_eq!(rows, 2);
            assert_eq!(candidates.len(), 1);
            assert_eq!(candidates[0].id, "618305");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(requests(client.transport()).len(), 1);
}

#[test]
fn constitutional_incomplete_names_the_detc_collection() {
    let mut body: Value =
        serde_json::from_str(&sample("law-samples/detc-search-nb.response.json")).unwrap();
    body["DetcSearch"]["totalCnt"] = json!("120");
    body["DetcSearch"]["Detc"]["사건번호"] = json!("2009헌바1469");
    let (_, result) = get_by_number(
        CaseType::Constitutional,
        "2009헌바146",
        vec![json_ok(&body.to_string())],
    );
    match result.unwrap_err() {
        Error::CaseLookupIncomplete {
            collection,
            candidates,
            ..
        } => {
            assert_eq!(collection, "detc");
            assert!(candidates.is_empty());
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn invalid_number_or_max_chars_send_no_request() {
    let client = client(FakeTransport::new(vec![]));
    let error = client
        .case_get_by_number(CaseType::Court, "  ", 10, 0)
        .unwrap_err();
    assert_eq!(invalid_argument(error), "--number");
    let error = client
        .case_get_by_number(CaseType::Court, "2021두55364", 0, 0)
        .unwrap_err();
    assert_eq!(invalid_argument(error), "--max-chars");
    assert!(requests(client.transport()).is_empty());
}

#[test]
fn number_lookup_auth_failure_is_source_auth_after_one_request() {
    let (client, result) = get_by_number(
        CaseType::Court,
        "2021두55364",
        vec![sample_ok("error-auth-failed")],
    );
    assert!(matches!(result.unwrap_err(), Error::SourceAuth { .. }));
    assert_eq!(requests(client.transport()).len(), 1);
}

// ---------- 보안·검토 보완 ----------

const BAD_IDS: [&str; 3] = ["1;x", "12 3", "12345678901"];

#[test]
fn list_row_with_a_non_numeric_or_long_id_is_unexpected_structure() {
    for bad in BAD_IDS {
        let list = prec_list(vec![prec_row(bad, "2021두55364")], 1);
        let client = client(FakeTransport::new(vec![json_ok(&list)]));
        let error = client
            .case_search(CaseType::Court, "x", CaseScope::Name, 1, 10)
            .unwrap_err();
        assert_unexpected_structure(error);
    }
}

#[test]
fn number_lookup_never_sends_a_body_request_for_a_bad_id() {
    for bad in BAD_IDS {
        let list = prec_list(vec![prec_row(bad, "2021두55364")], 1);
        let (client, result) = get_by_number(CaseType::Court, "2021두55364", vec![json_ok(&list)]);
        assert_unexpected_structure(result.unwrap_err());
        assert_eq!(requests(client.transport()).len(), 1, "{bad}");
    }
}

#[test]
fn body_with_a_bad_id_is_unexpected_structure() {
    for bad in BAD_IDS {
        let body = prec_body_with("판례정보일련번호", Some(json!(bad)));
        let (_, result) = get_by_id(CaseType::Court, "1", json_ok(&body), 1000, 0);
        assert_unexpected_structure(result.unwrap_err());
    }
}

#[test]
fn more_rows_than_total_is_unexpected_structure() {
    let list = prec_list(
        vec![prec_row("1", "2021두55364"), prec_row("2", "2021두55364")],
        1,
    );
    let (client, result) = get_by_number(CaseType::Court, "2021두55364", vec![json_ok(&list)]);
    assert_unexpected_structure(result.unwrap_err());
    assert_eq!(requests(client.transport()).len(), 1);
}

fn holdings_of(raw: &str) -> Value {
    let body = prec_body_with("판시사항", Some(json!(raw)));
    get_by_id(CaseType::Court, "1", json_ok(&body), 1000, 0)
        .1
        .unwrap()["holdings"]["text"]
        .clone()
}

#[test]
fn cleanup_keeps_everything_except_br_tags_and_blank_space() {
    // 다른 태그와 HTML 엔티티, 닫히지 않은 `<`는 바꾸지 않는다.
    assert_eq!(holdings_of("a<b>굵게</b> c"), json!("a<b>굵게</b> c"));
    assert_eq!(holdings_of("1 < 2 <br/> 3"), json!("1 < 2\n3"));
    assert_eq!(
        holdings_of("a&nbsp;b &lt;br/&gt;"),
        json!("a&nbsp;b &lt;br/&gt;")
    );
    assert_eq!(holdings_of("x <br"), json!("x <br"));
    assert_eq!(holdings_of("<"), json!("<"));
    assert_eq!(holdings_of("x<brx>y"), json!("x<brx>y"));
    assert_eq!(holdings_of("x<br\n/>y"), json!("x\ny"));
    // 슬래시 뒤 공백은 줄바꿈 태그로 본다.
    assert_eq!(holdings_of("x<br/ >y"), json!("x\ny"));
}

#[test]
fn number_lookup_body_with_law_key_is_not_found() {
    let list = prec_list(vec![prec_row("618305", "2021두55364")], 1);
    let (client, result) = get_by_number(
        CaseType::Court,
        "2021두55364",
        vec![json_ok(&list), sample_ok("prec-get-missing")],
    );
    match result.unwrap_err() {
        Error::NotFound {
            target: NotFoundTarget::CaseId { id, .. },
        } => assert_eq!(id, "618305"),
        other => panic!("{other:?}"),
    }
    assert_eq!(requests(client.transport()).len(), 2);
}

#[test]
fn number_lookup_body_with_wrong_structure_is_unexpected_structure() {
    let list = prec_list(vec![prec_row("618305", "2021두55364")], 1);
    let (_, result) = get_by_number(
        CaseType::Court,
        "2021두55364",
        vec![json_ok(&list), json_ok("{\"Other\": {}}")],
    );
    assert_unexpected_structure(result.unwrap_err());
}

#[test]
fn echoed_key_in_the_number_list_is_rejected_before_the_body_request() {
    let mut row = prec_row("618305", "2021두55364");
    row["사건명"] = json!(format!("취소{OC}"));
    let list = prec_list(vec![row], 1);
    let (client, result) = get_by_number(CaseType::Court, "2021두55364", vec![json_ok(&list)]);
    assert_unexpected_structure(result.unwrap_err());
    assert_eq!(requests(client.transport()).len(), 1);
}

#[test]
fn number_lookup_offset_with_not_provided_full_text_is_invalid_argument() {
    let list = prec_list(vec![prec_row("618305", "2021두55364")], 1);
    let body = prec_body_with("판례내용", None);
    let client = client(FakeTransport::new(vec![json_ok(&list), json_ok(&body)]));
    let error = client
        .case_get_by_number(CaseType::Court, "2021두55364", 10, 5)
        .unwrap_err();
    assert_eq!(invalid_argument(error), "--offset");
}

#[test]
fn case_type_as_str_matches_the_serialized_name() {
    for case_type in [CaseType::Court, CaseType::Constitutional] {
        assert_eq!(
            serde_json::to_value(case_type).unwrap(),
            json!(case_type.as_str())
        );
    }
}

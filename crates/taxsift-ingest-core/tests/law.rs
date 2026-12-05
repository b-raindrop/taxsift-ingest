mod support;

use std::time::Duration;

use serde_json::{Value, json};
use support::{FakeTransport, MockServer, assert_matches_schema_def, response, sample};
use taxsift_ingest_core::config::{LawOc, resolve_law_oc};
use taxsift_ingest_core::http::{Request, TransportError, UreqTransport};
use taxsift_ingest_core::law::{BASE_URL, LawClient, LawPart, jo, parse_article};
use taxsift_ingest_core::model::FullTextStatus;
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

fn fixture(name: &str) -> String {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/law")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn param<'a>(request: &'a Request, key: &str) -> Option<&'a str> {
    request
        .query
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

/// 모든 요청이 OC를 query로만 보냈고, URL과 Debug에는 값이 없다.
fn assert_oc_only_as_query(fake: &FakeTransport) {
    for request in fake.requests.borrow().iter() {
        assert_eq!(param(request, "OC"), Some(OC));
        assert_eq!(param(request, "type"), Some("JSON"));
        assert!(!request.url.contains(OC), "{}", request.url);
        assert!(!format!("{request:?}").contains(OC));
    }
}

fn requests(fake: &FakeTransport) -> Vec<Request> {
    fake.requests.borrow().clone()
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

// ---------- 검색 ----------

fn search_sample_client() -> LawClient<FakeTransport> {
    client(FakeTransport::new(vec![json_ok(&sample(
        "law-samples/search-law.response.json",
    ))]))
}

#[test]
fn search_sample_returns_three_laws_in_source_order() {
    let result = search_sample_client()
        .search("상속세 및 증여세법", 1, 10)
        .unwrap();

    let names: Vec<&str> = result.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "상속세 및 증여세법",
            "상속세 및 증여세법 시행령",
            "상속세 및 증여세법 시행규칙"
        ]
    );
    let ids: Vec<&str> = result.items.iter().map(|i| i.law_id.as_str()).collect();
    assert_eq!(ids, ["001561", "003814", "007388"]);
}

#[test]
fn search_item_maps_fields_from_the_first_sample_row() {
    let result = search_sample_client()
        .search("상속세 및 증여세법", 1, 10)
        .unwrap();
    let item = serde_json::to_value(&result.items[0]).unwrap();

    assert_eq!(
        item,
        json!({
            "law_id": "001561",
            "law_serial_no": "276123",
            "law_key": null,
            "name": "상속세 및 증여세법",
            "short_name": null,
            "law_kind": "법률",
            "promulgation_date": {"value": "2025-10-01", "raw": "20251001"},
            "promulgation_no": "21065",
            "effective_date": {"value": "2026-01-02", "raw": "20260102"},
            "revision_type": "타법개정",
            "status": "현행",
            "ministry": {"code": "1053000", "name": "재정경제부"}
        })
    );
}

#[test]
fn search_keeps_leading_zeros_of_promulgation_no() {
    let result = search_sample_client()
        .search("상속세 및 증여세법", 1, 10)
        .unwrap();

    assert_eq!(result.items[2].promulgation_no, "00015");
}

#[test]
fn search_items_match_law_version_schema() {
    let result = search_sample_client()
        .search("상속세 및 증여세법", 1, 10)
        .unwrap();

    for item in &result.items {
        assert_matches_schema_def(&serde_json::to_value(item).unwrap(), "law_version");
    }
    assert_matches_schema_def(
        &serde_json::to_value(&result.pagination).unwrap(),
        "pagination",
    );
}

#[test]
fn search_pagination_total_comes_from_total_cnt() {
    let result = search_sample_client()
        .search("상속세 및 증여세법", 1, 10)
        .unwrap();

    assert_eq!(result.pagination.total, Some(3));
    assert_eq!(result.pagination.returned, 3);
    assert_eq!(result.pagination.has_more, Some(false));
    assert_eq!(result.pagination.next_page, None);
}

#[test]
fn search_sends_target_query_display_page_with_oc_as_query_param() {
    let client = search_sample_client();
    client.search("상속세 및 증여세법", 2, 30).unwrap();

    let sent = requests(client.transport());
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].url, format!("{BASE}/DRF/lawSearch.do"));
    assert_eq!(param(&sent[0], "target"), Some("law"));
    assert_eq!(param(&sent[0], "query"), Some("상속세 및 증여세법"));
    assert_eq!(param(&sent[0], "display"), Some("30"));
    assert_eq!(param(&sent[0], "page"), Some("2"));
}

#[test]
fn search_request_never_leaks_oc_into_url_or_debug() {
    let client = search_sample_client();
    client.search("상속세", 1, 10).unwrap();

    assert_oc_only_as_query(client.transport());
}

#[test]
fn search_without_law_key_and_zero_total_returns_empty_items() {
    let client = client(FakeTransport::new(vec![json_ok(&sample(
        "law-samples/search-law-empty.response.json",
    ))]));

    let result = client.search("zqxjv존재하지않는법령", 1, 10).unwrap();

    assert!(result.items.is_empty());
    assert_eq!(result.pagination.total, Some(0));
    assert_eq!(result.pagination.has_more, Some(false));
}

#[test]
fn search_single_object_law_is_treated_as_one_item() {
    let mut body: Value =
        serde_json::from_str(&sample("law-samples/search-law.response.json")).unwrap();
    let first = body["LawSearch"]["law"][0].clone();
    body["LawSearch"]["law"] = first;
    body["LawSearch"]["totalCnt"] = json!("1");
    let client = client(FakeTransport::new(vec![json_ok(&body.to_string())]));

    let result = client.search("상속세", 1, 10).unwrap();

    assert_eq!(result.items.len(), 1);
    assert_eq!(result.items[0].law_id, "001561");
}

#[test]
fn search_nonempty_short_name_is_kept() {
    let mut body: Value =
        serde_json::from_str(&sample("law-samples/search-law.response.json")).unwrap();
    body["LawSearch"]["law"][0]["법령약칭명"] = json!("상증세법");
    let client = client(FakeTransport::new(vec![json_ok(&body.to_string())]));

    let result = client.search("상속세", 1, 10).unwrap();

    assert_eq!(result.items[0].short_name.as_deref(), Some("상증세법"));
}

#[test]
fn search_without_law_key_but_positive_total_is_unexpected_structure() {
    let body = json!({"LawSearch": {"totalCnt": "5", "page": "1"}});
    let client = client(FakeTransport::json(&body.to_string()));

    assert_unexpected_structure(client.search("상속세", 1, 10).unwrap_err());
}

#[test]
fn search_row_missing_law_id_is_unexpected_structure() {
    let mut body: Value =
        serde_json::from_str(&sample("law-samples/search-law.response.json")).unwrap();
    body["LawSearch"]["law"][1]
        .as_object_mut()
        .unwrap()
        .remove("법령ID");
    let client = client(FakeTransport::json(&body.to_string()));

    assert_unexpected_structure(client.search("상속세", 1, 10).unwrap_err());
}

// ---------- 전문(현행) ----------

/// 현행 전문 요청 뒤, 법령일련번호를 찾는 현행 시행본 목록(`LID`, `nw=3`) 요청이 이어진다.
fn current_get_client() -> LawClient<FakeTransport> {
    client(FakeTransport::new(vec![
        json_ok(&sample("law-samples/get-eflaw-id.response.json")),
        json_ok(&fixture("eflaw-lid-001561.json")),
    ]))
}

#[test]
fn get_current_maps_basic_info_to_law_version() {
    let doc = current_get_client().get("001561", None, &[]).unwrap();

    assert_eq!(
        serde_json::to_value(&doc.law).unwrap(),
        json!({
            "law_id": "001561",
            "law_serial_no": "276123",
            "law_key": "0015612025100121065",
            "name": "상속세 및 증여세법",
            "short_name": null,
            "law_kind": "법률",
            "promulgation_date": {"value": "2025-10-01", "raw": "20251001"},
            "promulgation_no": "21065",
            "effective_date": {"value": "2026-01-02", "raw": "20260102"},
            "revision_type": "타법개정",
            "status": null,
            "ministry": {"code": "1053000", "name": "재정경제부"}
        })
    );
}

#[test]
fn get_current_law_version_matches_schema() {
    let doc = current_get_client().get("001561", None, &[]).unwrap();

    assert_matches_schema_def(&serde_json::to_value(&doc.law).unwrap(), "law_version");
}

#[test]
fn get_current_text_joins_chapter_article_clause_item_and_sub_item_lines() {
    let doc = current_get_client().get("001561", None, &[]).unwrap();

    let lines: Vec<&str> = doc.text.lines().collect();
    assert_eq!(lines[0], "제1장 총칙 <개정 2010.1.1>");
    assert_eq!(
        lines[1],
        "제1조(목적) 이 법은 상속세 및 증여세의 과세(課稅) 요건과 절차를 규정함으로써 상속세 및 증여세의 공정한 과세, 납세의무의 적정한 이행 확보 및 재정수입의 원활한 조달에 이바지함을 목적으로 한다."
    );
    assert_eq!(
        lines[2],
        "제2조(정의) 이 법에서 사용하는 용어의 뜻은 다음과 같다. <개정 2020.12.22>"
    );
    assert_eq!(
        lines[3],
        "1. \"상속\"이란 「민법」 제5편에 따른 상속을 말하며, 다음 각 목의 것을 포함한다."
    );
    assert_eq!(lines[4], "가. 유증(遺贈)");
}

#[test]
fn get_current_text_excludes_addenda_and_revision_notes() {
    let doc = current_get_client().get("001561", None, &[]).unwrap();

    assert!(!doc.text.contains("(생략)"));
}

#[test]
fn get_current_requests_eflaw_by_id_then_looks_up_serial_no() {
    let client = current_get_client();
    client.get("001561", None, &[]).unwrap();

    let fake = client.transport();
    let sent = requests(fake);
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].url, format!("{BASE}/DRF/lawService.do"));
    assert_eq!(param(&sent[0], "target"), Some("eflaw"));
    assert_eq!(param(&sent[0], "ID"), Some("001561"));
    assert_eq!(param(&sent[0], "MST"), None);
    assert_eq!(sent[1].url, format!("{BASE}/DRF/lawSearch.do"));
    assert_eq!(param(&sent[1], "target"), Some("eflaw"));
    assert_eq!(param(&sent[1], "LID"), Some("001561"));
    assert_eq!(param(&sent[1], "query"), None);
    assert_eq!(param(&sent[1], "nw"), Some("3"));
    assert_eq!(param(&sent[1], "display"), Some("100"));
    assert_oc_only_as_query(fake);
}

#[test]
fn get_current_without_matching_current_row_is_unexpected_structure() {
    // 시행일자 20240101 행만 있다. 현행 전문의 시행일자 20260102와 같은 행이 없다.
    let mut list: Value = serde_json::from_str(&fixture("eflaw-lid-001561.json")).unwrap();
    list["LawSearch"]["law"] = json!([list["LawSearch"]["law"][1].clone()]);
    list["LawSearch"]["totalCnt"] = json!("1");
    let client = client(FakeTransport::new(vec![
        json_ok(&sample("law-samples/get-eflaw-id.response.json")),
        json_ok(&list.to_string()),
    ]));

    assert_unexpected_structure(client.get("001561", None, &[]).unwrap_err());
}

#[test]
fn get_missing_law_id_is_not_found_law() {
    let client = client(FakeTransport::json(&sample(
        "law-samples/get-law-missing-id.response.json",
    )));

    let error = client.get("999999", None, &[]).unwrap_err();

    assert!(
        matches!(&error, Error::NotFound { target: NotFoundTarget::Law { law_id } } if law_id == "999999"),
        "{error:?}"
    );
}

#[test]
fn get_response_without_basic_info_is_unexpected_structure() {
    let client = client(FakeTransport::json(
        r#"{"법령": {"법령키": "x", "조문": {"조문단위": []}}}"#,
    ));

    assert_unexpected_structure(client.get("001561", None, &[]).unwrap_err());
}

// ---------- 시행본 선택(as_of) ----------

/// 시행본 목록(`LID`) → 선택한 시행본 전문. 현행 전문은 요청하지 않는다(#69).
fn as_of_get_client(list_pages: Vec<String>) -> LawClient<FakeTransport> {
    as_of_get_client_with_doc(
        list_pages,
        sample("law-samples/get-eflaw-mst-efyd.response.json"),
    )
}

fn as_of_get_client_with_doc(
    list_pages: Vec<String>,
    selected_doc: String,
) -> LawClient<FakeTransport> {
    let mut responses: Vec<_> = list_pages.iter().map(|p| json_ok(p)).collect();
    responses.push(json_ok(&selected_doc));
    client(FakeTransport::new(responses))
}

/// 2023-01-01 시행본 표본의 `기본정보.시행일자`를 바꾼 응답. 다른 시행본을 고른 테스트에서 선택과 응답을 맞춘다.
fn selected_doc_effective_on(effective: &str) -> String {
    let mut doc: Value =
        serde_json::from_str(&sample("law-samples/get-eflaw-mst-efyd.response.json")).unwrap();
    doc["법령"]["기본정보"]["시행일자"] = json!(effective);
    doc.to_string()
}

#[test]
fn get_as_of_picks_latest_version_effective_on_or_before_the_date() {
    let client = as_of_get_client_with_doc(
        vec![fixture("eflaw-lid-001561.json")],
        selected_doc_effective_on("20240101"),
    );

    let doc = client.get("001561", Some("2025-01-01"), &[]).unwrap();

    let sent = requests(client.transport());
    let last = sent.last().unwrap();
    assert_eq!(param(last, "target"), Some("eflaw"));
    assert_eq!(param(last, "MST"), Some("262111"));
    assert_eq!(param(last, "efYd"), Some("20240101"));
    assert_eq!(param(last, "ID"), None);
    assert_eq!(doc.law.law_serial_no, "262111");
}

#[test]
fn get_as_of_equal_to_effective_date_selects_that_version() {
    let client = as_of_get_client(vec![fixture("eflaw-lid-001561.json")]);

    client.get("001561", Some("2023-01-01"), &[]).unwrap();

    let sent = requests(client.transport());
    assert_eq!(param(sent.last().unwrap(), "MST"), Some("247439"));
    assert_eq!(param(sent.last().unwrap(), "efYd"), Some("20230101"));
}

#[test]
fn get_as_of_version_list_row_of_another_law_is_unexpected_structure() {
    // LID로 걸렀는데 다른 법령(003814)의 행이 오면 원천이 요청대로 처리하지 않은 것이다. 그 행을 건너뛰어 고르지 않는다.
    let mut list: Value = serde_json::from_str(&fixture("eflaw-lid-001561.json")).unwrap();
    list["LawSearch"]["law"][1]["법령ID"] = json!("003814");
    let client = as_of_get_client(vec![list.to_string()]);

    assert_unexpected_structure(client.get("001561", Some("2023-06-01"), &[]).unwrap_err());
    assert_eq!(requests(client.transport()).len(), 1);
}

#[test]
fn get_as_of_of_a_missing_law_id_is_not_found_law_after_one_request() {
    // 현행 전문을 먼저 읽지 않으므로 없는 법령ID는 시행본 목록이 0건인 것으로 안다(law versions와 같다).
    let client = as_of_get_client(vec![sample(
        "law-samples/versions-eflaw-lid-missing.response.json",
    )]);

    let error = client.get("999999", Some("2023-06-01"), &[]).unwrap_err();

    assert!(
        matches!(&error, Error::NotFound { target: NotFoundTarget::Law { law_id } } if law_id == "999999"),
        "{error:?}"
    );
    assert_eq!(requests(client.transport()).len(), 1);
}

#[test]
fn get_as_of_document_uses_selected_serial_no_and_response_dates() {
    let client = as_of_get_client(vec![fixture("eflaw-lid-001561.json")]);

    let doc = client.get("001561", Some("2023-06-01"), &[]).unwrap();

    assert_eq!(doc.law.law_serial_no, "247439");
    assert_eq!(doc.law.law_key.as_deref(), Some("0015612022123119195"));
    assert_eq!(doc.law.effective_date.raw, "20230101");
    assert_eq!(doc.law.promulgation_date.raw, "20221231");
    assert_eq!(doc.law.promulgation_no, "19195");
    assert_eq!(doc.law.status, None);
    assert_matches_schema_def(&serde_json::to_value(&doc.law).unwrap(), "law_version");
}

#[test]
fn get_as_of_request_sequence_is_version_list_by_law_id_then_selected_doc() {
    let client = as_of_get_client(vec![fixture("eflaw-lid-001561.json")]);
    client.get("001561", Some("2023-06-01"), &[]).unwrap();

    let fake = client.transport();
    let sent = requests(fake);
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].url, format!("{BASE}/DRF/lawSearch.do"));
    assert_eq!(param(&sent[0], "target"), Some("eflaw"));
    assert_eq!(param(&sent[0], "LID"), Some("001561"));
    assert_eq!(param(&sent[0], "query"), None);
    assert_eq!(param(&sent[0], "nw"), Some("1,2,3"));
    assert_eq!(param(&sent[0], "display"), Some("100"));
    assert_eq!(param(&sent[0], "page"), Some("1"));
    assert_eq!(sent[1].url, format!("{BASE}/DRF/lawService.do"));
    assert_eq!(param(&sent[1], "MST"), Some("247439"));
    assert_eq!(param(&sent[1], "ID"), None);
    assert_oc_only_as_query(fake);
}

#[test]
fn get_as_of_pages_through_version_list_until_total_is_seen() {
    let full: Value = serde_json::from_str(&fixture("eflaw-lid-001561.json")).unwrap();
    let rows = full["LawSearch"]["law"].as_array().unwrap().clone();
    let page = |rows: &[Value], n: &str| {
        json!({"LawSearch": {"totalCnt": "3", "page": n, "law": rows}}).to_string()
    };
    // 2023-06-01 이하 시행본(247439)은 둘째 쪽에만 있다.
    let client = as_of_get_client(vec![page(&rows[..2], "1"), page(&rows[2..], "2")]);

    client.get("001561", Some("2023-06-01"), &[]).unwrap();

    let sent = requests(client.transport());
    assert_eq!(sent.len(), 3);
    assert_eq!(param(&sent[0], "page"), Some("1"));
    assert_eq!(param(&sent[1], "page"), Some("2"));
    assert_eq!(param(&sent[2], "MST"), Some("247439"));
}

#[test]
fn get_as_of_before_first_version_is_not_found_version() {
    let client = as_of_get_client(vec![fixture("eflaw-lid-001561.json")]);

    let error = client.get("001561", Some("2022-12-31"), &[]).unwrap_err();

    assert!(
        matches!(
            &error,
            Error::NotFound { target: NotFoundTarget::Version { law_id, as_of } }
                if law_id == "001561" && as_of == "2022-12-31"
        ),
        "{error:?}"
    );
}

/// 시행본 목록 행(법령ID 001561). 목록 fixture의 247439 행에서 일련번호·시행일자·공포일자·공포번호만 바꾼다.
fn version_row(serial_no: &str, effective: &str, promulgated: &str, number: &str) -> Value {
    let full: Value = serde_json::from_str(&fixture("eflaw-lid-001561.json")).unwrap();
    let mut row = full["LawSearch"]["law"][2].clone();
    row["법령일련번호"] = json!(serial_no);
    row["시행일자"] = json!(effective);
    row["공포일자"] = json!(promulgated);
    row["공포번호"] = json!(number);
    row
}

/// 같은 행들을 원래 순서와 뒤집은 순서로 담은 두 목록 응답.
fn both_orders(rows: Vec<Value>) -> [String; 2] {
    let total = rows.len().to_string();
    let mut reversed = rows.clone();
    reversed.reverse();
    [
        json!({"LawSearch": {"totalCnt": total, "law": rows}}).to_string(),
        json!({"LawSearch": {"totalCnt": total, "law": reversed}}).to_string(),
    ]
}

#[test]
fn get_as_of_same_effective_date_picks_the_latest_promulgation_in_any_order() {
    // 실측(#65): 상속세 및 증여세법의 시행일 20230101 행은 247439(2022-12-31 공포)와 237879(2021-12-21 공포)다.
    for list in both_orders(vec![
        version_row("237879", "20230101", "20211221", "18591"),
        version_row("247439", "20230101", "20221231", "19195"),
    ]) {
        let client = as_of_get_client(vec![list]);

        client.get("001561", Some("2023-06-01"), &[]).unwrap();

        let sent = requests(client.transport());
        assert_eq!(param(sent.last().unwrap(), "MST"), Some("247439"));
        assert_eq!(param(sent.last().unwrap(), "efYd"), Some("20230101"));
    }
}

#[test]
fn get_as_of_same_effective_and_promulgation_date_picks_the_larger_promulgation_number() {
    // 실측(#65)에서는 개별소비세법 시행일 20260424가 이런 날이다(공포일자 같음, 공포번호 21206·21216). 여기서는 001561 행으로 같은 모양을 만든다.
    for list in both_orders(vec![
        version_row("247439", "20230101", "20221231", "19195"),
        version_row("247438", "20230101", "20221231", "19190"),
    ]) {
        let client = as_of_get_client(vec![list]);

        client.get("001561", Some("2023-06-01"), &[]).unwrap();

        let sent = requests(client.transport());
        assert_eq!(param(sent.last().unwrap(), "MST"), Some("247439"));
    }
}

#[test]
fn get_as_of_same_effective_date_that_cannot_be_ordered_is_unexpected_structure() {
    // 같은 시행일자 행 가운데 하나라도 공포일자·공포번호가 없거나 형식이 다르거나, 가장 늦은 값이 둘이면 고르지 않는다.
    let mut without_number = version_row("247440", "20230101", "20221231", "");
    without_number.as_object_mut().unwrap().remove("공포번호");
    let cases = [
        (
            "같은 공포일자·공포번호",
            vec![version_row("247440", "20230101", "20221231", "19195")],
        ),
        (
            "빈 공포일자",
            vec![version_row("247440", "20230101", "", "19196")],
        ),
        (
            "8자리가 아닌 공포일자",
            vec![version_row("247440", "20230101", "2022123", "19196")],
        ),
        ("공포번호 키 없음", vec![without_number]),
        (
            "숫자가 아닌 공포번호",
            vec![version_row("247440", "20230101", "20221231", "19A95")],
        ),
        (
            "u64를 넘는 공포번호",
            vec![version_row(
                "247440",
                "20230101",
                "20221231",
                "99999999999999999999",
            )],
        ),
        (
            "세 행 가운데 하나만 공포번호가 틀림",
            vec![
                version_row("237879", "20230101", "20211221", "18591"),
                version_row("247440", "20230101", "20201231", "x"),
            ],
        ),
    ];
    for (label, others) in cases {
        let mut rows = vec![version_row("247439", "20230101", "20221231", "19195")];
        rows.extend(others);
        for list in both_orders(rows) {
            let client = as_of_get_client(vec![list]);

            let error = client.get("001561", Some("2023-06-01"), &[]).unwrap_err();

            assert!(
                matches!(
                    error,
                    Error::SourceFormat {
                        reason: FormatReason::UnexpectedStructure,
                        ..
                    }
                ),
                "{label}: {error:?}"
            );
        }
    }
}

#[test]
fn get_as_of_identical_repeated_row_is_one_version_not_a_tie() {
    // 완전히 같은 행이 두 번 오면 한 시행본이다(`law versions`와 같은 규칙). 동점으로 보지 않는다.
    let latest = version_row("247439", "20230101", "20221231", "19195");
    let rows = [
        latest.clone(),
        version_row("237879", "20230101", "20211221", "18591"),
        latest,
    ];
    let client = as_of_get_client(vec![list_page("2", &rows)]);

    client.get("001561", Some("2023-06-01"), &[]).unwrap();

    let sent = requests(client.transport());
    assert_eq!(param(sent.last().unwrap(), "MST"), Some("247439"));
}

#[test]
fn get_as_of_empty_object_response_is_not_found_version() {
    let client = client(FakeTransport::new(vec![
        json_ok(&fixture("eflaw-lid-001561.json")),
        json_ok(&sample(
            "law-samples/article-eflaw-id-efyd-empty.response.json",
        )),
    ]));

    let error = client.get("001561", Some("2023-06-01"), &[]).unwrap_err();

    assert!(
        matches!(&error, Error::NotFound { target: NotFoundTarget::Version { as_of, .. } } if as_of == "2023-06-01"),
        "{error:?}"
    );
}

#[test]
fn get_as_of_html_page_for_selected_version_is_not_json() {
    let client = client(FakeTransport::new(vec![
        json_ok(&fixture("eflaw-lid-001561.json")),
        Ok(response(
            200,
            Some("text/html;charset=UTF-8"),
            &sample("law-samples/error-html-page.response.html"),
        )),
    ]));

    let error = client.get("001561", Some("2023-06-01"), &[]).unwrap_err();

    assert!(
        matches!(
            error,
            Error::SourceFormat {
                reason: FormatReason::NotJson,
                ..
            }
        ),
        "{error:?}"
    );
}

// ---------- 조문 ----------

/// `get-eflaw-id` 표본(조문 4건만 남음)에 제18조의2 단위를 덧붙인 현행 전문. 직접 만든 값이다.
fn full_text_with_article_18_2() -> String {
    let mut full: Value =
        serde_json::from_str(&sample("law-samples/get-eflaw-id.response.json")).unwrap();
    let article: Value =
        serde_json::from_str(&sample("law-samples/article-law-id-jo.response.json")).unwrap();
    let unit = article["법령"]["조문"]["조문단위"].clone();
    full["법령"]["조문"]["조문단위"]
        .as_array_mut()
        .unwrap()
        .push(unit);
    full.to_string()
}

fn current_article_client(full: &str) -> LawClient<FakeTransport> {
    client(FakeTransport::new(vec![
        json_ok(full),
        json_ok(&fixture("eflaw-lid-001561.json")),
    ]))
}

#[test]
fn article_current_picks_branch_article_from_full_text() {
    let client = current_article_client(&full_text_with_article_18_2());

    let result = client.article("001561", "제18조의2", None).unwrap();

    let article = &result.article;
    assert_eq!(article.number, 18);
    assert_eq!(article.branch, Some(2));
    assert_eq!(article.label, "제18조의2");
    assert_eq!(article.jo, "001802");
    assert_eq!(article.title.as_deref(), Some("가업상속공제"));
    assert_eq!(article.effective_date.as_ref().unwrap().raw, "20251001");
    assert!(
        article
            .text
            .starts_with("제18조의2(가업상속공제)\n① 거주자의 사망으로")
    );
    // output-contract.md 7절은 2,754자라고 적었다. 22줄을 \n으로 이으면 2,753자이고(표본에서 따로 센 값),
    // 문서의 값은 마지막 줄 뒤 개행까지 센 것으로 보인다.
    assert_eq!(article.text.chars().count(), 2753);
    assert!(!article.text.ends_with('\n'));
    assert_eq!(result.law.law_serial_no, "276123");
    assert_eq!(result.law.effective_date.raw, "20260102");
}

#[test]
fn article_current_requests_full_text_by_id_without_jo() {
    let client = current_article_client(&full_text_with_article_18_2());
    client.article("001561", "18의2", None).unwrap();

    let fake = client.transport();
    let sent = requests(fake);
    assert_eq!(param(&sent[0], "target"), Some("eflaw"));
    assert_eq!(param(&sent[0], "ID"), Some("001561"));
    assert_eq!(param(&sent[0], "JO"), None);
    assert_oc_only_as_query(fake);
}

#[test]
fn article_current_without_branch_matches_article_one_of_the_sample() {
    let client = client(FakeTransport::new(vec![
        json_ok(&sample("law-samples/get-eflaw-id.response.json")),
        json_ok(&fixture("eflaw-lid-001561.json")),
    ]));

    let result = client.article("001561", "제1조", None).unwrap();

    // docs/architecture/output-examples/law-article.json과 같은 값.
    assert_eq!(
        serde_json::to_value(&result.article).unwrap(),
        json!({
            "number": 1,
            "branch": null,
            "label": "제1조",
            "jo": "000100",
            "title": "목적",
            "effective_date": {"value": "2026-01-02", "raw": "20260102"},
            "text": "제1조(목적) 이 법은 상속세 및 증여세의 과세(課稅) 요건과 절차를 규정함으로써 상속세 및 증여세의 공정한 과세, 납세의무의 적정한 이행 확보 및 재정수입의 원활한 조달에 이바지함을 목적으로 한다."
        })
    );
}

#[test]
fn article_current_ignores_chapter_row_with_same_number() {
    // 전문 행(제1장)도 조문번호가 "1"이다. 제1조는 조문 행이어야 한다.
    let client = client(FakeTransport::new(vec![
        json_ok(&sample("law-samples/get-eflaw-id.response.json")),
        json_ok(&fixture("eflaw-lid-001561.json")),
    ]));

    let result = client.article("001561", "1", None).unwrap();

    assert!(result.article.text.starts_with("제1조(목적)"));
}

#[test]
fn article_current_missing_in_full_text_is_not_found_article() {
    let client = current_article_client(&sample("law-samples/get-eflaw-id.response.json"));

    let error = client.article("001561", "제999조", None).unwrap_err();

    assert!(
        matches!(
            &error,
            Error::NotFound { target: NotFoundTarget::Article { law_id, article } }
                if law_id == "001561" && article == "제999조"
        ),
        "{error:?}"
    );
}

#[test]
fn article_current_does_not_match_branch_article_for_plain_number() {
    // 전문에는 제18조의2만 있고 제18조는 없다.
    let client = current_article_client(&full_text_with_article_18_2());

    let error = client.article("001561", "18", None).unwrap_err();

    assert!(matches!(
        error,
        Error::NotFound {
            target: NotFoundTarget::Article { .. }
        }
    ));
}

#[test]
fn article_current_missing_law_is_not_found_law() {
    let client = client(FakeTransport::json(&sample(
        "law-samples/get-law-missing-id.response.json",
    )));

    let error = client.article("999999", "1", None).unwrap_err();

    assert!(matches!(
        error,
        Error::NotFound {
            target: NotFoundTarget::Law { .. }
        }
    ));
}

fn as_of_article_client(article_response: &str) -> LawClient<FakeTransport> {
    client(FakeTransport::new(vec![
        json_ok(&fixture("eflaw-lid-001561.json")),
        json_ok(article_response),
    ]))
}

#[test]
fn article_as_of_sample_returns_the_2023_version_of_article_18_2() {
    let client = as_of_article_client(&sample(
        "law-samples/article-eflaw-mst-efyd-jo.response.json",
    ));

    let result = client
        .article("001561", "18의2", Some("2023-06-01"))
        .unwrap();

    assert_eq!(result.article.number, 18);
    assert_eq!(result.article.branch, Some(2));
    assert_eq!(result.article.jo, "001802");
    assert_eq!(result.article.label, "제18조의2");
    assert_eq!(
        result.article.effective_date.as_ref().unwrap().raw,
        "20230101"
    );
    assert!(result.article.text.starts_with("제18조의2(가업상속공제)\n"));
    assert_eq!(result.law.law_serial_no, "247439");
    assert_eq!(result.law.effective_date.raw, "20230101");
}

#[test]
fn article_as_of_requests_selected_version_with_jo() {
    let client = as_of_article_client(&sample(
        "law-samples/article-eflaw-mst-efyd-jo.response.json",
    ));
    client
        .article("001561", "18의2", Some("2023-06-01"))
        .unwrap();

    let fake = client.transport();
    let sent = requests(fake);
    assert_eq!(sent.len(), 2);
    let last = &sent[1];
    assert_eq!(last.url, format!("{BASE}/DRF/lawService.do"));
    assert_eq!(param(last, "target"), Some("eflaw"));
    assert_eq!(param(last, "MST"), Some("247439"));
    assert_eq!(param(last, "efYd"), Some("20230101"));
    assert_eq!(param(last, "JO"), Some("001802"));
    assert_oc_only_as_query(fake);
}

#[test]
fn article_as_of_result_matches_article_schema() {
    let client = as_of_article_client(&sample(
        "law-samples/article-eflaw-mst-efyd-jo.response.json",
    ));
    let result = client
        .article("001561", "제18조의2", Some("2023-06-01"))
        .unwrap();

    let mut envelope: Value =
        serde_json::from_str(&sample("output-examples/law-article.json")).unwrap();
    envelope["law"] = serde_json::to_value(&result.law).unwrap();
    envelope["article"] = serde_json::to_value(&result.article).unwrap();
    assert_matches_schema_def(&envelope, "law_article_result");
}

#[test]
fn article_as_of_returning_a_different_article_is_unexpected_structure() {
    // 제19조를 요청했는데 원천이 제18조의2를 돌려준다.
    let client = as_of_article_client(&sample(
        "law-samples/article-eflaw-mst-efyd-jo.response.json",
    ));

    let error = client
        .article("001561", "19", Some("2023-06-01"))
        .unwrap_err();

    assert_unexpected_structure(error);
}

#[test]
fn article_as_of_response_without_article_key_is_not_found_article() {
    // 표본은 현행(20251001) 응답이다. 선택한 2023-01-01 시행본의 응답이 되도록 시행일자만 맞춘다.
    let mut missing: Value =
        serde_json::from_str(&sample("law-samples/article-law-missing-jo.response.json")).unwrap();
    missing["법령"]["기본정보"]["시행일자"] = json!("20230101");
    let client = as_of_article_client(&missing.to_string());

    let error = client
        .article("001561", "999", Some("2023-06-01"))
        .unwrap_err();

    assert!(
        matches!(
            &error,
            Error::NotFound { target: NotFoundTarget::Article { article, .. } } if article == "999"
        ),
        "{error:?}"
    );
}

#[test]
fn article_as_of_before_first_version_is_not_found_version() {
    let client = client(FakeTransport::new(vec![json_ok(&fixture(
        "eflaw-lid-001561.json",
    ))]));

    let error = client
        .article("001561", "18의2", Some("2020-01-01"))
        .unwrap_err();

    assert!(matches!(
        error,
        Error::NotFound {
            target: NotFoundTarget::Version { .. }
        }
    ));
}

// ---------- 본문 조립 ----------

fn text_shapes_document() -> taxsift_ingest_core::law::LawDocument {
    let client = client(FakeTransport::new(vec![
        json_ok(&fixture("text-shapes.json")),
        json_ok(
            &json!({"LawSearch": {"totalCnt": "1", "law": [{
                "현행연혁코드": "현행", "법령일련번호": "900001", "법령명한글": "가상 법령",
                "법령구분명": "법률", "공포번호": "00001", "제개정구분명": "제정",
                "법령ID": "009999", "시행일자": "20200101", "공포일자": "20200101",
                "법령약칭명": "가상법"
            }]}})
            .to_string(),
        ),
    ]));
    client.get("009999", None, &[]).unwrap()
}

#[test]
fn text_assembly_handles_every_array_object_and_absent_shape() {
    let doc = text_shapes_document();

    let expected = [
        "제1장 총칙",
        "제1조(첫째) 본문",
        "둘째 줄",
        "① 항1",
        "1. 호1",
        "가. 목1",
        "나. 목2a",
        "다. 목2b",
        "② 항2",
        "제2조(둘째)",
        "1. 호 단독",
        "가. 단일 목",
        "제3조 삭제",
        "제4조의2(형제 목)",
        "① x",
        "1. y",
        "가. z",
    ]
    .join("\n");
    assert_eq!(doc.text, expected);
}

#[test]
fn text_assembly_excludes_addenda_amendment_text_and_reasons() {
    let doc = text_shapes_document();

    for excluded in ["부칙 제외 문구", "개정문 제외 문구", "제개정이유 제외 문구"]
    {
        assert!(!doc.text.contains(excluded), "{excluded}");
    }
}

#[test]
fn text_shapes_law_version_uses_short_name_and_ministry_object() {
    let doc = text_shapes_document();

    assert_eq!(doc.law.short_name.as_deref(), Some("가상법"));
    assert_eq!(doc.law.ministry.as_ref().unwrap().code, "1000000");
    assert_eq!(
        doc.law.ministry.as_ref().unwrap().name.as_deref(),
        Some("가상부")
    );
}

// ---------- 오류 판정 ----------

fn search_error(
    responses: Vec<Result<taxsift_ingest_core::http::Response, TransportError>>,
) -> Error {
    client(FakeTransport::new(responses))
        .search("상속세", 1, 10)
        .unwrap_err()
}

#[test]
fn transport_failure_is_network_error_for_law() {
    let error = search_error(vec![Err(TransportError::Timeout)]);

    assert!(
        matches!(
            error,
            Error::Network {
                system: Source::Law,
                reason: TransportError::Timeout
            }
        ),
        "{error:?}"
    );
}

#[test]
fn non_2xx_status_is_source_format_http_status() {
    let error = search_error(vec![Ok(response(500, Some("text/plain"), "oops"))]);

    assert!(
        matches!(
            error,
            Error::SourceFormat {
                system: Source::Law,
                http_status: Some(500),
                reason: FormatReason::HttpStatus,
                ..
            }
        ),
        "{error:?}"
    );
}

#[test]
fn html_page_is_source_format_not_json() {
    let error = search_error(vec![Ok(response(
        200,
        Some("text/html;charset=UTF-8"),
        &sample("law-samples/error-html-page.response.html"),
    ))]);

    assert!(
        matches!(
            error,
            Error::SourceFormat {
                system: Source::Law,
                http_status: Some(200),
                reason: FormatReason::NotJson,
                ..
            }
        ),
        "{error:?}"
    );
}

#[test]
fn valid_json_with_html_content_type_is_source_format_not_json() {
    // law-interface.md 10절: Content-Type이 JSON이 아니면 본문이 JSON이어도 형식 오류다.
    // 매개변수에 json이 들어 있어도 미디어 타입이 HTML이면 JSON이 아니다.
    for content_type in ["text/html;charset=UTF-8", "text/html; profile=json"] {
        let error = search_error(vec![Ok(response(
            200,
            Some(content_type),
            &sample("law-samples/search-law.response.json"),
        ))]);

        assert!(
            matches!(
                error,
                Error::SourceFormat {
                    reason: FormatReason::NotJson,
                    ..
                }
            ),
            "{content_type}: {error:?}"
        );
    }
}

#[test]
fn user_verification_failure_is_source_auth_with_result_and_message() {
    let error = search_error(vec![json_ok(&sample(
        "law-samples/error-auth-failed.response.json",
    ))]);

    match error {
        Error::SourceAuth {
            source_result,
            source_message,
        } => {
            assert_eq!(source_result, "사용자 정보 검증에 실패하였습니다.");
            assert_eq!(
                source_message.as_deref(),
                Some(
                    "OPEN API 호출 시 사용자 검증을 위하여 정확한 서버장비의 IP주소 및 도메인주소를 등록해 주세요."
                )
            );
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn unknown_oc_response_is_source_auth() {
    let error = search_error(vec![json_ok(&sample(
        "law-samples/error-oc-unknown.response.json",
    ))]);

    assert!(matches!(error, Error::SourceAuth { .. }), "{error:?}");
}

#[test]
fn missing_oc_response_is_source_error_with_message() {
    let error = search_error(vec![json_ok(&sample(
        "law-samples/error-oc-missing.response.json",
    ))]);

    match error {
        Error::SourceError {
            system: Source::Law,
            source_message,
        } => assert_eq!(
            source_message.as_deref(),
            Some("필수 입력값이 존재하지 않습니다. 요청 URL을 확인해 주세요.")
        ),
        other => panic!("{other:?}"),
    }
}

#[test]
fn auth_error_redacts_oc_echoed_by_the_source() {
    let body = json!({
        "result": "사용자 정보 검증에 실패하였습니다.",
        "msg": format!("{OC} 는 등록되지 않았다")
    });

    let error = search_error(vec![json_ok(&body.to_string())]);

    assert!(!format!("{error:?}").contains(OC));
}

#[test]
fn search_response_with_unrelated_top_level_is_unexpected_structure() {
    let error = search_error(vec![json_ok(r#"{"foo": 1}"#)]);

    assert_unexpected_structure(error);
}

// ---------- 검증 ----------

fn assert_invalid(error: Error, argument: &str) {
    match error {
        Error::InvalidArgument { argument: a, .. } => assert_eq!(a, argument),
        other => panic!("{other:?}"),
    }
}

#[test]
fn invalid_search_arguments_are_rejected_before_any_request() {
    let long = "가".repeat(201);
    let cases: [(&str, u32, u32, &str); 7] = [
        ("", 1, 10, "<QUERY>"),
        ("   ", 1, 10, "<QUERY>"),
        (long.as_str(), 1, 10, "<QUERY>"),
        ("상속세", 0, 10, "--page"),
        ("상속세", 1001, 10, "--page"),
        ("상속세", 1, 0, "--limit"),
        ("상속세", 1, 101, "--limit"),
    ];
    for (query, page, limit, argument) in cases {
        let client = client(FakeTransport::new(vec![]));

        assert_invalid(client.search(query, page, limit).unwrap_err(), argument);
        assert!(requests(client.transport()).is_empty());
    }
}

#[test]
fn search_accepts_boundary_arguments() {
    let long = "가".repeat(200);
    for (query, page, limit) in [("상", 1, 1), (long.as_str(), 1000, 100)] {
        let client = client(FakeTransport::json(r#"{"LawSearch": {"totalCnt": "0"}}"#));

        client.search(query, page, limit).unwrap();
    }
}

#[test]
fn invalid_law_id_is_rejected_before_any_request() {
    for law_id in ["", "1561", "0015611", "00156a", "００１５６１", " 01561"] {
        let client = client(FakeTransport::new(vec![]));

        assert_invalid(client.get(law_id, None, &[]).unwrap_err(), "--law-id");
        assert_invalid(client.article(law_id, "1", None).unwrap_err(), "--law-id");
        assert!(requests(client.transport()).is_empty(), "{law_id}");
    }
}

#[test]
fn zero_stripped_law_id_error_suggests_padded_value() {
    let client = client(FakeTransport::new(vec![]));

    match client.get("1561", None, &[]).unwrap_err() {
        Error::InvalidArgument { reason, .. } => assert!(reason.contains("001561"), "{reason}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn invalid_as_of_is_rejected_before_any_request() {
    for as_of in [
        "",
        "20230101",
        "2023-1-1",
        "2023-13-01",
        "2023-02-30",
        "2023/01/01",
        "2023-01-01 ",
        "1899-12-31",
    ] {
        let client = client(FakeTransport::new(vec![]));

        assert_invalid(
            client.get("001561", Some(as_of), &[]).unwrap_err(),
            "--as-of",
        );
        assert_invalid(
            client.article("001561", "1", Some(as_of)).unwrap_err(),
            "--as-of",
        );
        assert!(requests(client.transport()).is_empty(), "{as_of}");
    }
}

#[test]
fn invalid_article_is_rejected_before_any_request() {
    let client = client(FakeTransport::new(vec![]));

    assert_invalid(
        client.article("001561", "18-2", None).unwrap_err(),
        "--article",
    );
    assert!(requests(client.transport()).is_empty());
}

#[test]
fn leap_day_as_of_is_accepted() {
    let client = as_of_get_client_with_doc(
        vec![fixture("eflaw-lid-001561.json")],
        selected_doc_effective_on("20240101"),
    );

    client.get("001561", Some("2024-02-29"), &[]).unwrap();
}

// ---------- 조문 번호 ----------

#[test]
fn parse_article_accepts_the_four_documented_forms() {
    let cases = [
        ("18", (18, None)),
        ("18의2", (18, Some(2))),
        ("제18조", (18, None)),
        ("제18조의2", (18, Some(2))),
        ("1", (1, None)),
        ("9999", (9999, None)),
        ("제9999조의99", (9999, Some(99))),
    ];
    for (input, expected) in cases {
        assert_eq!(parse_article(input).unwrap(), expected, "{input}");
    }
}

#[test]
fn parse_article_rejects_everything_else() {
    let cases = [
        "",
        "18-2",
        "18조의2",
        "제18조 의2",
        "제18조제1항",
        "0",
        "10000",
        "18의0",
        "18의100",
        "제0조",
        "제18",
        "18조",
        "제18조의",
        "18의",
        "의2",
        "-1",
        "+18",
        " 18",
        "18 ",
        "１８",
        "제18조의2의3",
        "18의2의3",
    ];
    for input in cases {
        match parse_article(input) {
            Err(Error::InvalidArgument { argument, .. }) => {
                assert_eq!(argument, "--article", "{input}")
            }
            other => panic!("{input}: {other:?}"),
        }
    }
}

#[test]
fn jo_pads_article_to_four_and_branch_to_two_digits() {
    assert_eq!(jo(18, Some(2)), "001802");
    assert_eq!(jo(18, None), "001800");
    assert_eq!(jo(2, None), "000200");
    assert_eq!(jo(9999, Some(99)), "999999");
}

// ---------- 실제 전송: OC는 query 파라미터로만 ----------

#[test]
fn oc_is_sent_only_as_a_query_parameter_over_the_wire() {
    let server = MockServer::start(
        200,
        "application/json;charset=UTF-8",
        r#"{"LawSearch": {"totalCnt": "0"}}"#,
    );
    let transport = UreqTransport::without_proxy(Duration::from_secs(5));
    let client = LawClient::new(transport, server.url.clone(), oc());

    client.search("상속세", 1, 10).unwrap();

    let received = server.received();
    assert_eq!(received.method, "GET");
    let (path, query) = received.target.split_once('?').unwrap();
    assert_eq!(path, "/DRF/lawSearch.do");
    let pairs: Vec<&str> = query.split('&').collect();
    assert!(pairs.contains(&format!("OC={OC}").as_str()), "{query}");
    assert!(pairs.contains(&"type=JSON"), "{query}");
    assert!(pairs.contains(&"target=law"), "{query}");
    assert_eq!(query.matches(OC).count(), 1, "{query}");
    assert!(received.headers.iter().all(|(_, v)| !v.contains(OC)));
    assert!(received.body.is_empty());
}

#[test]
fn base_url_constant_is_the_production_host() {
    assert_eq!(BASE_URL, "https://www.law.go.kr");
}

// ---------- 리뷰 회귀: 시행본 목록의 완전성과 응답 대조 ----------

fn list_page(total: &str, rows: &[Value]) -> String {
    json!({"LawSearch": {"totalCnt": total, "law": rows}}).to_string()
}

fn list_rows() -> Vec<Value> {
    let full: Value = serde_json::from_str(&fixture("eflaw-lid-001561.json")).unwrap();
    full["LawSearch"]["law"].as_array().unwrap().clone()
}

#[test]
fn version_list_ending_early_is_unexpected_structure_not_partial_result() {
    let rows = list_rows();
    // 전체 3건이라면서 둘째 쪽이 비어 있다. 247439(2023-01-01)는 받지 못한 쪽에 있을 수 있다.
    let client = as_of_get_client(vec![list_page("3", &rows[..2]), list_page("3", &[])]);

    assert_unexpected_structure(client.get("001561", Some("2023-06-01"), &[]).unwrap_err());
}

#[test]
fn version_list_repeating_the_same_page_stops_with_unexpected_structure() {
    let rows = list_rows();
    let client = client(FakeTransport::new(vec![
        json_ok(&list_page("6", &rows[..2])),
        json_ok(&list_page("6", &rows[..2])),
    ]));

    assert_unexpected_structure(client.get("001561", Some("2023-06-01"), &[]).unwrap_err());
    assert_eq!(requests(client.transport()).len(), 2);
}

#[test]
fn version_list_larger_than_request_budget_fails_without_paging_through() {
    let rows = list_rows();
    let client = client(FakeTransport::new(vec![json_ok(&list_page(
        "100000", &rows,
    ))]));

    assert_unexpected_structure(client.get("001561", Some("2023-06-01"), &[]).unwrap_err());
    assert_eq!(requests(client.transport()).len(), 1);
}

#[test]
fn as_of_document_with_other_effective_date_than_selected_is_unexpected_structure() {
    // 2025-01-01이면 262111(20240101)을 고르지만 원천이 2023-01-01 시행본을 돌려준다.
    let client = as_of_get_client(vec![fixture("eflaw-lid-001561.json")]);

    assert_unexpected_structure(client.get("001561", Some("2025-01-01"), &[]).unwrap_err());
}

#[test]
fn as_of_article_with_other_effective_date_than_selected_is_unexpected_structure() {
    let client = client(FakeTransport::new(vec![
        json_ok(&fixture("eflaw-lid-001561.json")),
        json_ok(&sample(
            "law-samples/article-eflaw-mst-efyd-jo.response.json",
        )),
    ]));

    assert_unexpected_structure(
        client
            .article("001561", "18의2", Some("2025-01-01"))
            .unwrap_err(),
    );
}

#[test]
fn current_document_of_another_law_id_is_unexpected_structure() {
    let client = client(FakeTransport::new(vec![json_ok(&sample(
        "law-samples/get-eflaw-id.response.json",
    ))]));

    assert_unexpected_structure(client.get("003814", None, &[]).unwrap_err());
}

// ---------- 보안 리뷰 회귀: 원천이 되돌려 준 OC ----------

fn client_with_oc(oc_value: &str, fake: FakeTransport) -> LawClient<FakeTransport> {
    let oc = resolve_law_oc(|k| (k == "LAW_OC").then(|| oc_value.to_string()), None).unwrap();
    LawClient::new(fake, BASE, oc)
}

#[test]
fn auth_failure_is_judged_on_the_original_text_even_if_oc_is_part_of_it() {
    let fake = FakeTransport::new(vec![json_ok(&sample(
        "law-samples/error-auth-failed.response.json",
    ))]);

    let error = client_with_oc("사용자", fake)
        .search("상속세", 1, 10)
        .unwrap_err();

    assert!(matches!(error, Error::SourceAuth { .. }), "{error:?}");
    assert!(!format!("{error:?}").contains("사용자"), "{error:?}");
}

#[test]
fn oc_made_of_mask_characters_never_survives_in_errors() {
    let body = json!({"result": "검증 실패 ***", "msg": "키 ***"}).to_string();
    let fake = FakeTransport::new(vec![json_ok(&body)]);

    let error = client_with_oc("***", fake)
        .search("상속세", 1, 10)
        .unwrap_err();

    assert!(!format!("{error:?}").contains("***"), "{error:?}");
}

#[test]
fn oc_echoed_in_a_model_field_is_rejected_not_returned() {
    let mut body: Value =
        serde_json::from_str(&sample("law-samples/search-law.response.json")).unwrap();
    body["LawSearch"]["law"][0]["법령명한글"] = json!(format!("상속세 {OC}"));
    let error = search_error(vec![json_ok(&body.to_string())]);

    assert_unexpected_structure(error);
}

#[test]
fn oc_with_a_space_echoed_as_an_encoded_plus_is_rejected_not_returned() {
    // 공백은 폼 인코딩에서 `+`, 그 `+`를 다시 퍼센트 인코딩하면 `%2B`다. 풀고 난 뒤의 `+`도 공백으로 본다.
    // 키에 리터럴 `+`와 공백이 함께 있으면 원래의 `+`(공백)와 `%2B`를 푼 `+`(리터럴)를 따로 읽어야 한다.
    for (oc, echoed) in [
        ("KEY PART", "KEY%2BPART"),
        ("A+B C", "A%2BB+C"),
        ("A+B C", "A%252BB%2BC"),
    ] {
        let mut body: Value =
            serde_json::from_str(&sample("law-samples/search-law.response.json")).unwrap();
        body["LawSearch"]["law"][0]["법령명한글"] = json!(format!("상속세 {echoed}"));
        let fake = FakeTransport::new(vec![json_ok(&body.to_string())]);

        let error = client_with_oc(oc, fake)
            .search("상속세", 1, 10)
            .unwrap_err();

        assert_unexpected_structure(error);
    }
}

#[test]
fn oc_echoed_in_the_law_name_is_rejected_not_returned() {
    // 법령명은 다음 요청에 쓰지 않는다(#69). 원천이 되돌려 준 키가 든 이름은 결과로 내보내지 않는다.
    let mut doc: Value =
        serde_json::from_str(&sample("law-samples/get-eflaw-id.response.json")).unwrap();
    doc["법령"]["기본정보"]["법령명_한글"] = json!(format!("상속세 {OC}"));
    let client = client(FakeTransport::new(vec![
        json_ok(&doc.to_string()),
        json_ok(&fixture("eflaw-lid-001561.json")),
    ]));

    let error = client.get("001561", None, &[]).unwrap_err();

    assert!(!format!("{error:?}").contains(OC), "{error:?}");
    assert_unexpected_structure(error);
}

#[test]
fn current_version_list_row_of_another_law_is_unexpected_structure() {
    // 현행 시행본 목록도 LID로 받는다. 다른 법령의 행은 건너뛰지 않고 형식 오류다.
    let mut list: Value = serde_json::from_str(&fixture("eflaw-lid-001561.json")).unwrap();
    list["LawSearch"]["law"][1]["법령ID"] = json!("003814");
    let client = client(FakeTransport::new(vec![
        json_ok(&sample("law-samples/get-eflaw-id.response.json")),
        json_ok(&list.to_string()),
    ]));

    assert_unexpected_structure(client.get("001561", None, &[]).unwrap_err());
}

#[test]
fn oc_echoed_in_content_type_is_not_kept_in_the_error() {
    let error = search_error(vec![Ok(response(
        200,
        Some(&format!("text/html; x={OC}")),
        "<html></html>",
    ))]);

    assert!(!format!("{error:?}").contains(OC), "{error:?}");
}

// ---------- 보안 재리뷰 회귀 ----------

#[test]
fn oc_with_json_escaped_characters_echoed_in_a_field_is_still_rejected() {
    let oc_value = r#"k"e\y"#;
    let mut body: Value =
        serde_json::from_str(&sample("law-samples/search-law.response.json")).unwrap();
    body["LawSearch"]["law"][0]["법령명한글"] = json!(format!("상속세 {oc_value}"));
    let fake = FakeTransport::new(vec![json_ok(&body.to_string())]);

    let error = client_with_oc(oc_value, fake)
        .search("상속세", 1, 10)
        .unwrap_err();

    assert_unexpected_structure(error);
}

#[test]
fn oc_equal_to_a_field_name_does_not_break_a_normal_response() {
    let fake = FakeTransport::new(vec![json_ok(&sample(
        "law-samples/search-law.response.json",
    ))]);

    let result = client_with_oc("law_id", fake)
        .search("상속세", 1, 10)
        .unwrap();

    assert_eq!(result.items.len(), 3);
}

#[test]
fn serial_no_echoing_oc_in_version_list_is_rejected_before_the_next_request() {
    let mut list: Value = serde_json::from_str(&fixture("eflaw-lid-001561.json")).unwrap();
    for row in list["LawSearch"]["law"].as_array_mut().unwrap() {
        row["법령일련번호"] = json!(OC);
    }
    let client = client(FakeTransport::new(vec![json_ok(&list.to_string())]));

    assert_unexpected_structure(client.get("001561", Some("2023-06-01"), &[]).unwrap_err());
    assert_eq!(requests(client.transport()).len(), 1);
}

#[test]
fn omitted_source_message_never_contains_the_oc_even_if_oc_is_in_the_notice_words() {
    let body = json!({"result": "인증키 오류", "msg": "인증키 확인"}).to_string();
    let fake = FakeTransport::new(vec![json_ok(&body)]);

    let error = client_with_oc("인증키", fake)
        .search("상속세", 1, 10)
        .unwrap_err();

    assert!(!format!("{error:?}").contains("인증키"), "{error:?}");
}

/// 숫자로만 된 OC가 시행본 목록의 `field`로 되돌아오면, 다음 요청을 보내기 전에 거절한다.
fn numeric_oc_echoed_in_version_field_is_not_sent(oc_value: &str, field: &str) {
    let mut list: Value = serde_json::from_str(&fixture("eflaw-lid-001561.json")).unwrap();
    for row in list["LawSearch"]["law"].as_array_mut().unwrap() {
        row[field] = json!(oc_value);
    }
    let fake = FakeTransport::new(vec![json_ok(&list.to_string())]);
    let client = client_with_oc(oc_value, fake);

    assert_unexpected_structure(client.get("001561", Some("2099-12-31"), &[]).unwrap_err());
    assert_eq!(requests(client.transport()).len(), 1);
}

#[test]
fn numeric_oc_echoed_as_serial_no_is_not_sent_as_mst() {
    numeric_oc_echoed_in_version_field_is_not_sent("990011", "법령일련번호");
}

#[test]
fn eight_digit_oc_echoed_as_effective_date_is_not_sent_as_efyd() {
    numeric_oc_echoed_in_version_field_is_not_sent("20200101", "시행일자");
}

// ---------- 공개 검증 함수(CLI가 요청 전에 쓴다) ----------

#[test]
fn public_validators_apply_the_same_rules_as_the_client() {
    use taxsift_ingest_core::law::{
        validate_as_of, validate_law_id, validate_max_chars, validate_search,
    };

    assert!(validate_search("상속세", 1, 10).is_ok());
    assert!(validate_search("상속세", 1000, 100).is_ok());
    assert_invalid(validate_search("  ", 1, 10).unwrap_err(), "<QUERY>");
    assert_invalid(
        validate_search(&"가".repeat(201), 1, 10).unwrap_err(),
        "<QUERY>",
    );
    assert_invalid(validate_search("상속세", 0, 10).unwrap_err(), "--page");
    assert_invalid(validate_search("상속세", 1001, 10).unwrap_err(), "--page");
    assert_invalid(validate_search("상속세", 1, 101).unwrap_err(), "--limit");
    assert!(validate_max_chars(1).is_ok());
    assert!(validate_max_chars(200_000).is_ok());
    assert_invalid(validate_max_chars(0).unwrap_err(), "--max-chars");
    assert_invalid(validate_max_chars(200_001).unwrap_err(), "--max-chars");
    assert!(validate_law_id("001561").is_ok());
    assert_invalid(validate_law_id("1561").unwrap_err(), "--law-id");
    assert_eq!(validate_as_of("2024-02-29").unwrap(), "20240229");
    assert_invalid(validate_as_of("2023-02-29").unwrap_err(), "--as-of");
}

// ---------- 인증키: 다 풀지 못한 인코딩 ----------

#[test]
fn a_key_wrapped_in_more_percent_layers_than_are_unwrapped_is_treated_as_a_leak() {
    // 첫 글자를 `%54`로 쓰고 `%`를 다섯 번 더 감싼다(`%252525252554…`). 정해진 횟수만 풀면 키가 드러나지 않는다.
    let mut layered = format!("%{:02X}{}", OC.as_bytes()[0], &OC[1..]);
    for _ in 0..5 {
        layered = layered.replace('%', "%25");
    }
    let mut value: Value =
        serde_json::from_str(&sample("law-samples/error-auth-failed.response.json")).unwrap();
    value["msg"] = json!(format!("{layered} 확인"));

    let error = search_error(vec![json_ok(&value.to_string())]);

    // 끝까지 풀어 보지 못한 값은 키가 들어 있을 수 있는 값으로 보고 오류에 남기지 않는다.
    match error {
        Error::SourceAuth { source_message, .. } => assert_eq!(source_message, None),
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_encoded_key_in_an_output_field_is_rejected_like_a_raw_one() {
    for form in ["TEST%2DOC%2D9f3a71", "TEST%2dOC%2d9f3a71", "TEST-OC-9f3a71"] {
        let mut value: Value =
            serde_json::from_str(&sample("law-samples/search-law.response.json")).unwrap();
        value["LawSearch"]["law"][0]["법령명한글"] = json!(format!("상속세 {form}"));
        let error = search_error(vec![json_ok(&value.to_string())]);
        assert!(
            matches!(error, Error::SourceFormat { .. }),
            "{form}: {error:?}"
        );
    }
}

#[test]
fn an_encoded_key_in_an_error_response_is_blanked_from_the_error() {
    let mut value: Value =
        serde_json::from_str(&sample("law-samples/error-auth-failed.response.json")).unwrap();
    value["result"] = json!("사용자 정보 검증에 실패 TEST%2DOC%2D9f3a71");
    value["msg"] = json!("TEST%2dOC%2d9f3a71 확인");

    let error = search_error(vec![json_ok(&value.to_string())]);

    let shown = format!("{error:?}");
    assert!(!shown.contains("%2D") && !shown.contains("%2d"), "{shown}");
    match error {
        Error::SourceAuth {
            source_result,
            source_message,
        } => {
            assert_eq!(source_result, "");
            assert_eq!(source_message, None);
        }
        other => panic!("{other:?}"),
    }
}

// ---------- 시행본 목록(#53) ----------

/// 시행본 목록 표본(`versions-eflaw-lid`, 원본 95건 가운데 앞 5건)의 `totalCnt`를 남긴 행 수로 맞춘다.
fn lid_sample(name: &str) -> Value {
    let mut body: Value =
        serde_json::from_str(&sample(&format!("law-samples/{name}.response.json"))).unwrap();
    let rows = match &body["LawSearch"]["law"] {
        Value::Array(rows) => rows.len(),
        Value::Object(_) => 1,
        _ => 0,
    };
    body["LawSearch"]["totalCnt"] = json!(rows.to_string());
    body
}

fn lid_page(total: usize, page: usize, rows: &[Value]) -> String {
    json!({"LawSearch": {"totalCnt": total.to_string(), "page": page.to_string(), "law": rows}})
        .to_string()
}

fn versions_client(pages: Vec<String>) -> LawClient<FakeTransport> {
    client(FakeTransport::new(
        pages.iter().map(|p| json_ok(p)).collect(),
    ))
}

#[test]
fn versions_request_every_status_by_law_id_newest_first_with_oc_only_as_query() {
    let client = versions_client(vec![lid_sample("versions-eflaw-lid").to_string()]);

    client.versions("001561").unwrap();

    let fake = client.transport();
    let sent = requests(fake);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].url, format!("{BASE}/DRF/lawSearch.do"));
    assert_eq!(param(&sent[0], "target"), Some("eflaw"));
    assert_eq!(param(&sent[0], "LID"), Some("001561"));
    assert_eq!(param(&sent[0], "nw"), Some("1,2,3"));
    assert_eq!(param(&sent[0], "sort"), Some("efdes"));
    assert_eq!(param(&sent[0], "display"), Some("100"));
    assert_eq!(param(&sent[0], "page"), Some("1"));
    assert_eq!(param(&sent[0], "query"), None);
    assert_oc_only_as_query(fake);
}

#[test]
fn versions_map_each_row_to_a_law_version_in_source_order() {
    let client = versions_client(vec![lid_sample("versions-eflaw-lid").to_string()]);

    let list = client.versions("001561").unwrap();

    assert_eq!(list.total, 5);
    assert_eq!(list.items.len(), 5);
    let first = &list.items[0];
    assert_eq!(first.law_id, "001561");
    assert_eq!(first.law_serial_no, "276123");
    assert_eq!(first.law_key, None);
    assert_eq!(first.name, "상속세 및 증여세법");
    assert_eq!(first.law_kind, "법률");
    assert_eq!(first.effective_date.raw, "20260102");
    assert_eq!(first.promulgation_date.raw, "20251001");
    assert_eq!(first.promulgation_no, "21065");
    assert_eq!(first.revision_type.as_deref(), Some("타법개정"));
    assert_eq!(first.status.as_deref(), Some("현행"));
    let effective: Vec<&str> = list
        .items
        .iter()
        .map(|v| v.effective_date.raw.as_str())
        .collect();
    assert_eq!(
        effective,
        ["20260102", "20260101", "20251001", "20250314", "20240915"]
    );
    for item in &list.items {
        assert_matches_schema_def(&serde_json::to_value(item).unwrap(), "law_version");
    }
}

#[test]
fn versions_keep_one_promulgation_effective_on_two_dates_as_two_items() {
    // 법령일련번호 276123이 시행일 20260102(현행)와 20251001(연혁) 두 행으로 온다(law-interface.md 5절).
    let client = versions_client(vec![lid_sample("versions-eflaw-lid").to_string()]);

    let list = client.versions("001561").unwrap();

    let same: Vec<(&str, Option<&str>)> = list
        .items
        .iter()
        .filter(|v| v.law_serial_no == "276123")
        .map(|v| (v.effective_date.raw.as_str(), v.status.as_deref()))
        .collect();
    assert_eq!(
        same,
        [("20260102", Some("현행")), ("20251001", Some("연혁"))]
    );
}

#[test]
fn versions_keep_the_scheduled_status() {
    let client = versions_client(vec![lid_sample("versions-eflaw-lid-scheduled").to_string()]);

    let list = client.versions("001570").unwrap();

    let status: Vec<Option<&str>> = list.items.iter().map(|v| v.status.as_deref()).collect();
    assert_eq!(
        status,
        [Some("시행예정"), Some("연혁"), Some("현행"), Some("연혁")]
    );
}

#[test]
fn versions_single_object_row_is_one_item() {
    let client = versions_client(vec![sample(
        "law-samples/versions-eflaw-lid-single.response.json",
    )]);

    let list = client.versions("015216").unwrap();

    assert_eq!(list.total, 1);
    assert_eq!(list.items.len(), 1);
    assert_eq!(list.items[0].law_serial_no, "289929");
    assert_eq!(list.items[0].status.as_deref(), Some("시행예정"));
}

#[test]
fn versions_page_through_until_the_total_is_seen() {
    let body = lid_sample("versions-eflaw-lid");
    let rows = body["LawSearch"]["law"].as_array().unwrap().clone();
    let client = versions_client(vec![lid_page(5, 1, &rows[..3]), lid_page(5, 2, &rows[3..])]);

    let list = client.versions("001561").unwrap();

    assert_eq!(list.items.len(), 5);
    let sent = requests(client.transport());
    assert_eq!(sent.len(), 2);
    assert_eq!(param(&sent[1], "page"), Some("2"));
    assert_eq!(list.items[3].effective_date.raw, "20250314");
}

#[test]
fn versions_page_without_new_rows_before_the_total_is_unexpected_structure() {
    let body = lid_sample("versions-eflaw-lid");
    let rows = body["LawSearch"]["law"].as_array().unwrap().clone();
    let client = versions_client(vec![lid_page(5, 1, &rows[..3]), lid_page(5, 2, &rows[..3])]);

    assert_unexpected_structure(client.versions("001561").unwrap_err());
}

/// `n`개의 서로 다른 행(법령ID 001561, 시행일자만 다르다).
fn distinct_rows(n: usize) -> Vec<Value> {
    let body = lid_sample("versions-eflaw-lid");
    let row = body["LawSearch"]["law"][1].clone();
    (0..n)
        .map(|i| {
            let mut r = row.clone();
            r["법령일련번호"] = json!(format!("{}", 100_000 + i));
            r
        })
        .collect()
}

#[test]
fn versions_more_rows_than_the_total_is_unexpected_structure() {
    let rows = distinct_rows(5);
    let client = versions_client(vec![lid_page(3, 1, &rows)]);

    assert_unexpected_structure(client.versions("001561").unwrap_err());
}

#[test]
fn versions_page_with_more_rows_than_requested_is_unexpected_structure() {
    let rows = distinct_rows(101);
    let client = versions_client(vec![lid_page(150, 1, &rows)]);

    assert_unexpected_structure(client.versions("001561").unwrap_err());
}

#[test]
fn versions_total_changing_between_pages_is_unexpected_structure() {
    let rows = distinct_rows(5);
    for later_total in [4, 6, 0] {
        let client = versions_client(vec![
            lid_page(5, 1, &rows[..3]),
            lid_page(later_total, 2, &rows[3..]),
        ]);
        let error = client.versions("001561").unwrap_err();
        assert!(
            matches!(
                error,
                Error::SourceFormat {
                    reason: FormatReason::UnexpectedStructure,
                    ..
                }
            ),
            "둘째 쪽 totalCnt {later_total}: {error:?}"
        );
    }
}

#[test]
fn versions_empty_page_before_the_total_is_unexpected_structure() {
    let rows = distinct_rows(5);
    let empty = json!({"LawSearch": {"totalCnt": "5", "page": "2"}}).to_string();
    let client = versions_client(vec![lid_page(5, 1, &rows[..3]), empty]);

    assert_unexpected_structure(client.versions("001561").unwrap_err());
}

#[test]
fn versions_empty_row_array_before_the_total_is_unexpected_structure() {
    // `law` 키가 있고 빈 배열이면 형식 검사는 통과한다. 새 행이 없으므로 다음 쪽을 요청하지 않고 실패한다.
    let rows = distinct_rows(5);
    let client = versions_client(vec![lid_page(5, 1, &rows[..3]), lid_page(5, 2, &[])]);

    assert_unexpected_structure(client.versions("001561").unwrap_err());
    assert_eq!(requests(client.transport()).len(), 2);
}

#[test]
fn versions_identical_rows_counted_in_the_total_is_unexpected_structure() {
    // 완전히 같은 행은 한 항목으로 센다. 원천이 두 번 셌다면 전체 건수를 채우지 못해 실패한다(cli-spec.md 8절).
    let row = distinct_rows(1).remove(0);
    let client = versions_client(vec![
        lid_page(2, 1, &[row.clone(), row]),
        lid_page(2, 2, &[]),
    ]);

    assert_unexpected_structure(client.versions("001561").unwrap_err());
    assert_eq!(requests(client.transport()).len(), 2);
}

#[test]
fn versions_total_over_twenty_pages_fails_on_the_first_page() {
    let rows = distinct_rows(100);
    let client = versions_client(vec![lid_page(2001, 1, &rows)]);

    assert_unexpected_structure(client.versions("001561").unwrap_err());
    assert_eq!(requests(client.transport()).len(), 1);
}

#[test]
fn versions_stop_after_twenty_pages_without_reaching_the_total() {
    // 쪽마다 99행만 오면 20쪽(1,980행)으로 2,000건을 채우지 못한다. 21쪽은 요청하지 않는다.
    let rows = distinct_rows(1980);
    let pages = rows
        .chunks(99)
        .enumerate()
        .map(|(i, chunk)| lid_page(2000, i + 1, chunk))
        .collect();
    let client = versions_client(pages);

    assert_unexpected_structure(client.versions("001561").unwrap_err());
    assert_eq!(requests(client.transport()).len(), 20);
}

#[test]
fn versions_later_page_with_another_law_or_the_key_is_unexpected_structure() {
    let rows = distinct_rows(5);
    let mut other = rows.clone();
    other[4]["법령ID"] = json!("003814");
    let mut echoed = rows.clone();
    echoed[4]["법령명한글"] = json!(format!("상속세 {OC}"));
    for later in [other, echoed] {
        let client = versions_client(vec![
            lid_page(5, 1, &rows[..3]),
            lid_page(5, 2, &later[3..]),
        ]);
        assert_unexpected_structure(client.versions("001561").unwrap_err());
    }
}

#[test]
fn versions_of_a_missing_law_id_is_not_found_law() {
    let client = versions_client(vec![sample(
        "law-samples/versions-eflaw-lid-missing.response.json",
    )]);

    let error = client.versions("999999").unwrap_err();

    assert!(
        matches!(
            &error,
            Error::NotFound { target: NotFoundTarget::Law { law_id } } if law_id == "999999"
        ),
        "{error:?}"
    );
}

#[test]
fn versions_zero_total_with_rows_is_unexpected_structure() {
    // totalCnt보다 많은 행이다. 없는 법령ID로 보면 안 된다(cli-spec.md 8절).
    let client = versions_client(vec![lid_page(0, 1, &distinct_rows(2))]);

    assert_unexpected_structure(client.versions("001561").unwrap_err());
}

#[test]
fn versions_row_of_another_law_is_unexpected_structure() {
    let mut body = lid_sample("versions-eflaw-lid");
    body["LawSearch"]["law"][2]["법령ID"] = json!("003814");
    let client = versions_client(vec![body.to_string()]);

    assert_unexpected_structure(client.versions("001561").unwrap_err());
}

#[test]
fn versions_invalid_law_id_is_rejected_without_a_request() {
    let client = versions_client(vec![]);

    let error = client.versions("1561").unwrap_err();

    assert!(
        matches!(
            error,
            Error::InvalidArgument {
                argument: "--law-id",
                ..
            }
        ),
        "{error:?}"
    );
    assert!(requests(client.transport()).is_empty());
}

#[test]
fn versions_oc_echoed_in_a_row_is_rejected_not_returned() {
    let mut body = lid_sample("versions-eflaw-lid");
    body["LawSearch"]["law"][1]["법령명한글"] = json!(format!("상속세 {OC}"));
    let client = versions_client(vec![body.to_string()]);

    assert_unexpected_structure(client.versions("001561").unwrap_err());
}

// ---------- 부칙·개정문·제개정이유(#52) ----------

const ALL_PARTS: [LawPart; 3] = [
    LawPart::SupplementaryProvisions,
    LawPart::AmendmentText,
    LawPart::RevisionReason,
];

/// 현행 전문 표본(`get-eflaw-id-extras`): 부칙단위 3건(원본 63건), 개정문·제개정이유는 원본 그대로.
fn extras_body() -> Value {
    serde_json::from_str(&sample("law-samples/get-eflaw-id-extras.response.json")).unwrap()
}

fn extras_client(body: &Value) -> LawClient<FakeTransport> {
    client(FakeTransport::new(vec![
        json_ok(&body.to_string()),
        json_ok(&fixture("eflaw-lid-001561.json")),
    ]))
}

#[test]
fn get_without_parts_leaves_the_three_fields_unparsed() {
    // 요청하지 않은 부분은 형식이 틀려도 해석하지 않는다.
    let mut body = extras_body();
    body["법령"]["부칙"] = json!("형식이 틀린 값");
    body["법령"]["개정문"] = json!(7);

    let doc = extras_client(&body).get("001561", None, &[]).unwrap();

    assert_eq!(doc.supplementary_provisions, None);
    assert_eq!(doc.amendment_text, None);
    assert_eq!(doc.revision_reason, None);
}

#[test]
fn supplementary_provisions_keep_each_unit_with_its_promulgation_in_source_order() {
    let doc = extras_client(&extras_body())
        .get("001561", None, &[LawPart::SupplementaryProvisions])
        .unwrap();

    let provisions = doc.supplementary_provisions.unwrap();
    assert_eq!(provisions.status, FullTextStatus::Provided);
    let keys: Vec<(&str, &str, &str)> = provisions
        .items
        .iter()
        .map(|p| {
            (
                p.key.as_str(),
                p.promulgation_date.raw.as_str(),
                p.promulgation_no.as_str(),
            )
        })
        .collect();
    assert_eq!(
        keys,
        [
            ("1996123005193", "19961230", "05193"),
            ("1997123105493", "19971231", "05493"),
            ("2025122321219", "20251223", "21219"),
        ]
    );
    let first: Vec<&str> = provisions.items[0].text.lines().collect();
    assert_eq!(first.len(), 37);
    assert_eq!(first[0], "부칙 <제5193호,1996.12.30>");
    assert_eq!(
        first[1],
        "제1조 (시행일) 이 법은 1997년 1월 1일부터 시행한다."
    );
    assert_eq!(
        provisions.items[0].promulgation_date.value.as_deref(),
        Some("1996-12-30")
    );
    // 다른 법률의 부칙도 원천이 준 그대로 둔다.
    assert!(
        provisions.items[1]
            .text
            .starts_with("부칙(금융실명거래및비밀보장에관한법률) <제5493호,1997.12.31>")
    );
    assert_eq!(doc.amendment_text, None);
    assert_eq!(doc.revision_reason, None);
}

#[test]
fn amendment_text_and_revision_reason_join_trimmed_lines_without_blank_ones() {
    let doc = extras_client(&extras_body())
        .get(
            "001561",
            None,
            &[LawPart::AmendmentText, LawPart::RevisionReason],
        )
        .unwrap();

    let amendment = doc.amendment_text.unwrap();
    assert_eq!(amendment.status, FullTextStatus::Provided);
    let lines: Vec<&str> = amendment.text.as_deref().unwrap().lines().collect();
    assert_eq!(lines.len(), 18);
    assert_eq!(
        lines[..4],
        [
            "⊙법률 제21065호(2025.10.1)",
            "정부조직법 일부개정법률",
            "[본문 생략]",
            "부칙"
        ]
    );
    let reason = doc.revision_reason.unwrap();
    let lines: Vec<&str> = reason.text.as_deref().unwrap().lines().collect();
    assert_eq!(lines.len(), 14);
    assert_eq!(lines[..2], ["[일부개정]", "◇ 개정이유"]);
    assert!(
        lines[2].starts_with("특정 부처에 집중된 기능과 권한을"),
        "{}",
        lines[2]
    );
    assert_eq!(lines[13], "<법제처 제공>");
    assert_eq!(doc.supplementary_provisions, None);
}

#[test]
fn parts_missing_from_the_source_are_not_provided() {
    let mut body = extras_body();
    for key in ["부칙", "개정문", "제개정이유"] {
        body["법령"].as_object_mut().unwrap().remove(key);
    }

    let doc = extras_client(&body)
        .get("001561", None, &ALL_PARTS)
        .unwrap();

    let provisions = doc.supplementary_provisions.unwrap();
    assert_eq!(provisions.status, FullTextStatus::NotProvided);
    assert!(provisions.items.is_empty());
    for part in [doc.amendment_text.unwrap(), doc.revision_reason.unwrap()] {
        assert_eq!(part.status, FullTextStatus::NotProvided);
        assert_eq!(part.text, None);
    }
}

#[test]
fn single_object_unit_and_plain_string_lines_are_accepted() {
    let mut body = extras_body();
    let unit = body["법령"]["부칙"]["부칙단위"][2].clone();
    body["법령"]["부칙"]["부칙단위"] = unit;
    body["법령"]["부칙"]["부칙단위"]["부칙내용"] = json!("부칙 <제21219호,2025.12.23>");
    body["법령"]["개정문"]["개정문내용"] = json!(["  첫 줄  ", "   ", ["둘째 줄"]]);

    let doc = extras_client(&body)
        .get(
            "001561",
            None,
            &[LawPart::SupplementaryProvisions, LawPart::AmendmentText],
        )
        .unwrap();

    let provisions = doc.supplementary_provisions.unwrap();
    assert_eq!(provisions.items.len(), 1);
    assert_eq!(provisions.items[0].text, "부칙 <제21219호,2025.12.23>");
    assert_eq!(
        doc.amendment_text.unwrap().text.as_deref(),
        Some("첫 줄\n둘째 줄")
    );
}

#[test]
fn lines_inside_one_string_are_trimmed_and_blank_ones_dropped() {
    let mut body = extras_body();
    body["법령"]["부칙"]["부칙단위"][0]["부칙내용"] =
        json!(" 부칙 <제5193호>  \r\n\n  제1조 시행일 ");
    body["법령"]["제개정이유"]["제개정이유내용"] =
        json!([["  [일부개정]\n \n◇ 개정이유  "], "주요내용"]);

    let doc = extras_client(&body)
        .get(
            "001561",
            None,
            &[LawPart::SupplementaryProvisions, LawPart::RevisionReason],
        )
        .unwrap();

    assert_eq!(
        doc.supplementary_provisions.unwrap().items[0].text,
        "부칙 <제5193호>\n제1조 시행일"
    );
    assert_eq!(
        doc.revision_reason.unwrap().text.as_deref(),
        Some("[일부개정]\n◇ 개정이유\n주요내용")
    );
}

#[test]
fn malformed_requested_parts_are_unexpected_structure() {
    let cases: [(&str, Value, LawPart); 4] = [
        (
            "부칙",
            json!({"부칙단위": [{"부칙키": "1996123005193"}]}),
            LawPart::SupplementaryProvisions,
        ),
        (
            "부칙",
            json!({"부칙단위": "x"}),
            LawPart::SupplementaryProvisions,
        ),
        (
            "개정문",
            json!({"개정문내용": [{"줄": "x"}]}),
            LawPart::AmendmentText,
        ),
        ("제개정이유", json!("x"), LawPart::RevisionReason),
    ];
    for (key, value, part) in cases {
        let mut body = extras_body();
        body["법령"][key] = value.clone();
        let error = extras_client(&body)
            .get("001561", None, &[part])
            .unwrap_err();
        assert_unexpected_structure(error);
    }
}

#[test]
fn as_of_parts_come_from_the_selected_version_without_extra_requests() {
    let client = as_of_get_client_with_doc(
        vec![fixture("eflaw-lid-001561.json")],
        sample("law-samples/get-eflaw-mst-efyd-extras.response.json"),
    );

    let doc = client
        .get("001561", Some("2023-06-01"), &ALL_PARTS)
        .unwrap();

    assert_eq!(requests(client.transport()).len(), 2);
    let provisions = doc.supplementary_provisions.unwrap();
    assert_eq!(provisions.items[2].key, "2022123119195");
    assert_eq!(provisions.items[2].promulgation_no, "19195");
    assert!(
        doc.amendment_text
            .unwrap()
            .text
            .unwrap()
            .starts_with("국회에서 의결된 상속세 및 증여세법 일부개정법률을 이에 공포한다.\n대통령        윤석열 (인)")
    );
    assert!(
        doc.revision_reason
            .unwrap()
            .text
            .unwrap()
            .contains("원활한 가업 승계를 지원하기 위하여")
    );
    // 본문에는 부칙·개정문을 섞지 않는다.
    assert!(!doc.text.contains("부칙 <제"), "본문에 부칙이 섞였다");
}

#[test]
fn oc_echoed_inside_a_requested_part_is_rejected_not_returned() {
    let mut body = extras_body();
    body["법령"]["제개정이유"]["제개정이유내용"] = json!([[format!("이유 {OC}")]]);

    let error = extras_client(&body)
        .get("001561", None, &[LawPart::RevisionReason])
        .unwrap_err();

    assert_unexpected_structure(error);
}

#[test]
fn requested_parts_match_the_contract_definitions() {
    let doc = extras_client(&extras_body())
        .get("001561", None, &ALL_PARTS)
        .unwrap();

    assert_matches_schema_def(
        &serde_json::to_value(doc.supplementary_provisions).unwrap(),
        "supplementary_provisions",
    );
    assert_matches_schema_def(
        &serde_json::to_value(doc.amendment_text).unwrap(),
        "law_text_part",
    );
    assert_matches_schema_def(
        &serde_json::to_value(doc.revision_reason).unwrap(),
        "law_text_part",
    );
}

//! `NtsClient::search` 테스트. 원천 응답은 docs/architecture/source-samples의 표본을 쓴다.

mod support;

use std::rc::Rc;
use std::time::Duration;

use serde_json::{Value, json};
use support::{FakeTransport, MockServer, assert_matches_schema_def, response, sample};
use taxsift_ingest_core::http::{Request, Response, Transport, TransportError, UreqTransport};
use taxsift_ingest_core::model::Source;
use taxsift_ingest_core::nts::{BASE_URL, Group, NtsClient, NtsType, SearchRequest};
use taxsift_ingest_core::{Error, FormatReason};

fn request(query: &str) -> SearchRequest {
    SearchRequest {
        group: Group::Ruling,
        nts_type: NtsType::Inquiry,
        query: query.to_string(),
        page: 1,
        limit: 2,
        from: None,
        to: None,
    }
}

fn sample_json(name: &str) -> String {
    sample(&format!("source-samples/{name}.response.json"))
}

fn sample_param_data(name: &str) -> Value {
    let request: Value =
        serde_json::from_str(&sample(&format!("source-samples/{name}.request.json"))).unwrap();
    request["paramData"].clone()
}

fn search_with(
    body: &str,
    req: &SearchRequest,
) -> Result<taxsift_ingest_core::nts::SearchResult, Error> {
    NtsClient::new(FakeTransport::json(body), BASE_URL).search(req)
}

fn form_value(request: &Request, key: &str) -> String {
    request
        .form
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.clone())
        .unwrap_or_else(|| panic!("form에 {key}가 없다"))
}

/// 요청 기록을 테스트가 들여다볼 수 있게 `FakeTransport`를 공유하는 전송.
struct Shared(Rc<FakeTransport>);

impl Transport for Shared {
    fn send(&self, request: &Request) -> Result<Response, TransportError> {
        self.0.send(request)
    }
}

/// 클라이언트와 요청 기록을 함께 만든다.
fn client_with(fake: FakeTransport) -> (NtsClient<Shared>, Rc<FakeTransport>) {
    let fake = Rc::new(fake);
    (NtsClient::new(Shared(fake.clone()), BASE_URL), fake)
}

#[test]
fn search_page1_sample_maps_two_items_and_total() {
    let result = search_with(&sample_json("search-inquiry-page1"), &request("상속주택")).unwrap();
    assert_eq!(result.items.len(), 2);
    let first = &result.items[0];
    assert_eq!(first.id, "200000000000024072");
    assert_eq!(first.document_number, "서면-2025-법규재산-4289");
    assert_eq!(
        first.title,
        "동일세대원이 주택과 부수토지를 각각 소유한 경우 부수토지의 장특공제 표2 적용시 거주기간 산정방법"
    );
    assert!(
        first
            .summary
            .as_deref()
            .unwrap()
            .starts_with("동일세대원이 주택의 건물부분과")
    );
    assert!(!first.summary.as_deref().unwrap().contains("<!H"));
    assert_eq!(first.type_code, "02");
    assert_eq!(first.type_name, "질의회신");
    let tax = first.tax_category.as_ref().unwrap();
    assert_eq!(
        (tax.code.as_str(), tax.name.as_deref()),
        ("307", Some("양도소득세"))
    );
    assert_eq!(first.produced_date.raw, "20261029000000");
    assert_eq!(first.produced_date.value.as_deref(), Some("2026-10-29"));
    assert_eq!(
        first.url,
        "https://taxlaw.nts.go.kr/qt/USEQTA002P.do?ntstDcmId=200000000000024072"
    );
    assert_eq!(result.items[1].id, "200000000000023677");
    assert_eq!(
        result.items[1].title,
        "종전주택 취득 후 1년 내 신규주택 취득 시 일시적 2주택 적용 여부"
    );
}

#[test]
fn search_page1_sample_has_more_pagination() {
    let result = search_with(&sample_json("search-inquiry-page1"), &request("상속주택")).unwrap();
    let p = &result.pagination;
    assert_eq!((p.page, p.limit, p.returned), (1, 2, 2));
    assert_eq!(p.total, Some(6636));
    assert_eq!(p.has_more, Some(true));
    assert_eq!(p.next_page, Some(2));
}

#[test]
fn search_page2_sample_returns_next_items_with_page_two() {
    let mut req = request("상속주택");
    req.page = 2;
    let result = search_with(&sample_json("search-inquiry-page2"), &req).unwrap();
    let ids: Vec<_> = result.items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["200000000000023679", "200000000000023678"]);
    assert_eq!(result.pagination.page, 2);
    assert_eq!(result.pagination.next_page, Some(3));
}

#[test]
fn search_empty_sample_returns_zero_total_without_next_page() {
    let result = search_with(
        &sample_json("search-inquiry-empty"),
        &request("zqxjv존재하지않는검색어"),
    )
    .unwrap();
    assert!(result.items.is_empty());
    let p = &result.pagination;
    assert_eq!(
        (p.total, p.has_more, p.next_page),
        (Some(0), Some(false), None)
    );
}

/// 원천은 지원하지 않는 정렬 값에도 오류 없이 빈 결과를 준다. 그래서 정렬 값이 틀린 응답과
/// 결과가 없는 응답을 구분할 수 없다. 정렬을 고정하고 사용자에게 노출하지 않는 이유다.
#[test]
fn search_invalid_sort_sample_is_indistinguishable_from_empty() {
    let invalid = search_with(
        &sample_json("search-inquiry-invalid-sort"),
        &request("상속주택"),
    )
    .unwrap();
    assert!(invalid.items.is_empty());
    assert_eq!(invalid.pagination.total, Some(0));
    assert_eq!(invalid.pagination.has_more, Some(false));
}

#[test]
fn search_docno_compact_sample_strips_highlight_from_document_number() {
    let result = search_with(
        &sample_json("search-inquiry-docno-compact"),
        &request("서면2025법규재산4289"),
    )
    .unwrap();
    assert_eq!(result.items.len(), 1);
    assert_eq!(result.items[0].document_number, "서면-2025-법규재산-4289");
    assert_eq!(result.pagination.total, Some(1));
    assert_eq!(result.pagination.has_more, Some(false));
}

#[test]
fn search_docno_hyphen_sample_strips_highlight_from_document_number() {
    let result = search_with(
        &sample_json("search-inquiry-docno-hyphen"),
        &request("서면-2025-법규재산-4289"),
    )
    .unwrap();
    assert_eq!(result.items[0].document_number, "서면-2025-법규재산-4289");
}

#[test]
fn search_tribunal_sample_maps_precedent_group_and_type() {
    let req = SearchRequest {
        group: Group::Precedent,
        nts_type: NtsType::Tribunal,
        query: "부당행위계산부인".to_string(),
        ..request("")
    };
    let result = search_with(&sample_json("search-tribunal"), &req).unwrap();
    let json = serde_json::to_value(&result.items[0]).unwrap();
    assert_eq!(json["group"], "precedent");
    assert_eq!(json["type"], "tribunal");
    assert_eq!(json["type_code"], "08");
    assert_eq!(json["type_name"], "심판청구");
    assert_eq!(json["id"], "200000000000023931");
    assert_eq!(json["document_number"], "조심-2026-서-2119");
    assert_eq!(result.pagination.total, Some(2056));
    assert_eq!(result.items[1].tax_category.as_ref().unwrap().code, "303");
}

#[test]
fn search_sends_sample_param_data_for_page1() {
    let (client, fake) = client_with(FakeTransport::json(&sample_json("search-inquiry-page1")));
    client.search(&request("상속주택")).unwrap();
    let sent = fake.requests.borrow();
    assert_eq!(sent.len(), 1);
    let param: Value = serde_json::from_str(&form_value(&sent[0], "paramData")).unwrap();
    assert_eq!(param, sample_param_data("search-inquiry-page1"));
}

#[test]
fn search_error_unknown_action_returns_source_error_with_message() {
    let error =
        search_with(&sample_json("error-unknown-action"), &request("상속주택")).unwrap_err();
    match error {
        Error::SourceError {
            system,
            source_message,
        } => {
            assert_eq!(system, Source::Nts);
            assert_eq!(
                source_message.as_deref(),
                Some("ActionID를 확인하여 주세요.")
            );
        }
        other => panic!("SourceError가 아니다: {other:?}"),
    }
}

#[test]
fn search_html_200_returns_not_json() {
    let transport = FakeTransport::new(vec![Ok(response(
        200,
        Some("text/html; charset=UTF-8"),
        "<html></html>",
    ))]);
    let error = NtsClient::new(transport, BASE_URL)
        .search(&request("상속주택"))
        .unwrap_err();
    assert!(matches!(
        error,
        Error::SourceFormat {
            reason: FormatReason::NotJson,
            http_status: Some(200),
            ..
        }
    ));
}

#[test]
fn search_broken_json_returns_not_json() {
    let transport = FakeTransport::new(vec![Ok(response(
        200,
        Some("application/json"),
        "{\"status\":",
    ))]);
    let error = NtsClient::new(transport, BASE_URL)
        .search(&request("상속주택"))
        .unwrap_err();
    assert!(matches!(
        error,
        Error::SourceFormat {
            reason: FormatReason::NotJson,
            ..
        }
    ));
}

#[test]
fn search_valid_json_with_html_content_type_returns_not_json() {
    // source-interface.md 8절: Content-Type이 JSON이 아니면 본문이 JSON처럼 보여도 형식 오류다.
    let transport = FakeTransport::new(vec![Ok(response(
        200,
        Some("text/html; charset=UTF-8"),
        &sample_json("search-inquiry-page1"),
    ))]);
    let error = NtsClient::new(transport, BASE_URL)
        .search(&request("상속주택"))
        .unwrap_err();
    assert!(matches!(
        error,
        Error::SourceFormat {
            reason: FormatReason::NotJson,
            ..
        }
    ));
}

#[test]
fn search_status_500_returns_http_status() {
    let transport = FakeTransport::new(vec![Ok(response(500, Some("text/html"), "오류"))]);
    let error = NtsClient::new(transport, BASE_URL)
        .search(&request("상속주택"))
        .unwrap_err();
    assert!(matches!(
        error,
        Error::SourceFormat {
            reason: FormatReason::HttpStatus,
            http_status: Some(500),
            ..
        }
    ));
}

#[test]
fn search_missing_action_data_returns_unexpected_structure() {
    let body = json!({"status": "SUCCESS", "message": null, "data": {}}).to_string();
    let error = search_with(&body, &request("상속주택")).unwrap_err();
    assert!(matches!(
        error,
        Error::SourceFormat {
            reason: FormatReason::UnexpectedStructure,
            ..
        }
    ));
}

#[test]
fn search_body_not_array_returns_unexpected_structure() {
    let body = json!({"status": "SUCCESS", "data": {"ASIPDI002PR01": {"top": [], "body": {}}}})
        .to_string();
    let error = search_with(&body, &request("상속주택")).unwrap_err();
    assert!(matches!(
        error,
        Error::SourceFormat {
            reason: FormatReason::UnexpectedStructure,
            ..
        }
    ));
}

#[test]
fn search_item_missing_doc_id_returns_unexpected_structure() {
    let mut value: Value = serde_json::from_str(&sample_json("search-inquiry-page1")).unwrap();
    value["data"]["ASIPDI002PR01"]["body"][0]["dcm"]
        .as_object_mut()
        .unwrap()
        .remove("DOC_ID");
    let error = search_with(&value.to_string(), &request("상속주택")).unwrap_err();
    assert!(matches!(
        error,
        Error::SourceFormat {
            reason: FormatReason::UnexpectedStructure,
            ..
        }
    ));
}

#[test]
fn search_item_with_non_numeric_doc_id_returns_unexpected_structure() {
    let mut value: Value = serde_json::from_str(&sample_json("search-inquiry-page1")).unwrap();
    value["data"]["ASIPDI002PR01"]["body"][0]["dcm"]["DOC_ID"] = json!("20000000000002407A");
    let error = search_with(&value.to_string(), &request("상속주택")).unwrap_err();
    assert!(matches!(
        error,
        Error::SourceFormat {
            reason: FormatReason::UnexpectedStructure,
            ..
        }
    ));
}

#[test]
fn search_item_of_other_type_returns_unexpected_structure() {
    let mut req = request("상속주택");
    req.nts_type = NtsType::AdvanceRuling;
    let error = search_with(&sample_json("search-inquiry-page1"), &req).unwrap_err();
    assert!(matches!(
        error,
        Error::SourceFormat {
            reason: FormatReason::UnexpectedStructure,
            ..
        }
    ));
}

#[test]
fn search_missing_total_entry_gives_unknown_total() {
    let mut value: Value = serde_json::from_str(&sample_json("search-inquiry-page1")).unwrap();
    value["data"]["ASIPDI002PR01"]["top"][0]["categoryMap"]["SUB_ID_CATEGORY"] =
        json!([{"name": "001_01", "count": "5"}]);
    let result = search_with(&value.to_string(), &request("상속주택")).unwrap();
    assert_eq!(result.pagination.total, None);
    assert_eq!(result.pagination.has_more, None);
}

#[test]
fn search_item_without_summary_and_tax_category_gives_nulls() {
    let mut value: Value = serde_json::from_str(&sample_json("search-inquiry-page1")).unwrap();
    let dcm = value["data"]["ASIPDI002PR01"]["body"][0]["dcm"]
        .as_object_mut()
        .unwrap();
    dcm.insert("GIST_CNTN".into(), json!(""));
    dcm.remove("NTST_TLAW_CL_CD");
    let result = search_with(&value.to_string(), &request("상속주택")).unwrap();
    assert_eq!(result.items[0].summary, None);
    assert_eq!(result.items[0].tax_category, None);
}

#[test]
fn search_item_without_type_name_returns_unexpected_structure() {
    let mut value: Value = serde_json::from_str(&sample_json("search-inquiry-page1")).unwrap();
    value["data"]["ASIPDI002PR01"]["body"][0]["dcm"]
        .as_object_mut()
        .unwrap()
        .remove("LBL1_TTL");
    let error = search_with(&value.to_string(), &request("상속주택")).unwrap_err();
    assert!(matches!(
        error,
        Error::SourceFormat {
            reason: FormatReason::UnexpectedStructure,
            ..
        }
    ));
}

#[test]
fn search_item_text_fields_are_trimmed_and_blank_summary_is_null() {
    let mut value: Value = serde_json::from_str(&sample_json("search-inquiry-page1")).unwrap();
    let dcm = &mut value["data"]["ASIPDI002PR01"]["body"][0]["dcm"];
    dcm["NTST_DCM_DSCM_CNTN"] = json!(" 서면-2025-법규재산-4289 ");
    dcm["TTL"] = json!("  제목<!HS>주택<!HE>  ");
    dcm["GIST_CNTN"] = json!("   ");
    dcm["LBL1_TTL"] = json!(" 질의회신 ");
    let item = search_with(&value.to_string(), &request("상속주택"))
        .unwrap()
        .items
        .remove(0);
    assert_eq!(item.document_number, "서면-2025-법규재산-4289");
    assert_eq!(item.title, "제목주택");
    assert_eq!(item.summary, None);
    assert_eq!(item.type_name, "질의회신");
}

#[test]
fn search_envelope_without_status_returns_unexpected_structure() {
    let error = search_with("{}", &request("상속주택")).unwrap_err();
    assert!(matches!(
        error,
        Error::SourceFormat {
            reason: FormatReason::UnexpectedStructure,
            ..
        }
    ));
}

#[test]
fn search_transport_timeout_returns_network_error() {
    let transport = FakeTransport::new(vec![Err(TransportError::Timeout)]);
    let error = NtsClient::new(transport, BASE_URL)
        .search(&request("상속주택"))
        .unwrap_err();
    assert!(matches!(
        error,
        Error::Network {
            system: Source::Nts,
            reason: TransportError::Timeout
        }
    ));
}

#[test]
fn search_items_and_pagination_match_output_schema_defs() {
    let result = search_with(&sample_json("search-inquiry-page1"), &request("상속주택")).unwrap();
    for item in &result.items {
        assert_matches_schema_def(&serde_json::to_value(item).unwrap(), "nts_search_item");
    }
    assert_matches_schema_def(
        &serde_json::to_value(&result.pagination).unwrap(),
        "pagination",
    );
    let empty = search_with(&sample_json("search-inquiry-empty"), &request("x")).unwrap();
    assert_matches_schema_def(
        &serde_json::to_value(&empty.pagination).unwrap(),
        "pagination",
    );
}

#[test]
fn nts_type_from_code_roundtrips_all_types() {
    for (code, name, group) in [
        ("02", "inquiry", Group::Ruling),
        ("01", "advance-ruling", Group::Ruling),
        ("03", "standard-advice", Group::Ruling),
        ("07", "review", Group::Precedent),
        ("08", "tribunal", Group::Precedent),
        ("09", "court", Group::Precedent),
    ] {
        let t = NtsType::from_code(code).unwrap();
        assert_eq!(t.code(), code);
        assert_eq!(t.group(), group);
        assert_eq!(serde_json::to_value(t).unwrap(), json!(name));
    }
    assert_eq!(NtsType::from_code("99"), None);
}

#[test]
fn search_sends_nothing_for_invalid_arguments() {
    let cases: Vec<(SearchRequest, &str)> = vec![
        (request("   "), "<QUERY>"),
        (request(&"가".repeat(201)), "<QUERY>"),
        (
            SearchRequest {
                nts_type: NtsType::Tribunal,
                ..request("a")
            },
            "--type",
        ),
        (
            SearchRequest {
                page: 0,
                ..request("a")
            },
            "--page",
        ),
        (
            SearchRequest {
                page: 1001,
                ..request("a")
            },
            "--page",
        ),
        (
            SearchRequest {
                limit: 0,
                ..request("a")
            },
            "--limit",
        ),
        (
            SearchRequest {
                limit: 51,
                ..request("a")
            },
            "--limit",
        ),
        (
            SearchRequest {
                from: Some("2025-02-30".into()),
                ..request("a")
            },
            "--from",
        ),
        (
            SearchRequest {
                from: Some("20250101".into()),
                ..request("a")
            },
            "--from",
        ),
        (
            SearchRequest {
                from: Some("1899-12-31".into()),
                ..request("a")
            },
            "--from",
        ),
        (
            SearchRequest {
                to: Some("2025-13-01".into()),
                ..request("a")
            },
            "--to",
        ),
        (
            SearchRequest {
                from: Some("2025-05-02".into()),
                to: Some("2025-05-01".into()),
                ..request("a")
            },
            "--from",
        ),
    ];
    for (req, argument) in cases {
        let (client, fake) = client_with(FakeTransport::new(vec![]));
        match client.search(&req) {
            Err(Error::InvalidArgument { argument: got, .. }) => {
                assert_eq!(got, argument, "{req:?}")
            }
            other => panic!("InvalidArgument가 아니다: {req:?} -> {other:?}"),
        }
        assert!(fake.requests.borrow().is_empty(), "{req:?}");
    }
}

#[test]
fn search_accepts_boundary_arguments() {
    let req = SearchRequest {
        page: 1000,
        limit: 50,
        from: Some("1900-01-01".into()),
        to: Some("1900-01-01".into()),
        ..request(&format!(" {} ", "가".repeat(200)))
    };
    assert!(search_with(&sample_json("search-inquiry-empty"), &req).is_ok());
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.replace('+', " ").into_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            out.push(
                u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap(), 16).unwrap(),
            );
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

#[test]
fn search_posts_form_with_ajax_header_and_korean_query_to_mock_server() {
    let server = MockServer::start(
        200,
        "application/json;charset=UTF-8",
        &sample_json("search-inquiry-page1"),
    );
    let transport = UreqTransport::without_proxy(Duration::from_secs(5), Duration::ZERO);
    let client = NtsClient::new(transport, server.url.clone());
    let req = SearchRequest {
        from: Some("2024-01-02".into()),
        to: Some("2025-12-31".into()),
        ..request("  상속주택 ")
    };
    client.search(&req).unwrap();
    let received = server.received();
    assert_eq!(received.method, "POST");
    assert_eq!(received.target, "/action.do");
    assert_eq!(received.header("x-requested-with"), Some("XMLHttpRequest"));
    assert!(
        received
            .header("content-type")
            .unwrap()
            .starts_with("application/x-www-form-urlencoded")
    );
    let body = String::from_utf8(received.body).unwrap();
    let pairs: Vec<(String, String)> = body
        .split('&')
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap();
            (percent_decode(k), percent_decode(v))
        })
        .collect();
    assert_eq!(pairs.len(), 2);
    assert_eq!(
        pairs[0],
        ("actionId".to_string(), "ASIPDI002PR01".to_string())
    );
    assert_eq!(pairs[1].0, "paramData");
    let param: Value = serde_json::from_str(&pairs[1].1).unwrap();
    assert_eq!(
        param,
        json!({
            "startCount": 1,
            "viewCount": 2,
            "schDtBase": "DCM_RGT_DTM",
            "bltnStrtDt": "20240102",
            "bltnEndDt": "20251231",
            "collectionName": "question,question_gr",
            "dcmClCdCtl": ["001_02"],
            "icldVcbCtl": ["상속주택"],
            "exclVcbCtl": [],
            "ntstTlawClCdList": [],
            "sortField": "DCM_RGT_DTM/DESC"
        })
    );
}

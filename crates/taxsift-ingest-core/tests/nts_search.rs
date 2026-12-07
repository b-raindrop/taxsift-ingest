//! `NtsClient::search` 테스트. 원천 응답은 docs/architecture/source-samples의 표본을 쓴다.

mod support;

use std::rc::Rc;
use std::time::Duration;

use serde_json::{Value, json};
use support::{FakeTransport, MockServer, assert_matches_schema_def, response, sample};
use taxsift_ingest_core::http::{Request, Response, Transport, TransportError, UreqTransport};
use taxsift_ingest_core::model::Source;
use taxsift_ingest_core::nts::{
    BASE_URL, DateField, Group, NtsClient, NtsType, SearchRequest, Sort, TaxCategory,
};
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
        exclude: vec![],
        tax: vec![],
        date_field: None,
        sort: Sort::ProducedDesc,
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
fn search_items_carry_the_producing_org_with_its_code_table_name() {
    let mut body: Value = serde_json::from_str(&sample_json("search-inquiry-page1")).unwrap();
    let rows = &mut body["data"]["ASIPDI002PR01"]["body"];
    // 재정경제부 해석(출처기관 06)과 출처기관이 빈 행
    rows[0]["dcm"]["NTST_DCM_SRCS_ORGN_CL_CD"] = json!("06");
    rows[1]["dcm"]["NTST_DCM_SRCS_ORGN_CL_CD"] = json!("");
    let result = search_with(&body.to_string(), &request("상속주택")).unwrap();
    let org = result.items[0].producing_org.as_ref().unwrap();
    assert_eq!(
        (org.code.as_str(), org.name.as_deref()),
        ("06", Some("재정경제부"))
    );
    assert_eq!(result.items[1].producing_org, None);
    for item in &result.items {
        assert_matches_schema_def(&serde_json::to_value(item).unwrap(), "nts_search_item");
    }
    // 표본 그대로면 국세청(01)이다.
    let plain = search_with(&sample_json("search-inquiry-page1"), &request("상속주택")).unwrap();
    let org = plain.items[0].producing_org.as_ref().unwrap();
    assert_eq!(
        (org.code.as_str(), org.name.as_deref()),
        ("01", Some("국세청"))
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
        (
            SearchRequest {
                exclude: vec!["증여".into(), "  ".into()],
                ..request("a")
            },
            "--exclude",
        ),
        (
            SearchRequest {
                exclude: vec!["가".repeat(51)],
                ..request("a")
            },
            "--exclude",
        ),
        (
            SearchRequest {
                exclude: (0..11).map(|i| format!("제외{i}")).collect(),
                ..request("a")
            },
            "--exclude",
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
    let transport = UreqTransport::without_proxy(Duration::from_secs(5));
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

// ---------- 검색 필터·정렬(#9) ----------

/// 요청을 보내고 원천에 간 `paramData`를 돌려준다.
fn sent_param_data(req: &SearchRequest) -> Value {
    let (client, fake) = client_with(FakeTransport::json(&sample_json("search-inquiry-empty")));
    client.search(req).unwrap();
    let sent = fake.requests.borrow();
    serde_json::from_str(&form_value(&sent[0], "paramData")).unwrap()
}

#[test]
fn tax_category_table_maps_code_and_name_both_ways() {
    let table = [
        ("301", "국세기본"),
        ("302", "국세징수"),
        ("303", "법인세"),
        ("305", "종합소득세"),
        ("306", "부가가치세"),
        ("307", "양도소득세"),
        ("308", "상속증여세"),
        ("309", "조세특례"),
        ("310", "국제조세"),
        ("311", "종합부동산세"),
        ("312", "원천세"),
        ("313", "소비세"),
        ("314", "주세"),
        ("315", "교육세"),
        ("999", "기타"),
    ];
    assert_eq!(TaxCategory::ALL.len(), table.len());
    for (category, (code, name)) in TaxCategory::ALL.into_iter().zip(table) {
        assert_eq!((category.code(), category.name()), (code, name));
        assert_eq!(TaxCategory::from_code(code), Some(category));
        assert_eq!(TaxCategory::from_name(name), Some(category));
    }
    for unknown in ["", "304", "30", "1000", "307 "] {
        assert_eq!(TaxCategory::from_code(unknown), None, "{unknown:?}");
    }
    for unknown in ["", "양도", "income", "양도소득세 "] {
        assert_eq!(TaxCategory::from_name(unknown), None, "{unknown:?}");
    }
}

#[test]
fn exclude_sample_param_data_matches_and_response_maps() {
    let req = SearchRequest {
        limit: 20,
        exclude: vec!["증여".into()],
        ..request("상속주택")
    };
    let (client, fake) = client_with(FakeTransport::json(&sample_json("search-inquiry-exclude")));
    let result = client.search(&req).unwrap();
    let sent = fake.requests.borrow();
    let param: Value = serde_json::from_str(&form_value(&sent[0], "paramData")).unwrap();
    assert_eq!(param, sample_param_data("search-inquiry-exclude"));
    assert_eq!(result.items.len(), 2);
    assert_eq!(result.pagination.total, Some(3470));
    assert_eq!(result.pagination.has_more, Some(true));
}

#[test]
fn tax_sample_param_data_matches_and_response_maps() {
    let req = SearchRequest {
        limit: 20,
        tax: vec![TaxCategory::Capital],
        ..request("상속주택")
    };
    let (client, fake) = client_with(FakeTransport::json(&sample_json("search-inquiry-tax")));
    let result = client.search(&req).unwrap();
    let sent = fake.requests.borrow();
    let param: Value = serde_json::from_str(&form_value(&sent[0], "paramData")).unwrap();
    assert_eq!(param, sample_param_data("search-inquiry-tax"));
    assert_eq!(result.pagination.total, Some(4629));
    assert!(
        result
            .items
            .iter()
            .all(|i| i.tax_category.as_ref().unwrap().code == "307")
    );
}

#[test]
fn exclude_words_are_trimmed_and_deduplicated_keeping_the_first() {
    let req = SearchRequest {
        exclude: vec![
            " 증여 ".into(),
            "양도".into(),
            "증여".into(),
            "양도\t".into(),
        ],
        ..request("상속주택")
    };
    assert_eq!(sent_param_data(&req)["exclVcbCtl"], json!(["증여", "양도"]));
}

#[test]
fn several_tax_categories_are_sent_as_codes_in_order_without_duplicates() {
    let req = SearchRequest {
        tax: vec![
            TaxCategory::InheritanceGift,
            TaxCategory::Capital,
            TaxCategory::InheritanceGift,
        ],
        ..request("상속주택")
    };
    assert_eq!(
        sent_param_data(&req)["ntstTlawClCdList"],
        json!(["308", "307"])
    );
}

#[test]
fn date_field_selects_the_date_the_range_applies_to() {
    let range = SearchRequest {
        from: Some("2025-01-01".into()),
        to: Some("2025-12-31".into()),
        ..request("상속주택")
    };
    for (field, base) in [
        (DateField::Produced, "DCM_RGT_DTM"),
        (DateField::Registered, "FRS_RGT_DTM"),
    ] {
        let param = sent_param_data(&SearchRequest {
            date_field: Some(field),
            ..range.clone()
        });
        assert_eq!(param["schDtBase"], base, "{field:?}");
        assert_eq!(param["bltnStrtDt"], "20250101");
        assert_eq!(param["bltnEndDt"], "20251231");
    }
}

#[test]
fn sort_values_map_to_source_sort_fields() {
    for (sort, field) in [
        (Sort::ProducedDesc, "DCM_RGT_DTM/DESC"),
        (Sort::ProducedAsc, "DCM_RGT_DTM/ASC"),
        (Sort::RegisteredDesc, "FRS_RGT_DTM/DESC"),
        (Sort::RegisteredAsc, "FRS_RGT_DTM/ASC"),
    ] {
        let param = sent_param_data(&SearchRequest {
            sort,
            ..request("상속주택")
        });
        assert_eq!(param["sortField"], field, "{sort:?}");
    }
}

#[test]
fn exclude_boundaries_are_accepted() {
    let req = SearchRequest {
        exclude: (0..9)
            .map(|i| format!("제외{i}"))
            .chain(["가".repeat(50)])
            .collect(),
        ..request("상속주택")
    };
    assert_eq!(
        sent_param_data(&req)["exclVcbCtl"]
            .as_array()
            .unwrap()
            .len(),
        10
    );
}

#[test]
fn exclude_count_is_checked_on_the_given_values_and_the_reason_names_the_range() {
    let req = SearchRequest {
        exclude: vec!["증여".into(); 11],
        ..request("a")
    };
    let Err(Error::InvalidArgument {
        argument, reason, ..
    }) = req.validate()
    else {
        panic!("InvalidArgument가 아니다");
    };
    assert_eq!(argument, "--exclude");
    assert!(reason.contains("10"), "{reason}");
    let long = SearchRequest {
        exclude: vec!["가".repeat(51)],
        ..request("a")
    };
    let Err(Error::InvalidArgument { reason, .. }) = long.validate() else {
        panic!("InvalidArgument가 아니다");
    };
    assert!(reason.contains("1자 이상 50자 이하"), "{reason}");
}

#[test]
fn normalized_request_trims_query_and_deduplicates_exclude_and_tax() {
    let req = SearchRequest {
        exclude: vec![" 증여 ".into(), "증여".into(), "양도".into()],
        tax: vec![
            TaxCategory::Capital,
            TaxCategory::Capital,
            TaxCategory::Other,
        ],
        ..request("  상속주택 ")
    };
    let normalized = req.normalized().unwrap();
    assert_eq!(normalized.query, "상속주택");
    assert_eq!(normalized.exclude, ["증여", "양도"]);
    assert_eq!(normalized.tax, [TaxCategory::Capital, TaxCategory::Other]);
}

/// 표본 응답의 `top`을 비워 전체 건수를 모르게 하고, 본문을 `rows`로 바꾼 응답.
fn body_without_total(rows: &[usize]) -> String {
    let mut value: Value = serde_json::from_str(&sample_json("search-inquiry-page1")).unwrap();
    let data = &mut value["data"]["ASIPDI002PR01"];
    let original = data["body"].as_array().unwrap().clone();
    data["body"] = Value::Array(rows.iter().map(|&i| original[i].clone()).collect());
    data["top"] = json!([]);
    value.to_string()
}

#[test]
fn more_rows_than_limit_is_unexpected_structure() {
    let req = SearchRequest {
        limit: 1,
        ..request("상속주택")
    };
    let error = search_with(&sample_json("search-inquiry-page1"), &req).unwrap_err();
    assert!(
        matches!(
            error,
            Error::SourceFormat {
                reason: FormatReason::UnexpectedStructure,
                ..
            }
        ),
        "{error:?}"
    );
}

#[test]
fn duplicate_doc_id_in_a_page_keeps_the_first_row() {
    let result = search_with(
        &body_without_total(&[0, 1, 0]),
        &SearchRequest {
            limit: 3,
            ..request("상속주택")
        },
    )
    .unwrap();
    let ids: Vec<_> = result.items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["200000000000024072", "200000000000023677"]);
    assert_eq!(result.pagination.returned, 2);
}

#[test]
fn dedupe_does_not_end_paging_early_when_total_is_unknown() {
    // 원천이 limit만큼 행을 보냈으니 다음 쪽이 있을 수 있다. 중복을 뺀 건수로 판단하면 여기서 끝나 버린다.
    let result = search_with(&body_without_total(&[0, 0]), &request("상속주택")).unwrap();
    assert_eq!(result.items.len(), 1);
    let p = &result.pagination;
    assert_eq!((p.returned, p.has_more, p.next_page), (1, None, Some(2)));
}

#[test]
fn short_raw_page_with_duplicates_still_ends_paging() {
    let result = search_with(
        &body_without_total(&[0, 0]),
        &SearchRequest {
            limit: 3,
            ..request("상속주택")
        },
    )
    .unwrap();
    let p = &result.pagination;
    assert_eq!(
        (p.returned, p.has_more, p.next_page),
        (1, Some(false), None)
    );
}

#[test]
fn dedupe_with_known_total_uses_the_total_for_has_more() {
    let mut value: Value = serde_json::from_str(&sample_json("search-inquiry-page1")).unwrap();
    let body = value["data"]["ASIPDI002PR01"]["body"]
        .as_array_mut()
        .unwrap();
    let first = body[0].clone();
    body[1] = first;
    let result = search_with(&value.to_string(), &request("상속주택")).unwrap();
    let p = &result.pagination;
    assert_eq!(
        (p.returned, p.total, p.has_more, p.next_page),
        (1, Some(6636), Some(true), Some(2))
    );
}

#[test]
fn sort_and_date_field_names_are_the_cli_values() {
    assert_eq!(DateField::Produced.as_str(), "produced");
    assert_eq!(DateField::Registered.as_str(), "registered");
    assert_eq!(Sort::ProducedDesc.as_str(), "produced-desc");
    assert_eq!(Sort::ProducedAsc.as_str(), "produced-asc");
    assert_eq!(Sort::RegisteredDesc.as_str(), "registered-desc");
    assert_eq!(Sort::RegisteredAsc.as_str(), "registered-asc");
}

#[test]
fn tax_category_table_matches_the_code_list_sample() {
    let sample: Value =
        serde_json::from_str(&sample("source-samples/codes-tax-19387.response.json")).unwrap();
    let entries = sample["data"]["ACMCMA001MR01"][0]["cmCodeDVOList"]
        .as_array()
        .unwrap();
    let from_sample: Vec<(&str, &str)> = entries
        .iter()
        .map(|e| {
            (
                e["cdVval"].as_str().unwrap(),
                e["cdVvalKrnNm"].as_str().unwrap(),
            )
        })
        .collect();
    let from_table: Vec<(&str, &str)> = TaxCategory::ALL
        .iter()
        .map(|t| (t.code(), t.name()))
        .collect();
    assert_eq!(from_table, from_sample);
}

// ---------- --date-field는 날짜 범위와 함께만 ----------

#[test]
fn explicit_date_field_without_a_date_range_is_rejected_by_validate_and_search() {
    for field in [DateField::Produced, DateField::Registered] {
        let req = SearchRequest {
            date_field: Some(field),
            ..request("상속주택")
        };
        for result in [req.validate(), req.normalized().map(drop)] {
            let Err(Error::InvalidArgument {
                argument,
                value,
                reason,
            }) = result
            else {
                panic!("InvalidArgument가 아니다: {field:?}");
            };
            assert_eq!(argument, "--date-field");
            assert_eq!(value, field.as_str());
            assert!(reason.contains("--from"), "{reason}");
        }
        let (client, fake) = client_with(FakeTransport::new(vec![]));
        assert!(matches!(
            client.search(&req),
            Err(Error::InvalidArgument {
                argument: "--date-field",
                ..
            })
        ));
        assert!(fake.requests.borrow().is_empty());
    }
}

#[test]
fn explicit_date_field_with_either_bound_is_accepted_and_keeps_being_explicit() {
    for (from, to) in [(Some("2025-01-01"), None), (None, Some("2025-12-31"))] {
        let req = SearchRequest {
            date_field: Some(DateField::Produced),
            from: from.map(Into::into),
            to: to.map(Into::into),
            ..request("상속주택")
        };
        assert!(req.validate().is_ok());
        // 정리한 요청도 명시 여부를 잃지 않는다.
        assert_eq!(
            req.normalized().unwrap().date_field,
            Some(DateField::Produced)
        );
        assert_eq!(sent_param_data(&req)["schDtBase"], "DCM_RGT_DTM");
    }
}

#[test]
fn omitted_date_field_needs_no_range_and_means_produced() {
    let req = request("상속주택");
    assert!(req.validate().is_ok());
    assert_eq!(req.normalized().unwrap().date_field, None);
    assert_eq!(sent_param_data(&req)["schDtBase"], "DCM_RGT_DTM");
}

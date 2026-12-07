//! `NtsClient::get_by_id` 테스트. 원천 응답은 docs/architecture/source-samples의 표본을 쓴다.

mod support;

use std::rc::Rc;

use serde_json::{Value, json};
use support::{FakeTransport, assert_matches_schema_def, response, sample};
use taxsift_ingest_core::http::{Request, Response, Transport, TransportError};
use taxsift_ingest_core::model::FullTextStatus;
use taxsift_ingest_core::nts::{
    BASE_URL, ConclusionStatus, Document, Group, NtsClient, NtsType, RelatedPage,
};
use taxsift_ingest_core::{Error, FormatReason, NotFoundTarget};

const ID: &str = "200000000000024111";

fn sample_body() -> String {
    sample("source-samples/detail-advance-ruling.response.json")
}

/// 표본 응답을 고쳐 만든 본문.
fn modified(edit: impl FnOnce(&mut Value)) -> String {
    let mut value: Value = serde_json::from_str(&sample_body()).unwrap();
    edit(&mut value["data"]["ASIQTB002PR01"]);
    value.to_string()
}

fn get(body: &str, max_chars: usize, offset: usize) -> Result<Document, Error> {
    NtsClient::new(FakeTransport::json(body), BASE_URL).get_by_id(
        ID,
        max_chars,
        offset,
        RelatedPage::default(),
    )
}

/// 관련 문서 쪽을 정해 조회한다.
fn get_related(body: &str, offset: usize, limit: usize) -> Result<Document, Error> {
    NtsClient::new(FakeTransport::json(body), BASE_URL).get_by_id(
        ID,
        200_000,
        0,
        RelatedPage { offset, limit },
    )
}

/// 관련 문서가 `count`건인 본문. 항목 `i`의 ID는 `2000000000000{i:05}`, 문서번호는 `사전-2026-법규재산-{i}`다.
fn body_with_related(count: usize) -> String {
    modified(|d| {
        let row = d["trilPsagList"][0].clone();
        let rows: Vec<Value> = (0..count)
            .map(|i| {
                let mut r = row.clone();
                r["ntstDcmId"] = json!(format!("2000000000000{i:05}"));
                r["ntstDcmDscmCntn"] = json!(format!("사전-2026-법규재산-{i}"));
                r
            })
            .collect();
        d["trilPsagList"] = Value::Array(rows);
    })
}

fn get_ok(body: &str) -> Document {
    get(body, 200_000, 0).unwrap()
}

/// 요청 기록을 들여다볼 수 있게 `FakeTransport`를 공유하는 전송.
struct Shared(Rc<FakeTransport>);

impl Transport for Shared {
    fn send(&self, request: &Request) -> Result<Response, TransportError> {
        self.0.send(request)
    }
}

fn form_value(request: &Request, key: &str) -> String {
    request
        .form
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.clone())
        .unwrap_or_else(|| panic!("form에 {key}가 없다"))
}

#[test]
fn advance_ruling_sample_maps_every_field() {
    let doc = get_ok(&sample_body());
    assert_eq!(doc.id, ID);
    assert_eq!(doc.document_number, "사전-2026-법규재산-1381");
    assert_eq!(doc.group, Some(Group::Ruling));
    assert_eq!(doc.nts_type, Some(NtsType::AdvanceRuling));
    assert_eq!(doc.type_code, "01");
    assert_eq!(doc.type_name, Some("사전답변"));
    assert_eq!(
        doc.title,
        "거소신고증을 발급받은 상속인이 비거주자에 대한 상속세 신고기한 특례를 적용받을 수 있는지 여부"
    );
    assert_eq!(
        doc.summary.as_deref(),
        Some(
            "상속인이 외국에 주소를 둔 경우에 해당하는지 여부는 주민등록 여부뿐만 아니라 생계를 같이하는 가족 및 자산의 유무 등 생활관계의 객관적 사실에 따라 판단할 사항임"
        )
    );
    assert_eq!(doc.conclusion.status, ConclusionStatus::Provided);
    let conclusion = doc.conclusion.text.as_deref().unwrap();
    assert!(conclusion.starts_with("귀 사전답변 신청의 경우"));
    assert!(conclusion.ends_with("판단할 사항입니다."));
    let tax = doc.tax_category.as_ref().unwrap();
    assert_eq!(
        (tax.code.as_str(), tax.name.as_deref()),
        ("308", Some("상속증여세"))
    );
    assert_eq!(doc.decision_type_code.as_deref(), Some("ZZ"));
    let org = doc.producing_org.as_ref().unwrap();
    assert_eq!(
        (org.code.as_str(), org.name.as_deref()),
        ("01", Some("국세청"))
    );
    assert_eq!(doc.produced_date.value.as_deref(), Some("2026-10-29"));
    assert_eq!(doc.produced_date.raw, "20261029");
    let registered = doc.registered_at.as_ref().unwrap();
    assert_eq!(registered.value.as_deref(), Some("2026-10-30T16:35:10"));
    assert_eq!(registered.raw, "20261030163510");
    assert_eq!(doc.related_laws.len(), 1);
    assert_eq!(doc.related_laws[0].name, "상속세 및 증여세법 제67조");
    assert_eq!(doc.related_documents.total, 1);
    assert!(!doc.related_documents.truncated);
    assert_eq!(doc.related_documents.items.len(), 1);
    assert_eq!(doc.related_documents.items[0].id, ID);
    assert_eq!(
        doc.related_documents.items[0].document_number,
        "사전-2026-법규재산-1381"
    );
    assert_eq!(doc.related_documents.items[0].produced_date.raw, "20261029");
    assert_eq!(doc.attachments, None);
    assert_eq!(doc.full_text.status, FullTextStatus::Provided);
    let text = doc.full_text.text.as_deref().unwrap();
    assert!(text.starts_with("1. 사실관계\n○ 상속인 甲은 미국으로 이민을"));
    assert!(text.contains("\n2. 질의내용\n"));
    assert_eq!(doc.full_text.offset, 0);
    assert!(!doc.full_text.truncated);
    assert_eq!(doc.full_text.next_offset, None);
    assert_eq!(
        doc.url,
        "https://taxlaw.nts.go.kr/qt/USEQTA002P.do?ntstDcmId=200000000000024111"
    );
}

#[test]
fn sample_output_matches_document_schema() {
    let doc = get_ok(&sample_body());
    let value = serde_json::to_value(&doc).unwrap();
    assert_matches_schema_def(&value, "document");
    assert_eq!(value["attachments"], Value::Null);
    assert_eq!(value["type"], "advance-ruling");
}

#[test]
fn input_identifiers_are_not_serialized() {
    let text = serde_json::to_string(&get_ok(&sample_body())).unwrap();
    assert!(!text.contains("MASKED"));
    assert!(!text.contains("inpt"));
    assert!(!text.contains("UserId"));
}

#[test]
fn missing_document_returns_not_found_with_id() {
    let body = sample("source-samples/detail-missing-id.response.json");
    let err = get(&body, 1000, 0).unwrap_err();
    match err {
        Error::NotFound {
            target: NotFoundTarget::Document { id },
        } => assert_eq!(id, ID),
        other => panic!("not_found여야 한다: {other:?}"),
    }
}

#[test]
fn response_for_another_document_id_is_source_format_error() {
    // 원천이 다른 문서를 돌려주면 요청한 문서인 것처럼 출력하지 않는다.
    let body = modified(|d| d["dcmDVO"]["ntstDcmId"] = json!("200000000000024072"));
    let err = get(&body, 1000, 0).unwrap_err();
    assert!(
        matches!(
            err,
            Error::SourceFormat {
                reason: FormatReason::UnexpectedStructure,
                ..
            }
        ),
        "{err:?}"
    );
}

#[test]
fn conclusion_equal_to_notice_sentence_is_notice_only() {
    let body = modified(|d| d["dcmDVO"]["ntstDcmCntn"] = json!(" 판결 내용은 붙임과 같습니다.\n"));
    let doc = get_ok(&body);
    assert_eq!(doc.conclusion.status, ConclusionStatus::NoticeOnly);
    assert_eq!(
        doc.conclusion.text.as_deref(),
        Some("판결 내용은 붙임과 같습니다.")
    );
}

#[test]
fn conclusion_blank_is_not_provided_with_null_text() {
    let body = modified(|d| d["dcmDVO"]["ntstDcmCntn"] = json!("  \n "));
    let doc = get_ok(&body);
    assert_eq!(doc.conclusion.status, ConclusionStatus::NotProvided);
    assert_eq!(doc.conclusion.text, None);
    assert_matches_schema_def(&serde_json::to_value(&doc).unwrap(), "document");
}

#[test]
fn conclusion_missing_is_not_provided() {
    let body = modified(|d| d["dcmDVO"]["ntstDcmCntn"] = Value::Null);
    assert_eq!(
        get_ok(&body).conclusion.status,
        ConclusionStatus::NotProvided
    );
}

#[test]
fn conclusion_with_other_text_is_provided() {
    let body =
        modified(|d| d["dcmDVO"]["ntstDcmCntn"] = json!("판결 내용은 붙임과 같습니다. 추가"));
    let doc = get_ok(&body);
    assert_eq!(doc.conclusion.status, ConclusionStatus::Provided);
    assert_eq!(
        doc.conclusion.text.as_deref(),
        Some("판결 내용은 붙임과 같습니다. 추가")
    );
}

#[test]
fn related_documents_over_twenty_keep_first_twenty_and_total() {
    let body = modified(|d| {
        let row = d["trilPsagList"][0].clone();
        let rows: Vec<Value> = (0..25)
            .map(|i| {
                let mut r = row.clone();
                r["ntstDcmId"] = json!(format!("2000000000000{i:05}"));
                r["ntstDcmDscmCntn"] = json!(format!("사전-2026-법규재산-{i}"));
                r
            })
            .collect();
        d["trilPsagList"] = Value::Array(rows);
    });
    let doc = get_ok(&body);
    let related = &doc.related_documents;
    assert_eq!(related.total, 25);
    assert!(related.truncated);
    assert_eq!(related.items.len(), 20);
    assert_eq!(related.items[0].id, "200000000000000000");
    assert_eq!(related.items[19].document_number, "사전-2026-법규재산-19");
    assert_matches_schema_def(&serde_json::to_value(&doc).unwrap(), "document");
}

#[test]
fn related_documents_exactly_twenty_are_not_truncated() {
    let body = modified(|d| {
        let row = d["trilPsagList"][0].clone();
        d["trilPsagList"] = Value::Array(vec![row; 20]);
    });
    let related = get_ok(&body).related_documents;
    assert_eq!(
        (related.total, related.truncated, related.items.len()),
        (20, false, 20)
    );
}

#[test]
fn related_documents_null_list_is_empty() {
    let body = modified(|d| d["trilPsagList"] = Value::Null);
    let related = get_ok(&body).related_documents;
    assert_eq!(
        (related.total, related.truncated, related.items.len()),
        (0, false, 0)
    );
}

#[test]
fn related_documents_not_array_is_source_format_error() {
    let body = modified(|d| d["trilPsagList"] = json!("x"));
    assert!(matches!(
        get(&body, 1000, 0),
        Err(Error::SourceFormat {
            reason: FormatReason::UnexpectedStructure,
            ..
        })
    ));
}

#[test]
fn related_documents_default_page_is_the_first_twenty_with_next_offset() {
    let doc = get(&body_with_related(25), 200_000, 0).unwrap();
    let r = &doc.related_documents;
    assert_eq!(
        (r.total, r.offset, r.returned, r.truncated, r.next_offset),
        (25, 0, 20, true, Some(20))
    );
    assert_eq!(r.items.len(), 20);
    assert_eq!(r.items[19].id, "200000000000000019");
    assert_matches_schema_def(&serde_json::to_value(&doc).unwrap(), "document");
}

#[test]
fn related_offset_returns_the_remaining_items_without_next_offset() {
    let doc = get_related(&body_with_related(25), 20, 20).unwrap();
    let r = &doc.related_documents;
    assert_eq!(
        (r.total, r.offset, r.returned, r.truncated, r.next_offset),
        (25, 20, 5, false, None)
    );
    assert_eq!(r.items.len(), 5);
    assert_eq!(r.items[0].id, "200000000000000020");
    assert_eq!(r.items[4].document_number, "사전-2026-법규재산-24");
    assert_matches_schema_def(&serde_json::to_value(&doc).unwrap(), "document");
}

#[test]
fn related_limit_of_one_thousand_returns_a_thousand_items_in_source_order() {
    let body = body_with_related(1001);
    let doc = get_related(&body, 0, 1000).unwrap();
    let r = &doc.related_documents;
    assert_eq!(
        (r.total, r.offset, r.returned, r.truncated, r.next_offset),
        (1001, 0, 1000, true, Some(1000))
    );
    assert_eq!(r.items[999].document_number, "사전-2026-법규재산-999");
    assert_matches_schema_def(&serde_json::to_value(&doc).unwrap(), "document");

    let last = get_related(&body, 1000, 1000).unwrap().related_documents;
    assert_eq!(
        (last.offset, last.returned, last.truncated, last.next_offset),
        (1000, 1, false, None)
    );
    assert_eq!(last.items[0].id, "200000000000001000");
}

#[test]
fn related_limit_outside_one_to_one_thousand_is_rejected_without_request() {
    for limit in [0, 1001] {
        let transport = Rc::new(FakeTransport::new(vec![]));
        let client = NtsClient::new(Shared(transport.clone()), BASE_URL);
        match client.get_by_id(ID, 1000, 0, RelatedPage { offset: 0, limit }) {
            Err(Error::InvalidArgument {
                argument, value, ..
            }) => assert_eq!((argument, value), ("--related-limit", limit.to_string())),
            other => panic!("invalid_argument여야 한다: {other:?}"),
        }
        assert!(transport.requests.borrow().is_empty());
    }
}

#[test]
fn related_offset_at_or_beyond_total_is_invalid_argument() {
    for offset in [25, 26] {
        match get_related(&body_with_related(25), offset, 20) {
            Err(Error::InvalidArgument {
                argument, value, ..
            }) => assert_eq!((argument, value), ("--related-offset", offset.to_string())),
            other => panic!("invalid_argument여야 한다: {other:?}"),
        }
    }
}

#[test]
fn related_offset_zero_is_accepted_for_an_empty_list_but_one_is_not() {
    let body = modified(|d| d["trilPsagList"] = Value::Null);
    let r = get_related(&body, 0, 20).unwrap().related_documents;
    assert_eq!(
        (r.total, r.offset, r.returned, r.truncated, r.next_offset),
        (0, 0, 0, false, None)
    );
    assert!(matches!(
        get_related(&body, 1, 20),
        Err(Error::InvalidArgument {
            argument: "--related-offset",
            ..
        })
    ));
}

#[test]
fn html_entry_absent_gives_not_provided_full_text() {
    let body = modified(|d| {
        d["dcmHwpEditorDVOList"]
            .as_array_mut()
            .unwrap()
            .retain(|e| e["dcmFleTy"] != "html")
    });
    let doc = get_ok(&body);
    assert_eq!(doc.full_text.status, FullTextStatus::NotProvided);
    assert_eq!(doc.full_text.text, None);
    assert_eq!(doc.full_text.total_chars, None);
    assert_matches_schema_def(&serde_json::to_value(&doc).unwrap(), "document");
}

#[test]
fn html_entry_blank_gives_provided_empty_full_text() {
    // output-contract.md 5절: 본문이 빈 문자열이면 provided, total_chars 0이다.
    // not_provided는 원천이 본문 자체를 주지 않았을 때만이다.
    let body = modified(|d| {
        for e in d["dcmHwpEditorDVOList"].as_array_mut().unwrap() {
            if e["dcmFleTy"] == "html" {
                e["dcmFleByte"] = json!("  \n");
            }
        }
    });
    let full_text = get_ok(&body).full_text;
    assert_eq!(full_text.status, FullTextStatus::Provided);
    assert_eq!(full_text.total_chars, Some(0));
}

#[test]
fn hwp_list_that_is_not_an_array_is_source_format_error() {
    let body = modified(|d| d["dcmHwpEditorDVOList"] = json!({"dcmFleTy": "html"}));
    let err = get(&body, 1000, 0).unwrap_err();
    assert!(
        matches!(
            err,
            Error::SourceFormat {
                reason: FormatReason::UnexpectedStructure,
                ..
            }
        ),
        "{err:?}"
    );
}

#[test]
fn hwp_list_null_gives_not_provided_full_text() {
    let body = modified(|d| d["dcmHwpEditorDVOList"] = Value::Null);
    assert_eq!(get_ok(&body).full_text.status, FullTextStatus::NotProvided);
}

fn body_with_html(html: &str) -> String {
    modified(|d| {
        for e in d["dcmHwpEditorDVOList"].as_array_mut().unwrap() {
            if e["dcmFleTy"] == "html" {
                e["dcmFleByte"] = json!(html);
            }
        }
    })
}

#[test]
fn max_chars_truncates_and_sets_next_offset() {
    let body = body_with_html("<p>가나다라마</p><p>바사</p>");
    // 본문은 "가나다라마\n바사" 8자다.
    let doc = get(&body, 3, 0).unwrap();
    let ft = &doc.full_text;
    assert_eq!(ft.text.as_deref(), Some("가나다"));
    assert_eq!(ft.returned_chars, 3);
    assert_eq!(ft.total_chars, Some(8));
    assert!(ft.truncated);
    assert_eq!(ft.next_offset, Some(3));
    assert_matches_schema_def(&serde_json::to_value(&doc).unwrap(), "document");
}

#[test]
fn offset_continues_and_last_slice_has_no_next_offset() {
    let body = body_with_html("<p>가나다라마</p><p>바사</p>");
    let ft = get(&body, 10, 5).unwrap().full_text;
    assert_eq!(ft.text.as_deref(), Some("\n바사"));
    assert_eq!(ft.offset, 5);
    assert!(!ft.truncated);
    assert_eq!(ft.next_offset, None);
}

#[test]
fn offset_beyond_text_length_is_invalid_argument() {
    let body = body_with_html("<p>가나다라마</p><p>바사</p>");
    let err = get(&body, 10, 8).unwrap_err();
    assert!(matches!(
        err,
        Error::InvalidArgument {
            argument: "--offset",
            ..
        }
    ));
}

#[test]
fn offset_with_missing_html_is_invalid_argument() {
    let body = modified(|d| d["dcmHwpEditorDVOList"] = Value::Null);
    assert!(matches!(
        get(&body, 10, 1),
        Err(Error::InvalidArgument {
            argument: "--offset",
            ..
        })
    ));
}

#[test]
fn unknown_type_code_gives_none_type_fields() {
    let body = modified(|d| d["dcmDVO"]["ntstDcmClCd"] = json!("04"));
    let doc = get_ok(&body);
    assert_eq!(doc.nts_type, None);
    assert_eq!(doc.group, None);
    assert_eq!(doc.type_name, None);
    assert_eq!(doc.type_code, "04");
    let value = serde_json::to_value(&doc).unwrap();
    assert_eq!(value["type"], Value::Null);
}

#[test]
fn court_code_maps_to_precedent_group_and_name() {
    let body = modified(|d| d["dcmDVO"]["ntstDcmClCd"] = json!("09"));
    let doc = get_ok(&body);
    assert_eq!(doc.group, Some(Group::Precedent));
    assert_eq!(doc.nts_type, Some(NtsType::Court));
    assert_eq!(doc.type_name, Some("판례"));
    assert_matches_schema_def(&serde_json::to_value(&doc).unwrap(), "document");
}

#[test]
fn producing_org_names_follow_the_source_code_table() {
    let name = |code: &str| {
        let body = modified(|d| d["dcmDVO"]["ntstDcmSrcsOrgnClCd"] = json!(code));
        get_ok(&body).producing_org.unwrap().name
    };
    // 국세법령문서출처기관구분코드(공통코드 19425, source-samples/codes-19425)
    for (code, expected) in [
        ("01", "국세청"),
        ("02", "기획재정부"),
        ("03", "법제처"),
        ("04", "조세심판원"),
        ("05", "감사원"),
        ("06", "재정경제부"),
        ("51", "지방법원"),
        ("52", "행정법원"),
        ("53", "고등법원"),
        ("54", "대법원"),
        ("55", "헌법재판소"),
        ("99", "기타"),
        ("ZZ", "해당없음"),
    ] {
        assert_eq!(name(code).as_deref(), Some(expected), "{code}");
    }
    // 코드표에 없는 코드는 이름을 지어내지 않는다.
    assert_eq!(name("07"), None);
}

#[test]
fn optional_fields_blank_become_null() {
    let body = modified(|d| {
        let dcm = &mut d["dcmDVO"];
        dcm["ntstDcmGistCntn"] = json!(" ");
        dcm["ntstTlawClCd"] = json!("  ");
        dcm["ntstDcmDcsClCd"] = Value::Null;
        dcm["ntstDcmSrcsOrgnClCd"] = Value::Null;
        dcm["frsRgtDtm"] = Value::Null;
        d["dcmRltnStttList"] = Value::Null;
    });
    let doc = get_ok(&body);
    assert_eq!(doc.summary, None);
    assert_eq!(doc.tax_category, None);
    assert_eq!(doc.decision_type_code, None);
    assert_eq!(doc.producing_org, None);
    assert_eq!(doc.registered_at, None);
    assert!(doc.related_laws.is_empty());
    assert_matches_schema_def(&serde_json::to_value(&doc).unwrap(), "document");
}

#[test]
fn related_laws_are_trimmed_and_blank_names_skipped() {
    let body = modified(|d| {
        d["dcmRltnStttList"] = json!([
            {"ntstTextNm": " 소득세법 제94조 "},
            {"ntstTextNm": "  "},
            {"ntstTextNm": null},
        ]);
    });
    let names: Vec<_> = get_ok(&body)
        .related_laws
        .into_iter()
        .map(|l| l.name)
        .collect();
    assert_eq!(names, ["소득세법 제94조"]);
}

#[test]
fn required_fields_missing_or_blank_are_source_format_errors() {
    for key in [
        "ntstDcmId",
        "ntstDcmDscmCntn",
        "ntstDcmTtl",
        "ntstDcmClCd",
        "ntstDcmRgtDt",
    ] {
        for value in [Value::Null, json!("  ")] {
            let body = modified(|d| d["dcmDVO"][key] = value.clone());
            assert!(
                matches!(
                    get(&body, 1000, 0),
                    Err(Error::SourceFormat {
                        reason: FormatReason::UnexpectedStructure,
                        ..
                    })
                ),
                "{key}가 {value}이면 형식 오류여야 한다"
            );
        }
    }
}

#[test]
fn highlight_markers_in_document_number_are_removed() {
    let body = modified(|d| d["dcmDVO"]["ntstDcmDscmCntn"] = json!("<!HS>사전<!HE>-2026-1"));
    assert_eq!(get_ok(&body).document_number, "사전-2026-1");
}

#[test]
fn invalid_arguments_are_rejected_without_request() {
    let cases: [(&str, usize, &str); 5] = [
        ("", 1000, "--id"),
        ("12a", 1000, "--id"),
        ("１２", 1000, "--id"),
        (ID, 0, "--max-chars"),
        (ID, 200_001, "--max-chars"),
    ];
    for (id, max_chars, argument) in cases {
        let transport = Rc::new(FakeTransport::new(vec![]));
        let client = NtsClient::new(Shared(transport.clone()), BASE_URL);
        match client.get_by_id(id, max_chars, 0, RelatedPage::default()) {
            Err(Error::InvalidArgument { argument: a, .. }) => assert_eq!(a, argument),
            other => panic!("invalid_argument여야 한다: {other:?}"),
        }
        assert!(transport.requests.borrow().is_empty());
    }
}

#[test]
fn boundary_max_chars_values_are_accepted() {
    for max_chars in [1, 200_000] {
        assert!(get(&sample_body(), max_chars, 0).is_ok());
    }
}

#[test]
fn request_posts_action_id_and_param_data() {
    let transport = Rc::new(FakeTransport::json(&sample_body()));
    let client = NtsClient::new(Shared(transport.clone()), BASE_URL);
    client
        .get_by_id(ID, 1000, 0, RelatedPage::default())
        .unwrap();
    let requests = transport.requests.borrow();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(form_value(request, "actionId"), "ASIQTB002PR01");
    let param: Value = serde_json::from_str(&form_value(request, "paramData")).unwrap();
    assert_eq!(param, json!({"dcmDVO": {"ntstDcmId": ID}}));
}

#[test]
fn status_fail_is_source_error() {
    let body = json!({"status": "FAIL", "message": "x", "data": null}).to_string();
    assert!(matches!(
        get(&body, 1000, 0),
        Err(Error::SourceError { .. })
    ));
}

#[test]
fn html_response_is_source_format_not_json() {
    let transport = FakeTransport::new(vec![Ok(response(200, Some("text/html"), "<html></html>"))]);
    let err = NtsClient::new(transport, BASE_URL)
        .get_by_id(ID, 1000, 0, RelatedPage::default())
        .unwrap_err();
    assert!(matches!(
        err,
        Error::SourceFormat {
            reason: FormatReason::NotJson,
            ..
        }
    ));
}

#[test]
fn http_500_is_source_format_http_status() {
    let transport = FakeTransport::new(vec![Ok(response(500, Some("application/json"), "{}"))]);
    let err = NtsClient::new(transport, BASE_URL)
        .get_by_id(ID, 1000, 0, RelatedPage::default())
        .unwrap_err();
    assert!(matches!(
        err,
        Error::SourceFormat {
            reason: FormatReason::HttpStatus,
            ..
        }
    ));
}

#[test]
fn html_body_over_the_size_limit_is_source_format_error() {
    // 속성 중복 검사 등 파서의 이차 시간을 막는 상한(1 MiB). 실측 본문 최대는 111KB였다.
    let html = "가".repeat(400_000); // 1,200,000바이트
    let err = get(&body_with_html(&html), 1000, 0).unwrap_err();
    assert!(
        matches!(
            err,
            Error::SourceFormat {
                reason: FormatReason::UnexpectedStructure,
                ..
            }
        ),
        "{err:?}"
    );
}

#[test]
fn html_body_at_the_size_limit_is_converted() {
    let html = "a".repeat(1 << 20);
    let full_text = get(&body_with_html(&html), 10, 0).unwrap().full_text;
    assert_eq!(full_text.total_chars, Some(1 << 20));
}

#[test]
fn tax_category_name_comes_from_the_code_table_and_is_null_for_unknown_codes() {
    for (code, name) in [
        ("301", Some("국세기본")),
        ("307", Some("양도소득세")),
        ("999", Some("기타")),
        ("304", None),
        ("123", None),
    ] {
        let doc = get_ok(&modified(|d| d["dcmDVO"]["ntstTlawClCd"] = json!(code)));
        let tax = doc.tax_category.unwrap();
        assert_eq!(tax.code, code);
        assert_eq!(tax.name.as_deref(), name, "{code}");
    }
}

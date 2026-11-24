//! `NtsClient::get_by_number` 테스트. 검색 응답은 손으로 만든 것과 실측 표본을 쓴다.

mod support;

use std::rc::Rc;

use serde_json::{Value, json};
use support::{FakeTransport, assert_matches_schema_def, response, sample};
use taxsift_ingest_core::http::{Request, Response, Transport, TransportError};
use taxsift_ingest_core::nts::{BASE_URL, Group, NtsClient, RelatedPage};
use taxsift_ingest_core::{Error, FormatReason, NotFoundTarget};

/// 요청 기록을 테스트가 들여다볼 수 있게 `FakeTransport`를 공유하는 전송.
struct Shared(Rc<FakeTransport>);

impl Transport for Shared {
    fn send(&self, request: &Request) -> Result<Response, TransportError> {
        self.0.send(request)
    }
}

fn client(responses: Vec<String>) -> (NtsClient<Shared>, Rc<FakeTransport>) {
    let fake = Rc::new(FakeTransport::new(
        responses
            .iter()
            .map(|body| Ok(response(200, Some("application/json"), body)))
            .collect(),
    ));
    (NtsClient::new(Shared(fake.clone()), BASE_URL), fake)
}

fn form_value(request: &Request, key: &str) -> String {
    request
        .form
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.clone())
        .unwrap_or_else(|| panic!("form에 {key}가 없다"))
}

fn param_data(request: &Request) -> Value {
    serde_json::from_str(&form_value(request, "paramData")).unwrap()
}

#[test]
fn blank_number_is_rejected_without_a_request() {
    let (client, fake) = client(vec![]);
    let error = client
        .get_by_number(Group::Ruling, "  \t ", 1000, 0, RelatedPage::default())
        .unwrap_err();
    assert!(
        matches!(
            &error,
            Error::InvalidArgument {
                argument: "--number",
                ..
            }
        ),
        "{error:?}"
    );
    assert!(fake.requests.borrow().is_empty());
}

#[test]
fn max_chars_out_of_range_is_rejected_without_a_request() {
    for max_chars in [0, 200_001] {
        let (client, fake) = client(vec![]);
        let error = client
            .get_by_number(
                Group::Ruling,
                "서면-2025-법규재산-4289",
                max_chars,
                0,
                RelatedPage::default(),
            )
            .unwrap_err();
        assert!(
            matches!(
                &error,
                Error::InvalidArgument {
                    argument: "--max-chars",
                    ..
                }
            ),
            "{error:?}"
        );
        assert!(fake.requests.borrow().is_empty());
    }
}

#[test]
fn related_limit_out_of_range_is_rejected_without_a_request() {
    for limit in [0, 1001] {
        let (client, fake) = client(vec![]);
        let error = client
            .get_by_number(
                Group::Ruling,
                "서면-2025-법규재산-4289",
                1000,
                0,
                RelatedPage { offset: 0, limit },
            )
            .unwrap_err();
        assert!(
            matches!(
                &error,
                Error::InvalidArgument {
                    argument: "--related-limit",
                    ..
                }
            ),
            "{error:?}"
        );
        assert!(fake.requests.borrow().is_empty());
    }
}

const NUMBER: &str = "사전-2026-법규재산-1381";
/// `detail-advance-ruling` 표본의 문서 ID.
const DETAIL_ID: &str = "200000000000024111";

/// 문서번호의 각 마디에 강조 표시를 끼운다(`서면<!HS>…` 꼴, 원천 응답과 같다).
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
        "DCM_RGT_DTM": "20261029000000",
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

/// 서로 다른 번호의 채움 행 `n`개.
fn filler(n: usize) -> Vec<Value> {
    (0..n)
        .map(|i| row(&format!("9{i:017}"), &format!("채움-2026-번호-{i}"), "02"))
        .collect()
}

fn detail_body() -> String {
    sample("source-samples/detail-advance-ruling.response.json")
}

#[test]
fn single_exact_match_in_complete_collection_returns_that_document() {
    let (client, fake) = client(vec![
        search_body(vec![row(DETAIL_ID, NUMBER, "01")]),
        detail_body(),
    ]);
    let document = client
        .get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default())
        .unwrap();
    assert_eq!(document.id, DETAIL_ID);
    assert_eq!(document.document_number, NUMBER);
    let requests = fake.requests.borrow();
    assert_eq!(requests.len(), 2);
    assert_eq!(form_value(&requests[1], "actionId"), "ASIQTB002PR01");
    assert_eq!(
        param_data(&requests[1]),
        json!({"dcmDVO": {"ntstDcmId": DETAIL_ID}})
    );
}

#[test]
fn search_request_has_no_type_filter_and_asks_for_fifty_rows_from_the_first_page() {
    let (client, fake) = client(vec![
        search_body(vec![row(DETAIL_ID, NUMBER, "01")]),
        detail_body(),
    ]);
    client
        .get_by_number(
            Group::Ruling,
            &format!("  {NUMBER}\t"),
            1000,
            0,
            RelatedPage::default(),
        )
        .unwrap();
    let requests = fake.requests.borrow();
    assert_eq!(requests[0].url, format!("{BASE_URL}/action.do"));
    assert_eq!(form_value(&requests[0], "actionId"), "ASIPDI002PR01");
    assert_eq!(
        param_data(&requests[0]),
        json!({
            "startCount": 1,
            "viewCount": 50,
            "schDtBase": "DCM_RGT_DTM",
            "bltnStrtDt": "",
            "bltnEndDt": "",
            "collectionName": "question,question_gr",
            "dcmClCdCtl": [],
            "icldVcbCtl": [NUMBER],
            "exclVcbCtl": [],
            "ntstTlawClCdList": [],
            "sortField": "DCM_RGT_DTM/DESC",
        })
    );
}

const SAMPLE_NUMBER: &str = "서면-2025-법규재산-4289";
const SAMPLE_ID: &str = "200000000000024072";

/// 상세 표본에서 문서 ID만 바꾼 응답.
fn detail_body_with_id(id: &str) -> String {
    let mut value: Value = serde_json::from_str(&detail_body()).unwrap();
    value["data"]["ASIQTB002PR01"]["dcmDVO"]["ntstDcmId"] = json!(id);
    value.to_string()
}

#[test]
fn hyphenated_compact_and_spaced_input_find_the_same_document() {
    let cases = [
        ("hyphen", SAMPLE_NUMBER),
        ("compact", "서면2025법규재산4289"),
        ("hyphen", "  서면 2025 - 법규재산\t4289 "),
        ("compact", "서면-2025-법규재산4289"),
    ];
    for (sample_name, input) in cases {
        let search = sample(&format!(
            "source-samples/search-inquiry-docno-{sample_name}.response.json"
        ));
        let (client, _) = client(vec![search, detail_body_with_id(SAMPLE_ID)]);
        let document = client
            .get_by_number(Group::Ruling, input, 1000, 0, RelatedPage::default())
            .unwrap();
        assert_eq!(document.id, SAMPLE_ID, "입력 {input:?}");
    }
}

#[test]
fn rows_with_a_different_number_are_not_counted_as_matches() {
    // 낱말 단위 검색이라 앞부분이 같은 다른 번호가 함께 걸린다.
    let (client, _) = client(vec![
        search_body(vec![
            row("200000000000000001", "서면-2025-법규재산-42890", "02"),
            row(SAMPLE_ID, SAMPLE_NUMBER, "02"),
            row("200000000000000002", "서면-2025-법규재산-428", "02"),
        ]),
        detail_body_with_id(SAMPLE_ID),
    ]);
    let document = client
        .get_by_number(
            Group::Ruling,
            SAMPLE_NUMBER,
            1000,
            0,
            RelatedPage::default(),
        )
        .unwrap();
    assert_eq!(document.id, SAMPLE_ID);
}

fn candidate_ids(candidates: &[taxsift_ingest_core::nts::Candidate]) -> Vec<&str> {
    candidates.iter().map(|c| c.id.as_str()).collect()
}

#[test]
fn two_exact_matches_in_the_group_are_ambiguous_and_none_is_picked() {
    let (client, fake) = client(vec![search_body(vec![
        row("200000000000000001", NUMBER, "01"),
        row("200000000000000002", NUMBER, "03"),
    ])]);
    let error = client
        .get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default())
        .unwrap_err();
    let Error::Ambiguous {
        number,
        complete,
        candidates,
    } = error
    else {
        panic!("Ambiguous가 아니다: {error:?}");
    };
    assert_eq!(number, NUMBER);
    assert!(complete);
    assert_eq!(
        candidate_ids(&candidates),
        ["200000000000000001", "200000000000000002"]
    );
    // 후보는 강조 표시가 지워진 문서번호와 코드로 해석한 유형을 가진다.
    assert_eq!(candidates[0].document_number, NUMBER);
    assert_eq!(candidates[0].group, Group::Ruling);
    assert_eq!(candidates[0].type_code, "01");
    assert_eq!(
        candidates[1].nts_type,
        Some(taxsift_ingest_core::nts::NtsType::StandardAdvice)
    );
    assert_eq!(candidates[0].title, "제목 200000000000000001");
    assert_eq!(fake.requests.borrow().len(), 1, "상세를 부르지 않는다");
}

#[test]
fn no_match_in_the_group_but_matches_in_the_other_group_is_type_mismatch() {
    let (client, fake) = client(vec![
        search_body(vec![row("200000000000000001", "다른-2025-번호-1", "02")]),
        search_body(vec![
            row("100000000000000001", NUMBER, "08"),
            row("100000000000000002", NUMBER, "09"),
        ]),
    ]);
    let error = client
        .get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default())
        .unwrap_err();
    let Error::TypeMismatch {
        expected_group,
        actual_group,
        candidates,
    } = error
    else {
        panic!("TypeMismatch가 아니다: {error:?}");
    };
    assert_eq!(expected_group, Group::Ruling);
    assert_eq!(actual_group, Group::Precedent);
    assert_eq!(
        candidate_ids(&candidates),
        ["100000000000000001", "100000000000000002"]
    );
    assert_eq!(candidates[0].group, Group::Precedent);
    assert_eq!(
        candidates[0].nts_type,
        Some(taxsift_ingest_core::nts::NtsType::Tribunal)
    );
    let requests = fake.requests.borrow();
    assert_eq!(requests.len(), 2);
    assert_eq!(
        param_data(&requests[1])["collectionName"],
        "precedent,precedent_gr"
    );
    assert_eq!(param_data(&requests[1])["dcmClCdCtl"], json!([]));
}

#[test]
fn no_match_in_either_complete_collection_is_not_found_with_the_number() {
    let (client, fake) = client(vec![
        search_body(vec![row("200000000000000001", "다른-2025-번호-1", "02")]),
        search_body(vec![]),
    ]);
    let error = client
        .get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default())
        .unwrap_err();
    assert!(
        matches!(
            &error,
            Error::NotFound { target: NotFoundTarget::DocumentNumber { number } } if number == NUMBER
        ),
        "{error:?}"
    );
    assert_eq!(fake.requests.borrow().len(), 2, "상세를 부르지 않는다");
}

#[test]
fn full_first_page_makes_a_second_request_and_a_short_second_page_completes_the_check() {
    let mut first = filler(50);
    first[7] = row("200000000000000001", NUMBER, "01");
    let (client, fake) = client(vec![
        search_body(first),
        search_body(vec![row("200000000000000002", NUMBER, "02")]),
    ]);
    let error = client
        .get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default())
        .unwrap_err();
    let Error::Ambiguous {
        complete,
        candidates,
        ..
    } = error
    else {
        panic!("Ambiguous가 아니다: {error:?}");
    };
    assert!(complete, "둘째 쪽이 50행보다 적으므로 끝까지 확인했다");
    assert_eq!(
        candidate_ids(&candidates),
        ["200000000000000001", "200000000000000002"]
    );
    let requests = fake.requests.borrow();
    assert_eq!(requests.len(), 2);
    assert_eq!(param_data(&requests[0])["startCount"], 1);
    assert_eq!(param_data(&requests[1])["startCount"], 2);
    assert_eq!(param_data(&requests[1])["viewCount"], 50);
    assert_eq!(param_data(&requests[1])["dcmClCdCtl"], json!([]));
    assert_eq!(param_data(&requests[1])["icldVcbCtl"], json!([NUMBER]));
}

#[test]
fn same_document_repeated_on_the_second_page_counts_as_one_match() {
    // 결과가 쪽 사이에서 밀리면 같은 문서가 두 쪽에 다 나올 수 있다. 한 문서이므로 모호하지 않다.
    let mut first = filler(50);
    first[7] = row(DETAIL_ID, NUMBER, "01");
    let (client, _fake) = client(vec![
        search_body(first),
        search_body(vec![row(DETAIL_ID, NUMBER, "01")]),
        detail_body(),
    ]);

    let document = client
        .get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default())
        .unwrap();

    assert_eq!(document.id, DETAIL_ID);
}

/// 일치 행 `matches`를 첫 쪽 앞에 넣은 50행 쪽.
fn full_page(matches: Vec<Value>) -> String {
    let n = matches.len();
    let mut rows = matches;
    rows.extend(filler(50 - n));
    search_body(rows)
}

fn collections(checked: &[taxsift_ingest_core::nts::CheckedCollection]) -> Vec<(Group, u32, bool)> {
    checked
        .iter()
        .map(|c| (c.collection, c.rows, c.complete))
        .collect()
}

#[test]
fn two_matches_in_a_collection_that_hit_the_limit_are_ambiguous_but_not_complete() {
    let (client, fake) = client(vec![
        full_page(vec![row("200000000000000001", NUMBER, "01")]),
        full_page(vec![row("200000000000000002", NUMBER, "02")]),
    ]);
    let error = client
        .get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default())
        .unwrap_err();
    let Error::Ambiguous {
        complete,
        candidates,
        ..
    } = error
    else {
        panic!("Ambiguous가 아니다: {error:?}");
    };
    assert!(!complete);
    assert_eq!(candidates.len(), 2);
    assert_eq!(fake.requests.borrow().len(), 2);
}

#[test]
fn single_match_in_a_collection_that_hit_the_limit_is_lookup_incomplete_with_that_candidate() {
    let (client, fake) = client(vec![
        full_page(vec![row("200000000000000001", NUMBER, "01")]),
        full_page(vec![]),
    ]);
    let error = client
        .get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default())
        .unwrap_err();
    let Error::LookupIncomplete {
        number,
        checked,
        candidates,
    } = error
    else {
        panic!("LookupIncomplete가 아니다: {error:?}");
    };
    assert_eq!(number, NUMBER);
    assert_eq!(collections(&checked), [(Group::Ruling, 100, false)]);
    assert_eq!(candidate_ids(&candidates), ["200000000000000001"]);
    assert_eq!(fake.requests.borrow().len(), 2, "상세를 부르지 않는다");
}

#[test]
fn no_match_in_a_collection_that_hit_the_limit_is_lookup_incomplete_without_checking_the_other_group()
 {
    let (client, fake) = client(vec![full_page(vec![]), full_page(vec![])]);
    let error = client
        .get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default())
        .unwrap_err();
    let Error::LookupIncomplete {
        checked,
        candidates,
        ..
    } = error
    else {
        panic!("LookupIncomplete가 아니다: {error:?}");
    };
    assert_eq!(collections(&checked), [(Group::Ruling, 100, false)]);
    assert!(candidates.is_empty());
    assert_eq!(fake.requests.borrow().len(), 2);
}

#[test]
fn no_match_in_the_group_and_the_other_collection_hit_the_limit_is_lookup_incomplete_with_both() {
    let (client, fake) = client(vec![
        search_body(filler(3)),
        full_page(vec![]),
        full_page(vec![]),
    ]);
    let error = client
        .get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default())
        .unwrap_err();
    let Error::LookupIncomplete {
        checked,
        candidates,
        ..
    } = error
    else {
        panic!("LookupIncomplete가 아니다: {error:?}");
    };
    assert_eq!(
        collections(&checked),
        [(Group::Ruling, 3, true), (Group::Precedent, 100, false)]
    );
    assert!(candidates.is_empty());
    assert_eq!(fake.requests.borrow().len(), 3);
}

#[test]
fn match_in_the_other_group_is_type_mismatch_even_if_that_collection_hit_the_limit() {
    let (client, _) = client(vec![
        search_body(vec![]),
        full_page(vec![row("100000000000000001", NUMBER, "08")]),
        full_page(vec![]),
    ]);
    let error = client
        .get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default())
        .unwrap_err();
    assert!(
        matches!(&error, Error::TypeMismatch { candidates, .. } if candidates.len() == 1),
        "{error:?}"
    );
}

#[test]
fn a_lookup_sends_at_most_four_searches_and_one_detail_request() {
    // 최악의 경우: 그룹은 50행 뒤에 빈 쪽으로 끝나고(검색 2회) 다른 컬렉션이 한도에 걸린다(검색 2회).
    let (client, fake) = client(vec![
        full_page(vec![]),
        search_body(vec![]),
        full_page(vec![]),
        full_page(vec![]),
    ]);
    let _ = client.get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default());
    assert_eq!(fake.requests.borrow().len(), 4);
}

#[test]
fn a_unique_match_found_after_two_searches_sends_one_detail_request() {
    let (client, fake) = client(vec![
        full_page(vec![row(DETAIL_ID, NUMBER, "01")]),
        search_body(vec![]),
        detail_body(),
    ]);
    client
        .get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default())
        .unwrap();
    let requests = fake.requests.borrow();
    let actions: Vec<_> = requests.iter().map(|r| form_value(r, "actionId")).collect();
    assert_eq!(actions, ["ASIPDI002PR01", "ASIPDI002PR01", "ASIQTB002PR01"]);
}

fn expect_unexpected_structure(bodies: Vec<String>) {
    let (client, _) = client(bodies);
    let error = client
        .get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default())
        .unwrap_err();
    assert!(
        matches!(
            &error,
            Error::SourceFormat {
                reason: FormatReason::UnexpectedStructure,
                ..
            }
        ),
        "{error:?}"
    );
}

#[test]
fn row_without_document_id_is_source_format_unexpected_structure() {
    let mut bad = row("200000000000000001", NUMBER, "01");
    bad["dcm"].as_object_mut().unwrap().remove("DOC_ID");
    expect_unexpected_structure(vec![search_body(vec![bad])]);
}

#[test]
fn row_without_the_document_number_key_is_source_format_unexpected_structure() {
    // 빈 문서번호는 대조에서 빼지만(#64), 키가 없는 행은 형식이 다른 응답이다.
    let mut bad = row("200000000000000001", NUMBER, "01");
    bad["dcm"]
        .as_object_mut()
        .unwrap()
        .remove("NTST_DCM_DSCM_CNTN");
    expect_unexpected_structure(vec![search_body(vec![bad])]);
}

#[test]
fn response_without_a_body_list_is_source_format_unexpected_structure() {
    let body = json!({"status": "SUCCESS", "data": {"ASIPDI002PR01": {"top": []}}}).to_string();
    expect_unexpected_structure(vec![body]);
}

#[test]
fn malformed_row_on_the_second_page_is_source_format_unexpected_structure() {
    let mut bad = row("200000000000000001", NUMBER, "01");
    bad["dcm"]["TTL"] = json!("   ");
    expect_unexpected_structure(vec![full_page(vec![]), search_body(vec![bad])]);
}

#[test]
fn candidate_serializes_like_the_contract_example_and_unknown_code_has_null_type() {
    let example: Value =
        serde_json::from_str(&sample("output-examples/error-ambiguous.json")).unwrap();
    let expected = example["error"]["details"]["candidates"][0].clone();
    let (client, _) = client(vec![search_body(vec![
        json!({"dcm": {
            "DOC_ID": "200000000000024072",
            "NTST_DCM_CL_CD": "02",
            "DCM_RGT_DTM": "20261029000000",
            "NTST_DCM_SRCS_ORGN_CL_CD": "01",
            "NTST_DCM_DSCM_CNTN": highlighted("서면-2025-법규재산-4289"),
            "TTL": "동일세대원이 주택과 부수토지를 각각 소유한 경우 부수토지의 장특공제 표2 적용시 거주기간 산정방법",
        }}),
        row("200000000000000009", "서면-2025-법규재산-4289", "04"),
    ])]);
    let Error::Ambiguous { candidates, .. } = client
        .get_by_number(
            Group::Ruling,
            "서면-2025-법규재산-4289",
            1000,
            0,
            RelatedPage::default(),
        )
        .unwrap_err()
    else {
        panic!("Ambiguous가 아니다");
    };
    assert_eq!(serde_json::to_value(&candidates[0]).unwrap(), expected);
    assert_eq!(candidates[1].nts_type, None);
    let unknown = serde_json::to_value(&candidates[1]).unwrap();
    assert_eq!(unknown["type"], Value::Null);
    assert_matches_schema_def(&unknown, "candidate");
}

#[test]
fn ambiguous_details_match_the_schema() {
    let (client, _) = client(vec![search_body(vec![
        row("200000000000000001", NUMBER, "01"),
        row("200000000000000002", NUMBER, "01"),
    ])]);
    let Error::Ambiguous {
        number,
        complete,
        candidates,
    } = client
        .get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default())
        .unwrap_err()
    else {
        panic!("Ambiguous가 아니다");
    };
    let details = json!({"number": number, "complete": complete, "candidates": candidates});
    assert_matches_schema_def(&details, "details_ambiguous");
}

#[test]
fn type_mismatch_details_match_the_schema() {
    let (client, _) = client(vec![
        search_body(vec![]),
        search_body(vec![row("100000000000000001", NUMBER, "09")]),
    ]);
    let Error::TypeMismatch {
        expected_group,
        actual_group,
        candidates,
    } = client
        .get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default())
        .unwrap_err()
    else {
        panic!("TypeMismatch가 아니다");
    };
    let details = json!({
        "expected_group": expected_group,
        "actual_group": actual_group,
        "candidates": candidates,
    });
    assert_matches_schema_def(&details, "details_type_mismatch");
}

#[test]
fn lookup_incomplete_details_match_the_schema_and_name_collections() {
    let (client, _) = client(vec![
        search_body(filler(3)),
        full_page(vec![]),
        full_page(vec![]),
    ]);
    let Error::LookupIncomplete {
        number,
        checked,
        candidates,
    } = client
        .get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default())
        .unwrap_err()
    else {
        panic!("LookupIncomplete가 아니다");
    };
    let details = json!({"number": number, "checked": checked, "candidates": candidates});
    assert_matches_schema_def(&details, "details_lookup_incomplete");
    assert_eq!(
        details["checked"],
        json!([
            {"collection": "question,question_gr", "rows": 3, "complete": true},
            {"collection": "precedent,precedent_gr", "rows": 100, "complete": false},
        ])
    );
}

#[test]
fn page_with_more_rows_than_requested_is_source_format_error() {
    // 50행을 요청했는데 원천이 더 보내면 후보 목록과 처리 시간이 원천에 따라 무한히 늘 수 있다.
    let rows: Vec<Value> = (0..51)
        .map(|i| row(&format!("2000000000000{i:05}"), NUMBER, "01"))
        .collect();
    let (client, _fake) = client(vec![search_body(rows)]);

    let error = client
        .get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default())
        .unwrap_err();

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
fn duplicate_row_in_a_full_page_still_asks_for_the_next_page() {
    // 쪽 안의 중복을 걸러도 원천이 50행을 보냈다면 다음 쪽이 있을 수 있다. 걸러낸 수로 판단하면 확인이 끝난 것으로 오판한다.
    let mut first = filler(50);
    first[7] = row(DETAIL_ID, NUMBER, "01");
    first[8] = row(DETAIL_ID, NUMBER, "01");
    let (client, fake) = client(vec![search_body(first), search_body(vec![]), detail_body()]);

    let document = client
        .get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default())
        .unwrap();

    assert_eq!(document.id, DETAIL_ID);
    assert_eq!(fake.requests.borrow().len(), 3, "검색 2회와 상세 1회");
}

#[test]
fn duplicate_row_in_one_page_counts_as_one_match() {
    let (client, _fake) = client(vec![
        search_body(vec![
            row(DETAIL_ID, NUMBER, "01"),
            row(DETAIL_ID, NUMBER, "01"),
        ]),
        detail_body(),
    ]);

    let document = client
        .get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default())
        .unwrap();

    assert_eq!(document.id, DETAIL_ID);
}

#[test]
fn checked_rows_count_what_the_source_sent_including_duplicates() {
    // 두 쪽 모두 50행을 받았다. 중복을 뺀 49행씩으로 세면 확인한 범위가 줄어 보인다.
    let page = || {
        let mut rows = filler(50);
        rows[1] = rows[0].clone();
        search_body(rows)
    };
    let (client, _fake) = client(vec![page(), page()]);

    let error = client
        .get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default())
        .unwrap_err();

    let Error::LookupIncomplete { checked, .. } = error else {
        panic!("LookupIncomplete가 아니다: {error:?}");
    };
    assert_eq!(collections(&checked), [(Group::Ruling, 100, false)]);
}

/// 문서번호가 빈 행. 실측(#64): 문서구분 `31`(분류 `002_01`) 행은 `NTST_DCM_DSCM_CNTN`이 빈 문자열이고 제목은 있다.
fn row_without_number(id: &str) -> Value {
    let mut value = row(id, "", "31");
    value["dcm"]["NTST_DCM_DSCM_CNTN"] = json!("");
    value
}

#[test]
fn row_without_a_document_number_is_skipped_and_the_matching_row_is_returned() {
    // `기준-2025-법규재산-0116` 검색에 문서번호가 빈 행이 먼저 왔다(2026-11-23, 11-24 실측).
    let (client, fake) = client(vec![
        search_body(vec![
            row_without_number("200000000000000150"),
            row(DETAIL_ID, NUMBER, "03"),
        ]),
        detail_body(),
    ]);

    let document = client
        .get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default())
        .unwrap();

    assert_eq!(document.id, DETAIL_ID);
    assert_eq!(fake.requests.borrow().len(), 2, "검색 1회와 상세 1회");
}

#[test]
fn rows_without_a_document_number_still_count_as_checked_rows() {
    // 대조에서 빼도 원천이 보낸 행이므로 확인한 행 수와 다음 쪽 판단에 넣는다.
    let page = || {
        let mut rows = filler(50);
        rows[3] = row_without_number("200000000000000150");
        search_body(rows)
    };
    let (client, fake) = client(vec![page(), page()]);

    let error = client
        .get_by_number(Group::Ruling, NUMBER, 1000, 0, RelatedPage::default())
        .unwrap_err();

    let Error::LookupIncomplete { checked, .. } = error else {
        panic!("LookupIncomplete가 아니다: {error:?}");
    };
    assert_eq!(collections(&checked), [(Group::Ruling, 100, false)]);
    assert_eq!(fake.requests.borrow().len(), 2);
}

#[test]
fn hyphen_only_input_does_not_match_a_row_without_a_number() {
    // `-`만 준 입력은 견줄 형태가 빈 문자열이다. 문서번호가 빈 행과 같다고 보지 않는다.
    let (client, fake) = client(vec![
        search_body(vec![row_without_number("200000000000000150")]),
        search_body(vec![]),
    ]);

    let error = client
        .get_by_number(Group::Ruling, " - ", 1000, 0, RelatedPage::default())
        .unwrap_err();

    assert!(
        matches!(
            &error,
            Error::NotFound {
                target: NotFoundTarget::DocumentNumber { .. }
            }
        ),
        "{error:?}"
    );
    assert_eq!(fake.requests.borrow().len(), 2, "상세를 부르지 않는다");
}

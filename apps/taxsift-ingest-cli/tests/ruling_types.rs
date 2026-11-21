//! 사전답변(`advance-ruling`, 01)과 과세기준자문(`standard-advice`, 03)의 검색·조회(#11).
//! 표본은 2026-11-21 13:09 KST에 실측한 응답이다(source-interface.md 11절).

mod support;

use serde_json::{Value, json};
use support::*;

fn param_data(request: &taxsift_ingest_core::http::Request) -> Value {
    let raw = &request
        .form
        .iter()
        .find(|(k, _)| k == "paramData")
        .unwrap()
        .1;
    serde_json::from_str(raw).unwrap()
}

/// 유형별 검색 표본과 기대값.
struct SearchCase {
    /// `--type` 값
    value: &'static str,
    /// 문서구분 코드
    code: &'static str,
    name: &'static str,
    sample: &'static str,
    /// 원천이 준 이 유형의 총건수
    total: u64,
    /// 표본 첫 두 행의 (ID, 문서번호)
    rows: [(&'static str, &'static str); 2],
}

const SEARCH_CASES: [SearchCase; 2] = [
    SearchCase {
        value: "advance-ruling",
        code: "01",
        name: "사전답변",
        sample: "source-samples/search-advance-ruling.response.json",
        total: 817,
        rows: [
            ("200000000000024367", "사전-2026-법규재산-1542"),
            ("200000000000024368", "사전-2026-법규재산-1007"),
        ],
    },
    SearchCase {
        value: "standard-advice",
        code: "03",
        name: "과세기준자문",
        sample: "source-samples/search-standard-advice.response.json",
        total: 83,
        rows: [
            ("200000000000022898", "기준-2026-법규재산-0089"),
            ("200000000000022832", "기준-2024-법규재산-0061"),
        ],
    },
];

#[test]
fn each_type_searches_with_its_own_type_filter_and_keeps_the_source_classification() {
    for SearchCase {
        value,
        code,
        name,
        sample: file,
        total,
        rows,
    } in SEARCH_CASES
    {
        let run = run_with(
            &[
                "ruling",
                "search",
                "상속주택",
                "--type",
                value,
                "--limit",
                "2",
            ],
            vec![json_response(&sample(file))],
        );
        let output = success(&run);

        assert_eq!(output["request"]["type"], value);
        let requests = run.requests.borrow();
        assert_eq!(requests.len(), 1);
        let sent = param_data(&requests[0]);
        assert_eq!(
            sent["dcmClCdCtl"],
            json!([format!("001_{code}")]),
            "{value}"
        );
        assert_eq!(sent["collectionName"], "question,question_gr", "{value}");
        // 총건수는 같은 검색어의 컬렉션 전체 건수 가운데 이 유형의 것이다(질의회신 6,636건이 아니다).
        assert_eq!(output["pagination"]["total"], total, "{value}");
        let items = output["items"].as_array().unwrap();
        assert_eq!(items.len(), 2, "{value}");
        for (item, (id, number)) in items.iter().zip(rows) {
            assert_eq!(item["id"], id, "{value}");
            assert_eq!(item["document_number"], number, "{value}");
            assert_eq!(item["type"], value, "{value}");
            assert_eq!(item["type_code"], code, "{value}");
            assert_eq!(item["type_name"], name, "{value}");
            assert_eq!(item["group"], "ruling", "{value}");
        }
    }
}

#[test]
fn each_type_is_returned_by_get_with_its_reply_body_and_producing_org() {
    let cases = [
        (
            "200000000000024111",
            "source-samples/detail-advance-ruling.response.json",
            "advance-ruling",
            "01",
            "사전답변",
            "사전-2026-법규재산-1381",
        ),
        (
            "200000000000022898",
            "source-samples/detail-standard-advice.response.json",
            "standard-advice",
            "03",
            "과세기준자문",
            "기준-2026-법규재산-0089",
        ),
    ];
    for (id, file, value, code, name, number) in cases {
        let run = run_with(
            &["ruling", "get", "--id", id],
            vec![json_response(&sample(file))],
        );
        let output = success(&run);

        let document = &output["document"];
        assert_eq!(document["id"], id);
        assert_eq!(document["document_number"], number);
        assert_eq!(document["group"], "ruling");
        assert_eq!(document["type"], value);
        assert_eq!(document["type_code"], code);
        assert_eq!(document["type_name"], name);
        assert_eq!(document["producing_org"]["code"], "01", "{value}");
        assert_eq!(document["full_text"]["status"], "provided", "{value}");
        assert!(
            !document["full_text"]["text"]
                .as_str()
                .unwrap_or("")
                .is_empty(),
            "{value}: 본문이 비었다"
        );
        // 해석례의 회신 문장(`ntstDcmCntn`)이 결론으로 온다.
        assert_eq!(document["conclusion"]["status"], "provided", "{value}");
    }
}

#[test]
fn a_standard_advice_number_is_found_in_the_ruling_collection_and_fetched() {
    let number = "기준-2026-법규재산-0089";
    let run = run_with(
        &["ruling", "get", "--number", number],
        vec![
            json_response(&sample(
                "source-samples/search-standard-advice.response.json",
            )),
            json_response(&sample(
                "source-samples/detail-standard-advice.response.json",
            )),
        ],
    );
    let output = success(&run);

    assert_eq!(output["document"]["id"], "200000000000022898");
    assert_eq!(output["document"]["document_number"], number);
    assert_eq!(output["document"]["type"], "standard-advice");
    let requests = run.requests.borrow();
    // 문서번호 검색은 유형 필터 없이 해석례 컬렉션 전체를 찾는다.
    assert_eq!(param_data(&requests[0])["dcmClCdCtl"], json!([]));
    assert_eq!(
        param_data(&requests[1]),
        json!({"dcmDVO": {"ntstDcmId": "200000000000022898"}})
    );
}

#[test]
fn a_document_of_an_unlisted_type_names_all_three_ruling_types_as_supported() {
    let run = run_with(
        &["ruling", "get", "--id", DETAIL_ID],
        vec![json_response(&detail_body("04"))],
    );
    let error = failure(&run);
    assert_eq!(error["code"], "unsupported");
    assert_eq!(
        error["details"]["supported_values"],
        json!(["inquiry", "advance-ruling", "standard-advice"])
    );
}

#[test]
fn an_empty_search_of_either_type_is_an_empty_list_not_an_error() {
    for value in ["advance-ruling", "standard-advice"] {
        let run = run_with(
            &["ruling", "search", "존재하지않는검색어", "--type", value],
            vec![json_response(&sample(
                "source-samples/search-inquiry-empty.response.json",
            ))],
        );
        let output = success(&run);
        assert_eq!(output["items"], json!([]), "{value}");
        assert_eq!(output["pagination"]["total"], 0, "{value}");
    }
}

#[test]
fn a_standard_advice_without_a_body_says_not_provided() {
    let mut detail: Value = serde_json::from_str(&sample(
        "source-samples/detail-standard-advice.response.json",
    ))
    .unwrap();
    detail["data"]["ASIQTB002PR01"]["dcmHwpEditorDVOList"] = Value::Null;
    let run = run_with(
        &["ruling", "get", "--id", "200000000000022898"],
        vec![json_response(&detail.to_string())],
    );
    let output = success(&run);
    assert_eq!(output["document"]["type"], "standard-advice");
    assert_eq!(output["document"]["full_text"]["status"], "not_provided");
    assert!(output["document"]["full_text"]["text"].is_null());
}

#[test]
fn two_advance_rulings_with_the_same_number_are_ambiguous_not_the_first() {
    let number = "사전-2026-법규재산-1542";
    let mut search: Value = serde_json::from_str(&sample(
        "source-samples/search-advance-ruling.response.json",
    ))
    .unwrap();
    // 둘째 행의 문서번호를 첫째와 같게 만든다.
    search["data"]["ASIPDI002PR01"]["body"][1]["dcm"]["NTST_DCM_DSCM_CNTN"] = json!(number);
    let run = run_with(
        &["ruling", "get", "--number", number],
        vec![json_response(&search.to_string())],
    );
    let error = failure(&run);
    assert_eq!(error["code"], "ambiguous");
    assert_eq!(
        error["suggested_commands"],
        json!([
            "taxsift-ingest ruling get --id 200000000000024367",
            "taxsift-ingest ruling get --id 200000000000024368"
        ])
    );
}

#[test]
fn a_source_failure_on_either_type_is_a_source_error() {
    for value in ["advance-ruling", "standard-advice"] {
        let run = run_with(
            &["ruling", "search", "상속주택", "--type", value],
            vec![json_response(
                r#"{"status":"FAIL","message":"점검 중","data":{}}"#,
            )],
        );
        let error = failure(&run);
        assert_eq!(error["code"], "source_error", "{value}");
        assert_eq!(run.outcome.exit_code, 7, "{value}");
    }
}

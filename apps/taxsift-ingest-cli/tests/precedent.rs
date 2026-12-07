//! `precedent search`·`precedent get`: 심사청구(07)·심판청구(08)·판례(09)(#12).
//! 표본은 실측 응답이다(심판청구 검색은 2026-11-17, 나머지는 2026-11-21. source-interface.md 11절).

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
    value: &'static str,
    code: &'static str,
    name: &'static str,
    sample: &'static str,
    total: u64,
    first: (&'static str, &'static str),
}

const SEARCH_CASES: [SearchCase; 3] = [
    SearchCase {
        value: "review",
        code: "07",
        name: "심사청구",
        sample: "source-samples/search-review.response.json",
        total: 411,
        first: ("200000000000024078", "심사-양도-2025-0010"),
    },
    SearchCase {
        value: "tribunal",
        code: "08",
        name: "심판청구",
        sample: "source-samples/search-tribunal.response.json",
        total: 2056,
        first: ("200000000000023931", "조심-2026-서-2119"),
    },
    SearchCase {
        value: "court",
        code: "09",
        name: "판례",
        sample: "source-samples/search-court.response.json",
        total: 1114,
        first: ("200000000000024304", "서울행정법원-2025-구합-55962"),
    },
];

#[test]
fn each_precedent_type_searches_the_precedent_collection_with_its_type_filter() {
    for case in SEARCH_CASES {
        let run = run_with(
            &[
                "precedent",
                "search",
                "부당행위계산부인",
                "--type",
                case.value,
                "--limit",
                "3",
            ],
            vec![json_response(&sample(case.sample))],
        );
        let output = success(&run);

        assert_eq!(output["request"]["group"], "precedent", "{}", case.value);
        assert_eq!(output["request"]["type"], case.value);
        let sent = param_data(&run.requests.borrow()[0]);
        assert_eq!(sent["collectionName"], "precedent,precedent_gr");
        assert_eq!(sent["dcmClCdCtl"], json!([format!("001_{}", case.code)]));
        assert_eq!(output["pagination"]["total"], case.total, "{}", case.value);
        let first = &output["items"][0];
        assert_eq!(first["id"], case.first.0);
        assert_eq!(first["document_number"], case.first.1);
        assert_eq!(first["group"], "precedent");
        assert_eq!(first["type_name"], case.name);
        assert!(
            output["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|item| item["type"] == case.value),
            "{}",
            case.value
        );
    }
}

#[test]
fn each_precedent_type_is_returned_by_get_with_outcome_instance_and_producer() {
    let cases = [
        (
            "200000000000024078",
            "source-samples/detail-review.response.json",
            "review",
            "notice_only",
            "기각",
            json!({"code": "ZZ", "name": "해당없음"}),
            json!({"code": "01", "name": "국세청"}),
        ),
        (
            "200000000000023931",
            "source-samples/detail-tribunal.response.json",
            "tribunal",
            "provided",
            "기각",
            json!({"code": "ZZ", "name": "해당없음"}),
            json!({"code": "04", "name": "조세심판원"}),
        ),
        (
            "200000000000024304",
            "source-samples/detail-court.response.json",
            "court",
            "notice_only",
            "국승",
            json!({"code": "05", "name": "1심"}),
            json!({"code": "51", "name": "지방법원"}),
        ),
    ];
    for (id, file, value, conclusion, decision, instance, org) in cases {
        let run = run_with(
            &["precedent", "get", "--id", id, "--max-chars", "500"],
            vec![json_response(&sample(file))],
        );
        let output = success(&run);

        assert_eq!(output["request"]["group"], "precedent");
        let document = &output["document"];
        assert_eq!(document["group"], "precedent", "{value}");
        assert_eq!(document["type"], value);
        assert_eq!(document["conclusion"]["status"], conclusion, "{value}");
        assert_eq!(document["decision_type_name"], decision, "{value}");
        assert_eq!(document["instance"], instance, "{value}");
        assert_eq!(document["producing_org"], org, "{value}");
        // 결정·판결 내용은 본문에 있다. 길면 잘렸다고 표시한다.
        assert_eq!(document["full_text"]["status"], "provided", "{value}");
        assert_eq!(document["full_text"]["truncated"], true, "{value}");
        assert_eq!(document["full_text"]["next_offset"], 500, "{value}");
    }
}

#[test]
fn each_precedent_number_is_found_in_the_precedent_collection_and_fetched() {
    // (입력 번호, 검색 표본, 상세 표본, 기대 ID, 원천 문서번호, 유형). 압축형과 하이픈형을 섞는다.
    let cases = [
        (
            "심사양도20250010",
            "search-review",
            "detail-review",
            "200000000000024078",
            "심사-양도-2025-0010",
            "review",
        ),
        (
            "조심2026서2119",
            "search-tribunal",
            "detail-tribunal",
            "200000000000023931",
            "조심-2026-서-2119",
            "tribunal",
        ),
        (
            "서울행정법원-2025-구합-55962",
            "search-court",
            "detail-court",
            "200000000000024304",
            "서울행정법원-2025-구합-55962",
            "court",
        ),
    ];
    for (number, search, detail, id, document_number, value) in cases {
        let run = run_with(
            &["precedent", "get", "--number", number, "--max-chars", "500"],
            vec![
                json_response(&sample(&format!("source-samples/{search}.response.json"))),
                json_response(&sample(&format!("source-samples/{detail}.response.json"))),
            ],
        );
        let output = success(&run);

        assert_eq!(output["request"]["by"], "number", "{value}");
        assert_eq!(output["document"]["id"], id, "{value}");
        assert_eq!(output["document"]["document_number"], document_number);
        assert_eq!(output["document"]["type"], value);
        let requests = run.requests.borrow();
        assert_eq!(requests.len(), 2, "{value}");
        let sent = param_data(&requests[0]);
        assert_eq!(sent["collectionName"], "precedent,precedent_gr");
        assert_eq!(sent["dcmClCdCtl"], json!([]));
        assert_eq!(
            param_data(&requests[1]),
            json!({"dcmDVO": {"ntstDcmId": id}}),
            "{value}"
        );
    }
}

#[test]
fn precedent_get_of_a_ruling_is_type_mismatch_pointing_to_ruling_get() {
    let run = run_with(
        &["precedent", "get", "--id", DETAIL_ID],
        vec![json_response(&detail_body("02"))],
    );
    let error = failure(&run);

    assert_eq!(error["code"], "type_mismatch");
    assert_eq!(error["details"]["expected_group"], "precedent");
    assert_eq!(error["details"]["actual_group"], "ruling");
    assert_eq!(
        error["suggested_commands"],
        json!([format!("taxsift-ingest ruling get --id {DETAIL_ID}")])
    );
    let candidate = &error["details"]["candidates"][0];
    assert_eq!(candidate["produced_date"]["value"], "2026-10-29");
    assert_eq!(
        candidate["producing_org"],
        json!({"code": "01", "name": "국세청"})
    );
}

#[test]
fn court_judgments_sharing_a_case_number_are_ambiguous_with_dates_and_courts() {
    let number = "서울행정법원-2025-구합-55962";
    let mut search: Value =
        serde_json::from_str(&sample("source-samples/search-court.response.json")).unwrap();
    search["data"]["ASIPDI002PR01"]["body"][1]["dcm"]["NTST_DCM_DSCM_CNTN"] = json!(number);
    let run = run_with(
        &["precedent", "get", "--number", number],
        vec![json_response(&search.to_string())],
    );
    let error = failure(&run);

    assert_eq!(error["code"], "ambiguous");
    let candidates = error["details"]["candidates"].as_array().unwrap();
    assert_eq!(candidates.len(), 2);
    assert_eq!(candidates[0]["produced_date"]["value"], "2026-10-14");
    assert_eq!(candidates[0]["producing_org"]["code"], "51");
    assert_eq!(candidates[1]["produced_date"]["value"], "2026-10-01");
    assert_eq!(candidates[1]["producing_org"]["code"], "53");
    assert_eq!(
        error["suggested_commands"],
        json!([
            "taxsift-ingest precedent get --id 200000000000024304",
            "taxsift-ingest precedent get --id 200000000000024142"
        ])
    );
}

#[test]
fn a_clamped_precedent_search_suggests_a_precedent_command() {
    let error = failure(&run_offline(&[
        "precedent",
        "search",
        "부당행위계산부인",
        "--type",
        "court",
        "--limit",
        "500",
    ]));
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(
        error["suggested_commands"],
        json!(["taxsift-ingest precedent search 부당행위계산부인 --type court --limit 50"])
    );
}

#[test]
fn an_empty_precedent_search_is_an_empty_list() {
    let run = run_with(
        &[
            "precedent",
            "search",
            "존재하지않는검색어",
            "--type",
            "court",
        ],
        vec![json_response(&sample(
            "source-samples/search-inquiry-empty.response.json",
        ))],
    );
    let output = success(&run);
    assert_eq!(output["items"], json!([]));
    assert_eq!(output["pagination"]["total"], 0);
}

/// `detail-review` 표본(심사청구 `심사-양도-2025-0010`)의 관련 문서 행. 원본 1,826건 가운데 앞 25건만 남긴 표본이다.
fn review_related_rows() -> Vec<Value> {
    let body: Value =
        serde_json::from_str(&sample("source-samples/detail-review.response.json")).unwrap();
    body["data"]["ASIQTB002PR01"]["trilPsagList"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn precedent_get_by_id_returns_the_requested_related_page() {
    let rows = review_related_rows();
    assert_eq!(rows.len(), 25);
    let run = run_with(
        &[
            "precedent",
            "get",
            "--id",
            "200000000000024078",
            "--max-chars",
            "10",
            "--related-offset",
            "20",
            "--related-limit",
            "10",
        ],
        vec![json_response(&sample(
            "source-samples/detail-review.response.json",
        ))],
    );
    let output = success(&run);
    assert_eq!(output["request"]["related_offset"], 20);
    assert_eq!(output["request"]["related_limit"], 10);
    let related = &output["document"]["related_documents"];
    assert_eq!(
        (
            &related["total"],
            &related["offset"],
            &related["returned"],
            &related["truncated"],
            &related["next_offset"]
        ),
        (
            &json!(25),
            &json!(20),
            &json!(5),
            &json!(false),
            &Value::Null
        )
    );
    let ids: Vec<&Value> = related["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| &item["id"])
        .collect();
    let expected: Vec<&Value> = rows[20..].iter().map(|row| &row["ntstDcmId"]).collect();
    assert_eq!(ids, expected);
}

#[test]
fn precedent_get_by_number_applies_the_related_page() {
    let run = run_with(
        &[
            "precedent",
            "get",
            "--number",
            "심사-양도-2025-0010",
            "--max-chars",
            "10",
            "--related-offset",
            "24",
        ],
        vec![
            json_response(&sample("source-samples/search-review.response.json")),
            json_response(&sample("source-samples/detail-review.response.json")),
        ],
    );
    let output = success(&run);
    assert_eq!(output["request"]["by"], "number");
    assert_eq!(output["request"]["related_offset"], 24);
    let related = &output["document"]["related_documents"];
    assert_eq!(related["returned"], 1);
    assert_eq!(
        related["items"][0]["id"],
        review_related_rows()[24]["ntstDcmId"]
    );
}

#[test]
fn related_offset_at_the_total_is_invalid_argument_after_the_response() {
    let run = run_with(
        &[
            "precedent",
            "get",
            "--id",
            "200000000000024078",
            "--related-offset",
            "25",
        ],
        vec![json_response(&sample(
            "source-samples/detail-review.response.json",
        ))],
    );
    let error = failure(&run);
    assert_eq!(run.outcome.exit_code, 2);
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(error["details"]["argument"], "--related-offset");
    assert_eq!(error["details"]["value"], "25");
    assert_eq!(run.requests.borrow().len(), 1);
}

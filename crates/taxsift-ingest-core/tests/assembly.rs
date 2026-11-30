//! 열린국회정보 의안 클라이언트(#74). 기대값은 cli-spec.md 8절 "의안", output-contract.md 7절 "의안"과
//! `docs/architecture/assembly-samples/` 표본에서 가져온다.

mod support;

use serde_json::{Map, Value, json};
use support::{FakeTransport, response, sample};
use taxsift_ingest_core::assembly::{
    AssemblyClient, BillPart, BillResultFilter, BillSearchQuery, BillUnsupportedReason,
    MAX_ASSEMBLY, MIN_ASSEMBLY, ProposerKind, validate_bill_id, validate_bill_search,
};
use taxsift_ingest_core::config::{AssemblyKey, resolve_assembly_key};
use taxsift_ingest_core::http::{Method, Request, Response, TransportError};
use taxsift_ingest_core::model::{FullTextStatus, Pagination, Source};
use taxsift_ingest_core::{Error, FormatReason, NotFoundTarget};

const KEY: &str = "TESTASSEMBLYKEY0123456789abcdef0";
const BASE: &str = "https://assembly.test";

const JONGBU: &str = "PRC_U2N2E0T7Y0I5C1L3X5C1S2U4O6H0C8";
const SANGSOK_GOV: &str = "ARC_H2X2A0T9Z0A1J1J1P1F1G5F4V4Y0C0";
const AMENDMENT: &str = "PRC_K2C2I1Y2A2F3F1P6M3H1J0V4Z8Y3U0";
const ALTERNATIVE: &str = "PRC_H2N1X1L1J2H9P1B8E5L5T2X2B3N2N5";

fn key() -> AssemblyKey {
    resolve_assembly_key(
        |k| (k == "TAXSIFT_INGEST_ASSEMBLY_KEY").then(|| KEY.to_string()),
        None,
    )
    .unwrap()
}

fn client(fake: FakeTransport) -> AssemblyClient<FakeTransport> {
    AssemblyClient::new(fake, BASE, key())
}

fn html_ok(body: &str) -> Result<Response, TransportError> {
    Ok(response(200, Some("text/html;charset=UTF-8"), body))
}

fn sample_ok(name: &str) -> Result<Response, TransportError> {
    html_ok(&sample(&format!("assembly-samples/{name}.response.json")))
}

fn info_200() -> Result<Response, TransportError> {
    html_ok(r#"{"RESULT":{"CODE":"INFO-200","MESSAGE":"해당하는 데이터가 없습니다."}}"#)
}

fn result_code(code: &str, message: &str) -> Result<Response, TransportError> {
    html_ok(&json!({"RESULT": {"CODE": code, "MESSAGE": message}}).to_string())
}

/// 열린국회정보 성공 응답 모양(assembly-interface.md 5절).
fn wrap(service: &str, total: u64, rows: Vec<Value>) -> String {
    let mut body = Map::new();
    body.insert(
        service.to_string(),
        json!([
            {"head": [
                {"list_total_count": total},
                {"RESULT": {"CODE": "INFO-000", "MESSAGE": "정상 처리되었습니다."}}
            ]},
            {"row": rows}
        ]),
    );
    Value::Object(body).to_string()
}

fn sample_rows(name: &str, service: &str) -> Vec<Value> {
    let body: Value =
        serde_json::from_str(&sample(&format!("assembly-samples/{name}.response.json"))).unwrap();
    body[service][1]["row"].as_array().unwrap().clone()
}

/// `allbill-jongbu`의 행에서 바꿀 칸만 바꾼다.
fn allbill_row(changes: Value) -> Value {
    let mut row = sample_rows("allbill-jongbu", "ALLBILLV2").remove(0);
    for (k, v) in changes.as_object().unwrap() {
        row[k] = v.clone();
    }
    row
}

fn receipt(id: &str, eraco: &str) -> Result<Response, TransportError> {
    html_ok(&wrap(
        "BILLRCPV2",
        1,
        vec![json!({"ERACO": eraco, "BILL_ID": id, "BILL_NO": "2117152", "BILL_KIND": "법률안"})],
    ))
}

fn param<'a>(request: &'a Request, key: &str) -> Option<&'a str> {
    request
        .query
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

fn requests(client: &AssemblyClient<FakeTransport>) -> Vec<Request> {
    client.transport().requests.borrow().clone()
}

fn service(request: &Request) -> &str {
    request.url.rsplit('/').next().unwrap()
}

fn query(text: &str, assembly: u8) -> BillSearchQuery {
    BillSearchQuery {
        query: text.to_string(),
        assembly,
        proposer_kind: None,
        result: None,
        page: 1,
        limit: 10,
    }
}

fn assert_unexpected_structure(error: Error) {
    assert!(
        matches!(
            error,
            Error::SourceFormat {
                system: Source::Assembly,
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

fn date(value: &Option<taxsift_ingest_core::model::DateValue>) -> Option<&str> {
    value.as_ref().and_then(|d| d.value.as_deref())
}

// ---------- 인자 검증 ----------

#[test]
fn bill_query_is_trimmed_and_bounded_after_trim() {
    assert_eq!(
        validate_bill_search("  상속세 및 증여세법  ", 21, 1, 10).unwrap(),
        "상속세 및 증여세법"
    );
    let two_hundred = "가".repeat(200);
    assert!(validate_bill_search(&format!(" {two_hundred} "), 21, 1, 10).is_ok());
    for bad in ["가".repeat(201), "   ".to_string(), String::new()] {
        assert_eq!(
            invalid_argument(validate_bill_search(&bad, 21, 1, 10).unwrap_err()),
            "<QUERY>"
        );
    }
}

#[test]
fn assembly_is_seventeen_to_twenty_two() {
    assert_eq!((MIN_ASSEMBLY, MAX_ASSEMBLY), (17, 22));
    for ok in [17, 20, 22] {
        assert!(validate_bill_search("법인세법", ok, 1, 10).is_ok(), "{ok}");
    }
    for bad in [0, 16, 23] {
        assert_eq!(
            invalid_argument(validate_bill_search("법인세법", bad, 1, 10).unwrap_err()),
            "--assembly",
            "{bad}"
        );
    }
}

#[test]
fn page_and_limit_ranges() {
    assert!(validate_bill_search("a", 21, 1000, 100).is_ok());
    for page in [0, 1001] {
        assert_eq!(
            invalid_argument(validate_bill_search("a", 21, page, 10).unwrap_err()),
            "--page"
        );
    }
    for limit in [0, 101] {
        assert_eq!(
            invalid_argument(validate_bill_search("a", 21, 1, limit).unwrap_err()),
            "--limit"
        );
    }
}

#[test]
fn bill_id_accepts_prefixed_34_characters_or_short_digits() {
    for ok in [
        JONGBU,
        SANGSOK_GOV,
        "GOV_B2P3F1B2E2Z7E1B3V2H8K4A3Z4O4B1",
        "PRC_D4B3CAAA43E540B1B380438168DD83",
        "027395",
        "1",
        "0123456789",
    ] {
        assert!(validate_bill_id(ok).is_ok(), "{ok}");
    }
    let thirty = "U2N2E0T7Y0I5C1L3X5C1S2U4O6H0C8";
    for bad in [
        String::new(),
        format!("PRC_{}", &thirty[..29]),
        format!("PRC_{thirty}A"),
        format!("prc_{thirty}"),
        format!("PRC_{}", thirty.to_lowercase()),
        format!("XYZ_{thirty}"),
        format!("{JONGBU} "),
        format!("{JONGBU}&KEY=x"),
        "12345678901".to_string(),
        "１２".to_string(),
        "-1".to_string(),
    ] {
        assert_eq!(
            invalid_argument(validate_bill_id(&bad).unwrap_err()),
            "--id",
            "{bad:?}"
        );
    }
}

// ---------- 검색 ----------

#[test]
fn search_sends_allbillv2_with_key_assembly_and_name_as_query_parameters() {
    let client = client(FakeTransport::new(vec![sample_ok("allbill-result-passed")]));

    client
        .bill_search(&BillSearchQuery {
            result: Some(BillResultFilter::Passed),
            ..query("  상속세 및 증여세법 ", 21)
        })
        .unwrap();

    let sent = requests(&client);
    assert_eq!(sent.len(), 1);
    let request = &sent[0];
    assert_eq!(request.method, Method::Get);
    assert_eq!(request.url, format!("{BASE}/portal/openapi/ALLBILLV2"));
    assert!(!request.url.contains(KEY), "{}", request.url);
    assert_eq!(param(request, "KEY"), Some(KEY));
    assert_eq!(param(request, "Type"), Some("json"));
    assert_eq!(param(request, "pIndex"), Some("1"));
    assert_eq!(param(request, "pSize"), Some("10"));
    assert_eq!(param(request, "ERACO"), Some("제21대"));
    assert_eq!(param(request, "BILL_NM"), Some("상속세 및 증여세법"));
    assert_eq!(param(request, "RGS_CONF_RSLT"), Some("가결"));
    assert_eq!(param(request, "PPSR_KND"), None);
}

#[test]
fn proposer_kind_and_result_filters_map_to_source_values() {
    let cases = [
        (Some(ProposerKind::Member), None, Some("의원"), None),
        (Some(ProposerKind::Government), None, Some("정부"), None),
        (
            Some(ProposerKind::CommitteeChair),
            None,
            Some("위원장"),
            None,
        ),
        (None, Some(BillResultFilter::Passed), None, Some("가결")),
        (
            None,
            Some(BillResultFilter::PassedOriginal),
            None,
            Some("원안가결"),
        ),
        (
            None,
            Some(BillResultFilter::PassedAmended),
            None,
            Some("수정가결"),
        ),
    ];
    for (kind, result, ppsr, rslt) in cases {
        let client = client(FakeTransport::new(vec![info_200()]));
        client
            .bill_search(&BillSearchQuery {
                proposer_kind: kind,
                result,
                page: 3,
                limit: 100,
                ..query("법인세법", 22)
            })
            .unwrap();
        let request = &requests(&client)[0];
        assert_eq!(param(request, "PPSR_KND"), ppsr, "{kind:?}");
        assert_eq!(param(request, "RGS_CONF_RSLT"), rslt, "{result:?}");
        assert_eq!(param(request, "ERACO"), Some("제22대"));
        assert_eq!(param(request, "pIndex"), Some("3"));
        assert_eq!(param(request, "pSize"), Some("100"));
    }
}

#[test]
fn search_parses_rows_into_bill_items_with_pagination() {
    let client = client(FakeTransport::new(vec![sample_ok("allbill-result-passed")]));

    let result = client
        .bill_search(&query("상속세 및 증여세법", 21))
        .unwrap();

    assert_eq!(result.items.len(), 4);
    assert_eq!(result.pagination, Pagination::new(1, 10, 4, Some(4)));

    let alternative = &result.items[0];
    assert_eq!(alternative.id, "PRC_K2K3Q1M1B3H0H1A0J0P7R0D8V6C8Z2");
    assert_eq!(alternative.bill_no, "2125697");
    assert_eq!(alternative.assembly, 21);
    assert_eq!(alternative.name, "상속세 및 증여세법 일부개정법률안(대안)");
    assert_eq!(alternative.bill_kind.as_deref(), Some("법률안"));
    assert_eq!(
        alternative.proposer.kind,
        Some(ProposerKind::CommitteeChair)
    );
    assert_eq!(alternative.proposer.kind_name.as_deref(), Some("위원장"));
    assert_eq!(alternative.proposer.name.as_deref(), Some("기획재정위원장"));
    assert_eq!(date(&alternative.proposed_date), Some("2023-12-01"));
    assert_eq!(alternative.committee.as_deref(), Some("기획재정위원회"));
    assert_eq!(alternative.plenary_result.as_deref(), Some("원안가결"));
    assert_eq!(date(&alternative.plenary_decided_date), Some("2023-12-21"));
    let promulgation = alternative.promulgation.as_ref().unwrap();
    assert_eq!(promulgation.law_name.as_deref(), Some("상속세 및 증여세법"));
    assert_eq!(date(&promulgation.date), Some("2023-12-31"));
    assert_eq!(promulgation.number.as_deref(), Some("19932"));
    assert_eq!(
        alternative.detail_url.as_deref(),
        Some(
            "https://likms.assembly.go.kr/bill/billDetail.do?billId=PRC_K2K3Q1M1B3H0H1A0J0P7R0D8V6C8Z2"
        )
    );

    let government = &result.items[1];
    assert_eq!(government.id, SANGSOK_GOV);
    assert_eq!(government.proposer.kind, Some(ProposerKind::Government));
    assert_eq!(government.plenary_result.as_deref(), Some("수정가결"));
    assert_eq!(
        government.promulgation.as_ref().unwrap().number.as_deref(),
        Some("19195")
    );
}

#[test]
fn search_without_results_is_empty_with_zero_total() {
    let client = client(FakeTransport::new(vec![info_200()]));

    let result = client.bill_search(&query("없는의안", 21)).unwrap();

    assert!(result.items.is_empty());
    assert_eq!(result.pagination, Pagination::new(1, 10, 0, Some(0)));
}

#[test]
fn unpromulgated_rows_have_null_promulgation_and_keep_both_ids_of_one_number() {
    let client = client(FakeTransport::new(vec![sample_ok(
        "allbill-21-passed-not-promulgated",
    )]));

    let result = client.bill_search(&query("전세사기", 21)).unwrap();

    let ids: Vec<&str> = result.items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "GOV_B2P3F1B2E2Z7E1B3V2H8K4A3Z4O4B1",
            "PRC_B2P3F1B2E2Z7E1B3V2H8K4A3Z4O4B1"
        ]
    );
    for item in &result.items {
        assert_eq!(item.bill_no, "2126666");
        assert_eq!(item.promulgation, None);
    }
    assert_eq!(
        result.items[0].plenary_result.as_deref(),
        Some("임기만료폐기")
    );
    assert_eq!(result.items[1].plenary_result.as_deref(), Some("원안가결"));
}

#[test]
fn blank_strings_become_null_and_unknown_proposer_kind_keeps_its_name() {
    let row = allbill_row(json!({
        "BILL_KND": "  ",
        "JRCMIT_NM": "",
        "PPSR_KND": "의장",
        "PPSR_NM": " 국회의장 ",
        "PROM_LAW_NM": null, "PROM_DT": null, "PROM_NO": null,
    }));
    let client = client(FakeTransport::new(vec![html_ok(&wrap(
        "ALLBILLV2",
        1,
        vec![row],
    ))]));

    let item = client
        .bill_search(&query("종합부동산세법", 21))
        .unwrap()
        .items
        .remove(0);

    assert_eq!(item.bill_kind, None);
    assert_eq!(item.committee, None);
    assert_eq!(item.proposer.kind, None);
    assert_eq!(item.proposer.kind_name.as_deref(), Some("의장"));
    assert_eq!(item.proposer.name.as_deref(), Some("국회의장"));
    assert_eq!(item.promulgation, None);
}

#[test]
fn partial_promulgation_keeps_the_values_that_are_present() {
    let row =
        allbill_row(json!({"PROM_LAW_NM": "종합부동산세법", "PROM_DT": null, "PROM_NO": null}));
    let client = client(FakeTransport::new(vec![html_ok(&wrap(
        "ALLBILLV2",
        1,
        vec![row],
    ))]));

    let item = client
        .bill_search(&query("종합부동산세법", 21))
        .unwrap()
        .items
        .remove(0);

    let promulgation = item.promulgation.unwrap();
    assert_eq!(promulgation.law_name.as_deref(), Some("종합부동산세법"));
    assert_eq!(promulgation.date, None);
    assert_eq!(promulgation.number, None);
}

#[test]
fn row_from_another_assembly_is_unexpected_structure() {
    let client = client(FakeTransport::new(vec![sample_ok("allbill-result-passed")]));

    let error = client
        .bill_search(&query("상속세 및 증여세법", 22))
        .unwrap_err();

    assert_unexpected_structure(error);
}

#[test]
fn rows_with_a_bad_id_or_missing_required_fields_are_unexpected_structure() {
    let broken_rows = [
        allbill_row(json!({"BILL_ID": format!("{JONGBU}&KEY=x")})),
        allbill_row(json!({"BILL_ID": null})),
        allbill_row(json!({"BILL_NO": null})),
        allbill_row(json!({"BILL_NM": ""})),
        allbill_row(json!({"ERACO": null})),
    ];
    for row in broken_rows {
        let client = client(FakeTransport::new(vec![html_ok(&wrap(
            "ALLBILLV2",
            1,
            vec![row.clone()],
        ))]));
        let error = client
            .bill_search(&query("종합부동산세법", 21))
            .unwrap_err();
        assert_unexpected_structure(error);
    }
}

// ---------- 응답 판정 ----------

#[test]
fn invalid_revoked_or_restricted_keys_are_assembly_auth() {
    let cases = [
        (
            sample_ok("error-key-invalid"),
            "ERROR-290",
            "인증키가 유효하지 않습니다. 인증키가 없는 경우, 홈페이지에서 인증키를 신청하십시오.",
        ),
        (
            result_code("ERROR-990", "인증서가 폐기되었습니다."),
            "ERROR-990",
            "인증서가 폐기되었습니다.",
        ),
        (
            result_code("INFO-300", "관리자에 의해 인증키 사용이 제한되었습니다."),
            "INFO-300",
            "관리자에 의해 인증키 사용이 제한되었습니다.",
        ),
    ];
    for (body, code, message) in cases {
        let client = client(FakeTransport::new(vec![body]));
        let error = client.bill_search(&query("법인세법", 21)).unwrap_err();
        assert_eq!(error.code(), "source_auth");
        match error {
            Error::AssemblyAuth {
                source_result,
                source_message,
            } => {
                assert_eq!(source_result, code);
                assert_eq!(source_message.as_deref(), Some(message));
            }
            other => panic!("AssemblyAuth가 아니다: {other:?}"),
        }
    }
}

#[test]
fn other_error_codes_are_assembly_source_errors_with_the_code() {
    let cases = [
        (
            result_code(
                "ERROR-337",
                "일별 트래픽 제한을 넘은 호출입니다. 오늘은 더이상 호출할 수 없습니다.",
            ),
            "ERROR-337",
        ),
        (sample_ok("error-allbill-no-eraco"), "ERROR-300"),
        (result_code("ERROR-500", "서버 오류입니다."), "ERROR-500"),
    ];
    for (body, code) in cases {
        let client = client(FakeTransport::new(vec![body]));
        let error = client.bill_search(&query("법인세법", 21)).unwrap_err();
        assert_eq!(error.code(), "source_error");
        match error {
            Error::AssemblySourceError { source_result, .. } => assert_eq!(source_result, code),
            other => panic!("AssemblySourceError가 아니다: {other:?}"),
        }
    }
}

#[test]
fn body_that_is_not_json_is_not_json_whatever_the_content_type() {
    for body in ["<html>점검 중</html>", ""] {
        let client = client(FakeTransport::new(vec![html_ok(body)]));
        let error = client.bill_search(&query("법인세법", 21)).unwrap_err();
        assert!(
            matches!(
                error,
                Error::SourceFormat {
                    system: Source::Assembly,
                    reason: FormatReason::NotJson,
                    ..
                }
            ),
            "{error:?}"
        );
    }
}

#[test]
fn non_success_http_status_is_http_status() {
    let client = client(FakeTransport::new(vec![Ok(response(
        503,
        Some("text/html"),
        "busy",
    ))]));

    let error = client.bill_search(&query("법인세법", 21)).unwrap_err();

    assert!(
        matches!(
            error,
            Error::SourceFormat {
                system: Source::Assembly,
                http_status: Some(503),
                reason: FormatReason::HttpStatus,
                ..
            }
        ),
        "{error:?}"
    );
}

#[test]
fn other_2xx_status_with_a_valid_body_is_still_http_status() {
    let body = wrap("ALLBILLV2", 1, vec![allbill_row(json!({}))]);
    for status in [201, 204] {
        let client = client(FakeTransport::new(vec![Ok(response(
            status,
            Some("text/html;charset=UTF-8"),
            if status == 204 { "" } else { &body },
        ))]));

        let error = client
            .bill_search(&query("종합부동산세법", 21))
            .unwrap_err();

        assert!(
            matches!(
                error,
                Error::SourceFormat {
                    http_status: Some(s),
                    reason: FormatReason::HttpStatus,
                    ..
                } if s == status
            ),
            "{error:?}"
        );
    }
}

#[test]
fn transport_failure_is_network_for_the_assembly_source() {
    let client = client(FakeTransport::new(vec![Err(TransportError::Timeout)]));

    let error = client.bill_search(&query("법인세법", 21)).unwrap_err();

    assert!(
        matches!(
            error,
            Error::Network {
                system: Source::Assembly,
                reason: TransportError::Timeout
            }
        ),
        "{error:?}"
    );
}

#[test]
fn unexpected_shapes_are_unexpected_structure() {
    let wrong_head = r#"{"ALLBILLV2":[{"head":[{"list_total_count":1},{"RESULT":{"CODE":"INFO-100","MESSAGE":"?"}}]},{"row":[]}]}"#;
    let no_head = r#"{"ALLBILLV2":[{"row":[]}]}"#;
    let count_as_text = r#"{"ALLBILLV2":[{"head":[{"list_total_count":"1"},{"RESULT":{"CODE":"INFO-000","MESSAGE":"ok"}}]},{"row":[]}]}"#;
    let other_service = wrap("BPMBILLSUMMARY", 0, vec![]);
    let top_level_success = r#"{"RESULT":{"CODE":"INFO-000","MESSAGE":"정상 처리되었습니다."}}"#;
    let rows_not_array = r#"{"ALLBILLV2":[{"head":[{"list_total_count":1},{"RESULT":{"CODE":"INFO-000","MESSAGE":"ok"}}]},{"row":{}}]}"#;
    for body in [
        "{}",
        "[]",
        r#"{"ALLBILLV2":{}}"#,
        wrong_head,
        no_head,
        count_as_text,
        &other_service,
        top_level_success,
        rows_not_array,
    ] {
        let client = client(FakeTransport::new(vec![html_ok(body)]));
        let error = client.bill_search(&query("법인세법", 21)).unwrap_err();
        assert_unexpected_structure(error);
    }
}

#[test]
fn response_that_echoes_the_key_is_rejected_without_returning_it() {
    let escaped_first_char = format!("\\u{:04X}{}", KEY.as_bytes()[0], &KEY[1..]);
    let cases = [
        wrap(
            "ALLBILLV2",
            1,
            vec![allbill_row(
                json!({"LINK_URL": format!("https://x/?KEY={KEY}")}),
            )],
        ),
        wrap(
            "ALLBILLV2",
            1,
            vec![allbill_row(json!({"PPSR_NM": "placeholder"}))],
        )
        .replace("placeholder", &escaped_first_char),
        json!({"RESULT": {"CODE": "ERROR-290", "MESSAGE": format!("bad key {KEY}")}}).to_string(),
    ];
    for body in cases {
        let client = client(FakeTransport::new(vec![html_ok(&body)]));
        let error = client
            .bill_search(&query("종합부동산세법", 21))
            .unwrap_err();
        assert!(!format!("{error:?}").contains(KEY), "{error:?}");
        assert!(!error.to_string().contains(KEY), "{error}");
        assert_unexpected_structure(error);
    }
}

#[test]
fn numeric_key_echoed_as_a_json_number_is_rejected() {
    const NUMERIC_KEY: &str = "1234567890123456789";
    let key = resolve_assembly_key(
        |k| (k == "TAXSIFT_INGEST_ASSEMBLY_KEY").then(|| NUMERIC_KEY.to_string()),
        None,
    )
    .unwrap();
    let body = wrap(
        "ALLBILLV2",
        NUMERIC_KEY.parse().unwrap(),
        vec![allbill_row(json!({}))],
    );
    let client = AssemblyClient::new(FakeTransport::new(vec![html_ok(&body)]), BASE, key);

    let error = client
        .bill_search(&query("종합부동산세법", 21))
        .unwrap_err();

    assert!(!format!("{error:?}").contains(NUMERIC_KEY), "{error:?}");
    assert_unexpected_structure(error);
}

#[test]
fn search_page_with_more_rows_than_the_limit_is_unexpected_structure() {
    let rows = vec![allbill_row(json!({})); 11];
    let client = client(FakeTransport::new(vec![html_ok(&wrap(
        "ALLBILLV2",
        100,
        rows,
    ))]));

    let error = client
        .bill_search(&query("종합부동산세법", 21))
        .unwrap_err();

    assert_unexpected_structure(error);
}

#[test]
fn search_rows_with_a_non_numeric_bill_no_are_unexpected_structure() {
    // 출력 계약 7절의 bill_no는 숫자 문자열이다. 계약에 맞지 않는 값은 내보내지 않는다.
    for bill_no in ["21a", "2116313&KEY=x", "２１１６３１３"] {
        let client = client(FakeTransport::new(vec![html_ok(&wrap(
            "ALLBILLV2",
            1,
            vec![allbill_row(json!({"BILL_NO": bill_no}))],
        ))]));

        let error = client
            .bill_search(&query("종합부동산세법", 21))
            .unwrap_err();

        assert_unexpected_structure(error);
    }
}

// ---------- 상세 ----------

#[test]
fn get_finds_the_assembly_by_receipt_then_reads_the_integrated_detail() {
    let client = client(FakeTransport::new(vec![
        sample_ok("receipt-jongbu"),
        sample_ok("allbill-jongbu"),
    ]));

    let document = client.bill_get(JONGBU, &[]).unwrap();

    let sent = requests(&client);
    assert_eq!(
        sent.iter().map(service).collect::<Vec<_>>(),
        ["BILLRCPV2", "ALLBILLV2"]
    );
    assert_eq!(param(&sent[0], "BILL_ID"), Some(JONGBU));
    assert_eq!(param(&sent[1], "ERACO"), Some("제21대"));
    assert_eq!(param(&sent[1], "BILL_ID"), Some(JONGBU));

    assert_eq!(document.bill.id, JONGBU);
    assert_eq!(document.bill.bill_no, "2116313");
    assert_eq!(document.bill.assembly, 21);
    assert_eq!(document.bill.name, "종합부동산세법 일부개정법률안");
    assert_eq!(
        document
            .bill
            .promulgation
            .as_ref()
            .unwrap()
            .number
            .as_deref(),
        Some("18977")
    );

    let process = &document.process;
    assert_eq!(date(&process.committee.referred_date), Some("2022-07-25"));
    assert_eq!(date(&process.committee.presented_date), Some("2022-08-24"));
    assert_eq!(date(&process.committee.processed_date), Some("2022-09-01"));
    assert_eq!(process.committee.result.as_deref(), Some("원안가결"));
    assert_eq!(
        date(&process.judiciary_review.referred_date),
        Some("2022-09-01")
    );
    assert_eq!(
        date(&process.judiciary_review.presented_date),
        Some("2022-09-06")
    );
    assert_eq!(
        date(&process.judiciary_review.processed_date),
        Some("2022-09-06")
    );
    assert_eq!(process.judiciary_review.result.as_deref(), Some("수정가결"));
    assert_eq!(date(&process.plenary.presented_date), Some("2022-09-07"));
    assert_eq!(date(&process.plenary.decided_date), Some("2022-09-07"));
    assert_eq!(
        process.plenary.meeting_name.as_deref(),
        Some("제400회 국회(정기회) 제2차 본회의")
    );
    assert_eq!(process.plenary.result.as_deref(), Some("원안가결"));
    assert_eq!(date(&process.government_transfer_date), Some("2022-09-08"));

    let reports = &document.report_links;
    assert_eq!(reports.review_reports.hwp.len(), 2);
    assert_eq!(reports.review_reports.pdf.len(), 2);
    assert!(
        reports
            .review_reports
            .hwp
            .iter()
            .all(|u| u.ends_with("&type=0"))
    );
    assert!(
        reports
            .review_reports
            .pdf
            .iter()
            .all(|u| u.ends_with("&type=1"))
    );
    assert_eq!(
        reports.review_reports.hwp[0],
        "https://likms.assembly.go.kr/filegate/servlet/FileGate?bookId=0CD4239B-8E0E-C255-78D0-A61F72CB3007&type=0"
    );
    assert_eq!(reports.legal_review_reports.hwp.len(), 1);
    assert_eq!(reports.legal_review_reports.pdf.len(), 1);

    assert_eq!(document.proposal_reason, None);
    assert_eq!(document.meetings, None);
    assert_eq!(document.merged_bills, None);
}

#[test]
fn null_or_blank_report_fields_are_empty_link_lists() {
    let row = allbill_row(json!({
        "HWP_URL1": "https://likms.assembly.go.kr/filegate/servlet/FileGate?bookId=A&type=0, ",
        "PDF_URL1": null,
        "HWP_URL2": " ",
        "PDF_URL2": "",
    }));
    let client = client(FakeTransport::new(vec![
        sample_ok("receipt-jongbu"),
        html_ok(&wrap("ALLBILLV2", 1, vec![row])),
    ]));

    let reports = client.bill_get(JONGBU, &[]).unwrap().report_links;

    assert_eq!(
        reports.review_reports.hwp,
        ["https://likms.assembly.go.kr/filegate/servlet/FileGate?bookId=A&type=0"]
    );
    assert!(reports.review_reports.pdf.is_empty());
    assert!(reports.legal_review_reports.hwp.is_empty());
    assert!(reports.legal_review_reports.pdf.is_empty());
}

#[test]
fn bill_missing_from_receipt_and_detail_is_not_found() {
    let client = client(FakeTransport::new(vec![info_200(), info_200()]));

    let error = client.bill_get(JONGBU, &[]).unwrap_err();

    assert_eq!(error.code(), "not_found");
    assert!(
        matches!(&error, Error::NotFound { target: NotFoundTarget::Bill { id } } if id == JONGBU),
        "{error:?}"
    );
    assert_eq!(
        requests(&client).iter().map(service).collect::<Vec<_>>(),
        ["BILLRCPV2", "BILLINFODETAIL"]
    );
}

#[test]
fn plenary_amendment_known_only_to_bill_detail_is_unsupported() {
    let client = client(FakeTransport::new(vec![
        sample_ok("amendment-receipt-empty"),
        sample_ok("detail-sangsok-amendment"),
    ]));

    let error = client.bill_get(AMENDMENT, &[]).unwrap_err();

    assert_eq!(error.code(), "unsupported");
    match error {
        Error::BillUnsupported { id, reason } => {
            assert_eq!(id, AMENDMENT);
            assert_eq!(reason, BillUnsupportedReason::NotInIntegratedApi);
        }
        other => panic!("BillUnsupported가 아니다: {other:?}"),
    }
    let sent = requests(&client);
    assert_eq!(param(&sent[1], "BILL_ID"), Some(AMENDMENT));
}

#[test]
fn bill_of_an_unsupported_assembly_stops_after_the_receipt() {
    let client = client(FakeTransport::new(vec![receipt("027395", "제16대")]));

    let error = client.bill_get("027395", &[]).unwrap_err();

    match error {
        Error::BillUnsupported { reason, .. } => {
            assert_eq!(
                reason,
                BillUnsupportedReason::AssemblyOutOfRange { assembly: 16 }
            )
        }
        other => panic!("BillUnsupported가 아니다: {other:?}"),
    }
    assert_eq!(requests(&client).len(), 1);
}

#[test]
fn integrated_api_without_the_bill_is_unsupported() {
    let other = allbill_row(json!({"BILL_ID": SANGSOK_GOV}));
    for second in [
        info_200(),
        html_ok(&wrap("ALLBILLV2", 1, vec![other.clone()])),
    ] {
        let client = client(FakeTransport::new(vec![
            sample_ok("receipt-jongbu"),
            second,
        ]));
        let error = client.bill_get(JONGBU, &[]).unwrap_err();
        assert!(
            matches!(
                error,
                Error::BillUnsupported {
                    reason: BillUnsupportedReason::NotInIntegratedApi,
                    ..
                }
            ),
            "{error:?}"
        );
    }
}

#[test]
fn receipt_for_another_bill_several_rows_or_bad_assembly_is_unexpected_structure() {
    let two_rows = wrap(
        "BILLRCPV2",
        2,
        vec![
            json!({"ERACO": "제21대", "BILL_ID": JONGBU, "BILL_NO": "2116313"}),
            json!({"ERACO": "제21대", "BILL_ID": JONGBU, "BILL_NO": "2116313"}),
        ],
    );
    let cases = [
        receipt(SANGSOK_GOV, "제21대"),
        html_ok(&two_rows),
        receipt(JONGBU, "21대"),
        receipt(JONGBU, "제이십일대"),
        receipt(JONGBU, ""),
    ];
    for first in cases {
        let client = client(FakeTransport::new(vec![first]));
        let error = client.bill_get(JONGBU, &[]).unwrap_err();
        assert_unexpected_structure(error);
    }
}

#[test]
fn two_integrated_rows_for_the_same_id_or_another_assembly_are_unexpected_structure() {
    let twice = wrap(
        "ALLBILLV2",
        2,
        vec![allbill_row(json!({})), allbill_row(json!({}))],
    );
    let other_assembly = wrap(
        "ALLBILLV2",
        1,
        vec![allbill_row(json!({"ERACO": "제22대"}))],
    );
    for second in [twice, other_assembly] {
        let client = client(FakeTransport::new(vec![
            sample_ok("receipt-jongbu"),
            html_ok(&second),
        ]));
        let error = client.bill_get(JONGBU, &[]).unwrap_err();
        assert_unexpected_structure(error);
    }
}

#[test]
fn detail_for_a_different_id_is_unexpected_structure() {
    let client = client(FakeTransport::new(vec![
        info_200(),
        sample_ok("detail-sangsok-amendment"),
    ]));

    let error = client.bill_get(JONGBU, &[]).unwrap_err();

    assert_unexpected_structure(error);
}

#[test]
fn get_validates_the_id_before_any_request() {
    let client = client(FakeTransport::new(vec![]));

    let error = client.bill_get("PRC_short", &[]).unwrap_err();

    assert_eq!(invalid_argument(error), "--id");
    assert!(requests(&client).is_empty());
}

// ---------- 포함 항목 ----------

fn government_bill_with(
    parts: &[BillPart],
    extra: Vec<Result<Response, TransportError>>,
) -> (
    Result<taxsift_ingest_core::assembly::BillDocument, Error>,
    Vec<Request>,
) {
    let mut responses = vec![
        receipt(SANGSOK_GOV, "제21대"),
        sample_ok("allbill-sangsok-amended"),
    ];
    responses.extend(extra);
    let client = client(FakeTransport::new(responses));
    let result = client.bill_get(SANGSOK_GOV, parts);
    let sent = requests(&client);
    (result, sent)
}

#[test]
fn proposal_reason_is_chosen_by_bill_id_and_line_cleaned() {
    let (result, sent) = government_bill_with(
        &[BillPart::ProposalReason],
        vec![sample_ok("summary-sangsok-gov")],
    );

    let reason = result.unwrap().proposal_reason.unwrap();
    assert_eq!(service(&sent[2]), "BPMBILLSUMMARY");
    assert_eq!(param(&sent[2], "BILL_NO"), Some("2117152"));
    assert_eq!(reason.status, FullTextStatus::Provided);
    let text = reason.text.unwrap();
    let lines: Vec<&str> = text.split('\n').collect();
    assert_eq!(lines[0], "제안이유");
    assert!(
        lines[1].starts_with("원활한 가업 승계를 지원하기 위하여"),
        "{}",
        lines[1]
    );
    assert!(lines.contains(&"주요내용"));
    assert!(lines.contains(&"참고사항"));
    assert!(
        lines.iter().all(|l| !l.is_empty() && l.trim() == *l),
        "{text}"
    );
}

#[test]
fn proposal_reason_is_not_provided_without_a_matching_non_blank_summary() {
    let summary = |id: &str, text: Value| {
        html_ok(&wrap(
            "BPMBILLSUMMARY",
            1,
            vec![
                json!({"BILL_NO": "2117152", "BILL_NAME": "x", "BILL_ID": id, "SUMMARY": text, "AGE": "21"}),
            ],
        ))
    };
    for third in [
        info_200(),
        summary(AMENDMENT, json!("다른 의안의 제안이유")),
        summary(SANGSOK_GOV, Value::Null),
        summary(SANGSOK_GOV, json!("  \n \r\n ")),
    ] {
        let (result, _) = government_bill_with(&[BillPart::ProposalReason], vec![third]);
        let reason = result.unwrap().proposal_reason.unwrap();
        assert_eq!(reason.status, FullTextStatus::NotProvided);
        assert_eq!(reason.text, None);
    }
}

#[test]
fn crlf_and_cr_line_breaks_are_normalized() {
    let body = wrap(
        "BPMBILLSUMMARY",
        1,
        vec![json!({
            "BILL_NO": "2117152", "BILL_NAME": "x", "BILL_ID": SANGSOK_GOV, "AGE": "21",
            "SUMMARY": "제안이유\r\n  첫째 줄  \r\r\n둘째 줄\r",
        })],
    );
    let (result, _) = government_bill_with(&[BillPart::ProposalReason], vec![html_ok(&body)]);

    assert_eq!(
        result.unwrap().proposal_reason.unwrap().text.as_deref(),
        Some("제안이유\n첫째 줄\n둘째 줄")
    );
}

#[test]
fn meetings_are_read_with_a_hundred_rows_per_page() {
    let client = client(FakeTransport::new(vec![
        sample_ok("receipt-jongbu"),
        sample_ok("allbill-jongbu"),
        sample_ok("judge-conf-keyed"),
    ]));

    let meetings = client
        .bill_get(JONGBU, &[BillPart::Meetings])
        .unwrap()
        .meetings
        .unwrap();

    let sent = requests(&client);
    assert_eq!(service(&sent[2]), "BILLJUDGECONF");
    assert_eq!(param(&sent[2], "BILL_ID"), Some(JONGBU));
    assert_eq!(param(&sent[2], "pIndex"), Some("1"));
    assert_eq!(param(&sent[2], "pSize"), Some("100"));
    assert_eq!(meetings.total, 7);
    assert_eq!(meetings.items.len(), 7);
    let first = &meetings.items[0];
    assert_eq!(
        first.meeting_name.as_deref(),
        Some("제399회 국회(임시회) 제1차 전체회의")
    );
    assert_eq!(date(&first.date), Some("2022-08-24"));
    assert_eq!(first.result.as_deref(), Some("상정"));
    let last = &meetings.items[6];
    assert_eq!(date(&last.date), Some("2022-09-01"));
    assert_eq!(last.result.as_deref(), Some("의결"));
}

#[test]
fn list_parts_without_results_are_empty_lists() {
    let client = client(FakeTransport::new(vec![
        sample_ok("receipt-jongbu"),
        sample_ok("allbill-jongbu"),
        info_200(),
        sample_ok("bill-search-ref-non-alternative"),
    ]));

    let document = client
        .bill_get(JONGBU, &[BillPart::Meetings, BillPart::MergedBills])
        .unwrap();

    let meetings = document.meetings.unwrap();
    assert_eq!((meetings.total, meetings.items.len()), (0, 0));
    let merged = document.merged_bills.unwrap();
    assert_eq!((merged.total, merged.items.len()), (0, 0));
}

#[test]
fn merged_bills_ask_by_age_and_bill_id_ref() {
    let client = client(FakeTransport::new(vec![
        receipt(ALTERNATIVE, "제21대"),
        sample_ok("allbill-alternative"),
        sample_ok("bill-search-alternative-ref"),
    ]));

    let merged = client
        .bill_get(ALTERNATIVE, &[BillPart::MergedBills])
        .unwrap()
        .merged_bills
        .unwrap();

    let sent = requests(&client);
    assert_eq!(service(&sent[2]), "TVBPMBILL11");
    assert_eq!(param(&sent[2], "AGE"), Some("21"));
    assert_eq!(param(&sent[2], "BILL_ID_REF"), Some(ALTERNATIVE));
    assert_eq!(param(&sent[2], "pSize"), Some("100"));
    assert_eq!(merged.total, 18);
    assert_eq!(merged.items.len(), 18);
    let first = &merged.items[0];
    assert_eq!(first.id, "PRC_X2H1Y1U0Y1H2D1P3Y5M8F2Q5P1X4I7");
    assert_eq!(first.bill_no, "2112862");
    assert_eq!(first.name, "상속세 및 증여세법 일부개정법률안");
    assert_eq!(first.proposer_kind_name.as_deref(), Some("의원"));
    assert_eq!(first.proposer_name.as_deref(), Some("추경호의원 등 14인"));
    assert_eq!(date(&first.proposed_date), Some("2021-10-15"));
    assert_eq!(first.plenary_result.as_deref(), Some("대안반영폐기"));
    assert!(
        merged
            .items
            .iter()
            .any(|b| b.bill_no == "2112393" && b.proposer_kind_name.as_deref() == Some("정부"))
    );
}

fn meeting_rows(count: usize, id: &str) -> Vec<Value> {
    (0..count)
        .map(|i| {
            json!({
                "ERACO": "제21대", "BILL_ID": id, "BILL_NO": "2116313", "BILL_NM": "x",
                "PPSR": "y", "PPSL_DT": "2022-07-05",
                "JRCMIT_CONF_NM": format!("회의 {i}"), "JRCMIT_CONF_DT": "2022-08-24",
                "JRCMIT_CONF_RSLT": "상정",
            })
        })
        .collect()
}

fn meetings_with(
    pages: Vec<Result<Response, TransportError>>,
) -> (
    Result<taxsift_ingest_core::assembly::BillDocument, Error>,
    Vec<Request>,
) {
    let mut responses = vec![sample_ok("receipt-jongbu"), sample_ok("allbill-jongbu")];
    responses.extend(pages);
    let client = client(FakeTransport::new(responses));
    let result = client.bill_get(JONGBU, &[BillPart::Meetings]);
    let sent = requests(&client);
    (result, sent)
}

#[test]
fn list_parts_page_until_the_total_is_reached() {
    let (result, sent) = meetings_with(vec![
        html_ok(&wrap("BILLJUDGECONF", 150, meeting_rows(100, JONGBU))),
        html_ok(&wrap("BILLJUDGECONF", 150, meeting_rows(50, JONGBU))),
    ]);

    let meetings = result.unwrap().meetings.unwrap();
    assert_eq!(meetings.total, 150);
    assert_eq!(meetings.items.len(), 150);
    assert_eq!(param(&sent[2], "pIndex"), Some("1"));
    assert_eq!(param(&sent[3], "pIndex"), Some("2"));
}

#[test]
fn list_parts_reject_paging_they_cannot_finish_or_trust() {
    let cases: Vec<Vec<Result<Response, TransportError>>> = vec![
        // 5쪽(500행)을 넘는 목록
        vec![html_ok(&wrap(
            "BILLJUDGECONF",
            501,
            meeting_rows(100, JONGBU),
        ))],
        // 끝나기 전의 빈 쪽
        vec![
            html_ok(&wrap("BILLJUDGECONF", 150, meeting_rows(100, JONGBU))),
            html_ok(&wrap("BILLJUDGECONF", 150, vec![])),
        ],
        // 쪽마다 다른 전체 건수
        vec![
            html_ok(&wrap("BILLJUDGECONF", 150, meeting_rows(100, JONGBU))),
            html_ok(&wrap("BILLJUDGECONF", 151, meeting_rows(50, JONGBU))),
        ],
        // 요청한 100행보다 많은 행
        vec![html_ok(&wrap(
            "BILLJUDGECONF",
            101,
            meeting_rows(101, JONGBU),
        ))],
        // 전체 건수보다 많은 행
        vec![html_ok(&wrap("BILLJUDGECONF", 2, meeting_rows(3, JONGBU)))],
        // 다른 의안의 회의
        vec![html_ok(&wrap(
            "BILLJUDGECONF",
            1,
            meeting_rows(1, SANGSOK_GOV),
        ))],
    ];
    for pages in cases {
        let (result, _) = meetings_with(pages);
        assert_unexpected_structure(result.unwrap_err());
    }
}

#[test]
fn merged_bill_rows_with_a_bad_id_are_unexpected_structure() {
    let mut rows = sample_rows("bill-search-alternative-ref", "TVBPMBILL11");
    rows.truncate(1);
    rows[0]["BILL_ID"] = json!("PRC_X&KEY=y");
    let client = client(FakeTransport::new(vec![
        receipt(ALTERNATIVE, "제21대"),
        sample_ok("allbill-alternative"),
        html_ok(&wrap("TVBPMBILL11", 1, rows)),
    ]));

    let error = client
        .bill_get(ALTERNATIVE, &[BillPart::MergedBills])
        .unwrap_err();

    assert_unexpected_structure(error);
}

#[test]
fn merged_bill_rows_with_a_non_numeric_bill_no_are_unexpected_structure() {
    let mut rows = sample_rows("bill-search-alternative-ref", "TVBPMBILL11");
    rows.truncate(1);
    rows[0]["BILL_NO"] = json!("2112862-1");
    let client = client(FakeTransport::new(vec![
        receipt(ALTERNATIVE, "제21대"),
        sample_ok("allbill-alternative"),
        html_ok(&wrap("TVBPMBILL11", 1, rows)),
    ]));

    let error = client
        .bill_get(ALTERNATIVE, &[BillPart::MergedBills])
        .unwrap_err();

    assert_unexpected_structure(error);
}

#[test]
fn each_part_is_requested_once_in_a_fixed_order_with_the_key_only_in_the_query() {
    let client = client(FakeTransport::new(vec![
        receipt(SANGSOK_GOV, "제21대"),
        sample_ok("allbill-sangsok-amended"),
        sample_ok("summary-sangsok-gov"),
        info_200(),
        info_200(),
    ]));

    client
        .bill_get(
            SANGSOK_GOV,
            &[
                BillPart::MergedBills,
                BillPart::ProposalReason,
                BillPart::Meetings,
                BillPart::ProposalReason,
            ],
        )
        .unwrap();

    let sent = requests(&client);
    assert_eq!(
        sent.iter().map(service).collect::<Vec<_>>(),
        [
            "BILLRCPV2",
            "ALLBILLV2",
            "BPMBILLSUMMARY",
            "BILLJUDGECONF",
            "TVBPMBILL11"
        ]
    );
    for request in &sent {
        assert_eq!(param(request, "KEY"), Some(KEY));
        assert_eq!(param(request, "Type"), Some("json"));
        assert!(!request.url.contains(KEY), "{}", request.url);
        assert!(request.url.starts_with(&format!("{BASE}/portal/openapi/")));
    }
}

// ---------- 오류 코드 ----------

#[test]
fn bill_errors_map_to_contract_codes() {
    let cases = [
        (
            Error::AssemblyAuth {
                source_result: "ERROR-290".into(),
                source_message: None,
            },
            "source_auth",
        ),
        (
            Error::AssemblySourceError {
                source_result: "ERROR-337".into(),
                source_message: None,
            },
            "source_error",
        ),
        (
            Error::BillUnsupported {
                id: AMENDMENT.into(),
                reason: BillUnsupportedReason::NotInIntegratedApi,
            },
            "unsupported",
        ),
        (
            Error::NotFound {
                target: NotFoundTarget::Bill { id: JONGBU.into() },
            },
            "not_found",
        ),
    ];
    for (error, code) in cases {
        assert_eq!(error.code(), code, "{error:?}");
    }
}

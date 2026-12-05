//! 국세청 행정규칙(고시·훈령) 검색과 조회(#106). 원천 응답은 docs/architecture/source-samples의 `admrule-*` 표본을 쓴다.

mod support;

use std::rc::Rc;
use std::time::Duration;

use serde_json::{Value, json};
use support::{FakeClock, FakeTransport, assert_matches_schema_def, response, sample};
use taxsift_ingest_core::cache::{CacheOptions, ClientCache, StoreHandle};
use taxsift_ingest_core::diagnostics::Diagnostics;
use taxsift_ingest_core::http::{Request, Response, Transport, TransportError};
use taxsift_ingest_core::model::FullTextStatus;
use taxsift_ingest_core::nts::{
    AdminRuleDocument, AdminRuleGetRequest, AdminRuleSearchRequest, AdminRuleSearchResult,
    AdminRuleType, BASE_URL, NtsClient,
};
use taxsift_ingest_core::{Error, FormatReason, NotFoundTarget};

const HUNRYUNG_ID: &str = "100000000000037184";
const HUNRYUNG_LATEST: &str = "100000000000000535";
const GANPYEON_ID: &str = "100000000000035013";
const GANPYEON_LATEST: &str = "100000000000000212";

fn sample_json(name: &str) -> Value {
    serde_json::from_str(&sample(&format!("source-samples/{name}.response.json"))).unwrap()
}

fn sample_param_data(name: &str) -> Value {
    let request: Value =
        serde_json::from_str(&sample(&format!("source-samples/{name}.request.json"))).unwrap();
    request["paramData"].clone()
}

fn ok(body: &Value) -> Result<Response, TransportError> {
    Ok(response(200, Some("application/json"), &body.to_string()))
}

/// 요청 기록을 들여다볼 수 있게 `FakeTransport`를 공유하는 전송.
struct Shared(Rc<FakeTransport>);

impl Transport for Shared {
    fn send(&self, request: &Request) -> Result<Response, TransportError> {
        self.0.send(request)
    }
}

fn client_with(bodies: &[Value]) -> (NtsClient<Shared>, Rc<FakeTransport>) {
    let fake = Rc::new(FakeTransport::new(bodies.iter().map(ok).collect()));
    (NtsClient::new(Shared(Rc::clone(&fake)), BASE_URL), fake)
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

fn search_request(query: &str) -> AdminRuleSearchRequest {
    AdminRuleSearchRequest {
        rule_type: AdminRuleType::Notice,
        query: query.to_string(),
        page: 1,
        limit: 10,
    }
}

fn search(body: &Value, req: &AdminRuleSearchRequest) -> Result<AdminRuleSearchResult, Error> {
    client_with(std::slice::from_ref(body))
        .0
        .search_admin_rules(req)
}

fn get_request(rule_type: AdminRuleType, id: &str) -> AdminRuleGetRequest {
    AdminRuleGetRequest {
        rule_type,
        id: id.to_string(),
        version: None,
        max_chars: 200_000,
        offset: 0,
    }
}

fn hunryung() -> AdminRuleGetRequest {
    get_request(AdminRuleType::Directive, HUNRYUNG_ID)
}

fn get(bodies: &[Value], req: &AdminRuleGetRequest) -> Result<AdminRuleDocument, Error> {
    client_with(bodies).0.get_admin_rule(req)
}

fn history() -> Value {
    sample_json("admrule-history-pr03-hunryung")
}

fn detail() -> Value {
    sample_json("admrule-detail-pr02-hunryung")
}

fn is_unexpected_structure(error: &Error) -> bool {
    matches!(
        error,
        Error::SourceFormat {
            reason: FormatReason::UnexpectedStructure,
            ..
        }
    )
}

fn rows<'a>(body: &'a mut Value, action: &str, list: &str) -> &'a mut Vec<Value> {
    body["data"][action][list].as_array_mut().unwrap()
}

// ---------- 검색 ----------

#[test]
fn search_sample_maps_every_field() {
    let result = search(
        &sample_json("admrule-search-gosi-ganpyeon2"),
        &search_request("간편장부 고시"),
    )
    .unwrap();
    assert_eq!(result.items.len(), 1);
    let item = serde_json::to_value(&result.items[0]).unwrap();
    assert_eq!(
        item,
        json!({
            "id": GANPYEON_ID,
            "type": "notice",
            "name": "간편장부 고시",
            "issued_date": { "value": "2024-07-19", "raw": "20240719" },
            "department": "국세청(소득세과)",
            "subject": { "code": "09", "name": "소득" },
        })
    );
    assert_matches_schema_def(&item, "admin_rule_item");
    assert_eq!(result.pagination.total, Some(1));
    assert_eq!(result.pagination.returned, 1);
    assert_eq!(result.pagination.has_more, Some(false));
    assert_eq!(result.pagination.next_page, None);
}

#[test]
fn search_sends_sample_param_data_for_notice() {
    let (client, fake) = client_with(&[sample_json("admrule-search-gosi-ganpyeon2")]);
    client
        .search_admin_rules(&search_request("간편장부 고시"))
        .unwrap();
    let sent = fake.requests.borrow();
    assert_eq!(sent.len(), 1);
    assert_eq!(form_value(&sent[0], "actionId"), "ASISTF001MR01");
    assert_eq!(
        param_data(&sent[0]),
        sample_param_data("admrule-search-gosi-ganpyeon2")
    );
}

#[test]
fn search_directive_sends_class_code_03_and_trims_query() {
    let (client, fake) = client_with(&[sample_json("admrule-search-hunryung-wonchun")]);
    let result = client
        .search_admin_rules(&AdminRuleSearchRequest {
            rule_type: AdminRuleType::Directive,
            query: "  원천징수사무처리규정 ".to_string(),
            page: 1,
            limit: 10,
        })
        .unwrap();
    assert_eq!(result.items[0].id, HUNRYUNG_ID);
    let sent = fake.requests.borrow();
    assert_eq!(
        param_data(&sent[0]),
        sample_param_data("admrule-search-hunryung-wonchun")
    );
}

#[test]
fn search_pagination_uses_record_count_as_total() {
    let mut body = sample_json("admrule-search-gosi-partial");
    let req = AdminRuleSearchRequest {
        limit: 5,
        ..search_request("기준시가")
    };
    let result = search(&body, &req).unwrap();
    assert_eq!(result.items.len(), 5);
    assert_eq!(result.pagination.total, Some(14));
    assert_eq!(result.pagination.has_more, Some(true));
    assert_eq!(result.pagination.next_page, Some(2));
    // 원천 순서를 그대로 낸다.
    let ids: Vec<&str> = result.items.iter().map(|i| i.id.as_str()).collect();
    let expected: Vec<String> = body["data"]["ASISTF001MR01"]["notcFeldDVOList"]
        .as_array_mut()
        .unwrap()
        .iter()
        .map(|r| r["ntarBscId"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids, expected.iter().map(String::as_str).collect::<Vec<_>>());
}

#[test]
fn search_without_rows_returns_empty_items_and_total_zero() {
    let body = sample_json("admrule-search-gosi-all");
    let result = search(&body, &search_request("없는규칙")).unwrap();
    assert!(result.items.is_empty());
    assert_eq!(result.pagination.total, Some(0));
    assert_eq!(result.pagination.has_more, Some(false));
}

#[test]
fn search_item_without_department_and_subject_has_nulls_and_name_is_trimmed() {
    let mut body = sample_json("admrule-search-gosi-ganpyeon2");
    let row = &mut rows(&mut body, "ASISTF001MR01", "notcFeldDVOList")[0];
    row["ntarNm"] = json!("  간편장부 고시 ");
    row["ntstJrsdDnoNm"] = Value::Null;
    row["ntstSjtClCd"] = Value::Null;
    row["ntstSjtClNm"] = Value::Null;
    let result = search(&body, &search_request("간편장부 고시")).unwrap();
    let item = serde_json::to_value(&result.items[0]).unwrap();
    assert_eq!(item["name"], "간편장부 고시");
    assert_eq!(item["department"], Value::Null);
    assert_eq!(item["subject"], Value::Null);
    assert_matches_schema_def(&item, "admin_rule_item");
}

#[test]
fn search_rejects_invalid_arguments_before_any_request() {
    let cases = [
        (search_request("   "), "<QUERY>"),
        (search_request(&"가".repeat(201)), "<QUERY>"),
        (
            AdminRuleSearchRequest {
                page: 0,
                ..search_request("a")
            },
            "--page",
        ),
        (
            AdminRuleSearchRequest {
                page: 1001,
                ..search_request("a")
            },
            "--page",
        ),
        (
            AdminRuleSearchRequest {
                limit: 0,
                ..search_request("a")
            },
            "--limit",
        ),
        (
            AdminRuleSearchRequest {
                limit: 101,
                ..search_request("a")
            },
            "--limit",
        ),
    ];
    for (req, argument) in cases {
        let (client, fake) = client_with(&[]);
        match client.search_admin_rules(&req) {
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
    let req = AdminRuleSearchRequest {
        page: 1000,
        limit: 100,
        ..search_request(&"가".repeat(200))
    };
    let body = sample_json("admrule-search-gosi-all");
    assert!(search(&body, &req).is_ok());
}

type RowEdit = Box<dyn Fn(&mut Value)>;

#[test]
fn search_source_format_errors() {
    let base = sample_json("admrule-search-gosi-ganpyeon2");
    let edits: Vec<(&str, RowEdit)> = vec![
        (
            "행의 ntarClCd가 요청한 유형과 다르다",
            Box::new(|r| r["ntarClCd"] = json!("03")),
        ),
        (
            "ntarBscId가 없다",
            Box::new(|r| r["ntarBscId"] = Value::Null),
        ),
        (
            "ntarBscId가 숫자가 아니다",
            Box::new(|r| r["ntarBscId"] = json!("abc")),
        ),
        ("ntarNm이 없다", Box::new(|r| r["ntarNm"] = Value::Null)),
        (
            "ntarPmgDt가 없다",
            Box::new(|r| r["ntarPmgDt"] = Value::Null),
        ),
        (
            "ntarPmgDt가 달력에 없다",
            Box::new(|r| r["ntarPmgDt"] = json!("20240231")),
        ),
        (
            "ntarPmgDt 형식이 다르다",
            Box::new(|r| r["ntarPmgDt"] = json!("2024-07-19")),
        ),
    ];
    for (label, edit) in edits {
        let mut body = base.clone();
        edit(&mut rows(&mut body, "ASISTF001MR01", "notcFeldDVOList")[0]);
        let error = search(&body, &search_request("간편장부 고시")).unwrap_err();
        assert!(is_unexpected_structure(&error), "{label}: {error:?}");
    }
}

#[test]
fn search_more_rows_than_limit_is_source_format_error() {
    let body = sample_json("admrule-search-gosi-partial");
    let req = AdminRuleSearchRequest {
        limit: 4,
        ..search_request("기준시가")
    };
    let error = search(&body, &req).unwrap_err();
    assert!(is_unexpected_structure(&error), "{error:?}");
}

// ---------- 조회: 요청과 판 선택 ----------

#[test]
fn get_sends_history_then_detail_requests_matching_samples() {
    let (client, fake) = client_with(&[history(), detail()]);
    client.get_admin_rule(&hunryung()).unwrap();
    let sent = fake.requests.borrow();
    assert_eq!(sent.len(), 2);
    assert_eq!(form_value(&sent[0], "actionId"), "ASISTA011PR03");
    assert_eq!(
        param_data(&sent[0]),
        sample_param_data("admrule-history-pr03-hunryung")
    );
    assert_eq!(form_value(&sent[1], "actionId"), "ASISTA011PR02");
    assert_eq!(
        param_data(&sent[1]),
        sample_param_data("admrule-detail-pr02-hunryung")
    );
}

#[test]
fn get_default_picks_latest_issued_version_and_maps_every_field() {
    let doc = get(&[history(), detail()], &hunryung()).unwrap();
    let value = serde_json::to_value(&doc).unwrap();
    assert_eq!(
        value["rule"],
        json!({ "id": HUNRYUNG_ID, "type": "directive", "name": "원천징수사무처리규정" })
    );
    assert_eq!(
        value["version"],
        json!({
            "id": HUNRYUNG_LATEST,
            "issued_date": { "value": "2026-09-21", "raw": "20260921" },
            "issue_no": "2764",
            "effective_date": null,
        })
    );
    let versions = value["versions"].as_array().unwrap();
    assert_eq!(versions.len(), 9);
    assert_eq!(versions[0]["id"], HUNRYUNG_LATEST);
    assert_eq!(versions[1]["id"], "100000000000000302");
    assert_eq!(
        versions[1]["effective_date"],
        json!({ "value": "2022-12-19", "raw": "20221219" })
    );
    assert_eq!(value["file_id"], "300000000001230701");
    assert_eq!(value["url"], "https://taxlaw.nts.go.kr/st/USESTG001M.do");
    assert_matches_schema_def(&value["version"], "admin_rule_version");
    for version in versions {
        assert_matches_schema_def(version, "admin_rule_version");
    }
}

#[test]
fn get_notice_url_is_the_notice_list_screen() {
    let doc = get(
        &[
            sample_json("admrule-history-pr03"),
            sample_json("admrule-detail-pr02"),
        ],
        &get_request(AdminRuleType::Notice, GANPYEON_ID),
    )
    .unwrap();
    assert_eq!(doc.url, "https://taxlaw.nts.go.kr/st/USESTF001M.do");
}

#[test]
fn get_version_picks_that_version_and_requests_its_detail() {
    let mut detail = detail();
    for row in rows(&mut detail, "ASISTA011PR02", "mndtAmstRuleDetailDVOList") {
        row["ntarBrkdId"] = json!("100000000000000302");
        row["ntarPmgNo"] = json!("2544");
        row["ntarPmgDt"] = json!("20221219");
    }
    let (client, fake) = client_with(&[history(), detail]);
    let req = AdminRuleGetRequest {
        version: Some("100000000000000302".to_string()),
        ..hunryung()
    };
    let doc = client.get_admin_rule(&req).unwrap();
    assert_eq!(doc.version.id, "100000000000000302");
    assert_eq!(doc.version.issue_no.as_deref(), Some("2544"));
    assert_eq!(doc.versions.len(), 9);
    let sent = fake.requests.borrow();
    assert_eq!(param_data(&sent[1])["ntarBrkdId"], "100000000000000302");
}

#[test]
fn get_unknown_version_is_not_found_without_detail_request() {
    let (client, fake) = client_with(&[history()]);
    let req = AdminRuleGetRequest {
        version: Some("100000000000999999".to_string()),
        ..hunryung()
    };
    match client.get_admin_rule(&req) {
        Err(Error::NotFound {
            target:
                NotFoundTarget::AdminRuleVersion {
                    rule_type,
                    id,
                    version_id,
                },
        }) => {
            assert_eq!(rule_type, AdminRuleType::Directive);
            assert_eq!(id, HUNRYUNG_ID);
            assert_eq!(version_id, "100000000000999999");
        }
        other => panic!("not_found(version)이어야 한다: {other:?}"),
    }
    assert_eq!(fake.requests.borrow().len(), 1);
}

#[test]
fn get_empty_history_is_not_found_admin_rule() {
    let (client, fake) = client_with(&[sample_json("admrule-history-wrongtype")]);
    match client.get_admin_rule(&hunryung()) {
        Err(Error::NotFound {
            target: NotFoundTarget::AdminRule { rule_type, id },
        }) => {
            assert_eq!(rule_type, AdminRuleType::Directive);
            assert_eq!(id, HUNRYUNG_ID)
        }
        other => panic!("not_found(admin_rule)이어야 한다: {other:?}"),
    }
    assert_eq!(fake.requests.borrow().len(), 1);
}

#[test]
fn get_rejects_invalid_id_and_version_before_any_request() {
    let cases = [
        (
            AdminRuleGetRequest {
                id: "".to_string(),
                ..hunryung()
            },
            "--id",
        ),
        (
            AdminRuleGetRequest {
                id: "10000000000003718a".to_string(),
                ..hunryung()
            },
            "--id",
        ),
        (
            AdminRuleGetRequest {
                version: Some("12x".to_string()),
                ..hunryung()
            },
            "--version",
        ),
        (
            AdminRuleGetRequest {
                version: Some("".to_string()),
                ..hunryung()
            },
            "--version",
        ),
    ];
    for (req, argument) in cases {
        let (client, fake) = client_with(&[]);
        match client.get_admin_rule(&req) {
            Err(Error::InvalidArgument { argument: got, .. }) => {
                assert_eq!(got, argument, "{req:?}")
            }
            other => panic!("InvalidArgument가 아니다: {req:?} -> {other:?}"),
        }
        assert!(fake.requests.borrow().is_empty(), "{req:?}");
    }
}

#[test]
fn get_id_keeps_leading_zeros() {
    let mut history = sample_json("admrule-history-wrongtype");
    history["data"]["ASISTA011PR03"]["ntarHsryInqrCtlDVOList"] = json!([]);
    let (client, fake) = client_with(&[history]);
    let _ = client.get_admin_rule(&get_request(AdminRuleType::Notice, "00123"));
    let sent = fake.requests.borrow();
    assert_eq!(param_data(&sent[0])["ntarBscId"], "00123");
    assert_eq!(param_data(&sent[0])["ntarClCd"], "01");
}

fn version_row(brkd: &str, date: Value, no: Value) -> Value {
    json!({
        "ntarBscId": HUNRYUNG_ID,
        "ntarBrkdId": brkd,
        "ntarPmgDt": date,
        "ntarPmgNo": no,
        "ntarEnfrDt": null,
        "ntarEnfrCl": "N",
    })
}

fn history_with(versions: Vec<Value>) -> Value {
    let mut body = history();
    body["data"]["ASISTA011PR03"]["ntarHsryInqrCtlDVOList"] = Value::Array(versions);
    body
}

fn detail_for(brkd: &str) -> Value {
    let mut body = detail();
    for row in rows(&mut body, "ASISTA011PR02", "mndtAmstRuleDetailDVOList") {
        row["ntarBrkdId"] = json!(brkd);
    }
    body
}

#[test]
fn get_default_sorts_by_issued_date_not_source_order() {
    let history = history_with(vec![
        version_row("1", json!("20200101"), json!("1")),
        version_row("2", json!("20230101"), json!("1")),
        version_row("3", json!("20210101"), json!("1")),
    ]);
    let doc = get(&[history, detail_for("2")], &hunryung()).unwrap();
    assert_eq!(doc.version.id, "2");
    // versions는 원천 순서를 지킨다.
    let ids: Vec<&str> = doc.versions.iter().map(|v| v.id.as_str()).collect();
    assert_eq!(ids, ["1", "2", "3"]);
}

#[test]
fn get_same_day_versions_compare_issue_number_numerically() {
    let history = history_with(vec![
        version_row("1", json!("20230101"), json!("9")),
        version_row("2", json!("20230101"), json!("10")),
    ]);
    let doc = get(&[history, detail_for("2")], &hunryung()).unwrap();
    assert_eq!(doc.version.id, "2");
}

#[test]
fn get_tie_on_date_and_issue_number_is_source_format_error() {
    let history = history_with(vec![
        version_row("1", json!("20230101"), json!("10")),
        version_row("2", json!("20230101"), json!("10")),
    ]);
    let error = get(&[history], &hunryung()).unwrap_err();
    assert!(is_unexpected_structure(&error), "{error:?}");
}

#[test]
fn get_same_day_versions_without_issue_numbers_is_source_format_error() {
    let history = history_with(vec![
        version_row("1", json!("20230101"), Value::Null),
        version_row("2", json!("20230101"), Value::Null),
    ]);
    let error = get(&[history], &hunryung()).unwrap_err();
    assert!(is_unexpected_structure(&error), "{error:?}");
}

#[test]
fn get_bad_issued_date_in_history_is_source_format_error() {
    for bad in [Value::Null, json!("20230231"), json!("2023-01-01")] {
        let history = history_with(vec![
            version_row("1", json!("20230101"), json!("1")),
            version_row("2", bad.clone(), json!("1")),
        ]);
        let error = get(&[history], &hunryung()).unwrap_err();
        assert!(is_unexpected_structure(&error), "{bad}: {error:?}");
    }
}

#[test]
fn get_explicit_version_ignores_tie_on_other_versions() {
    let history = history_with(vec![
        version_row("1", json!("20230101"), json!("10")),
        version_row("2", json!("20230101"), json!("10")),
        version_row("3", json!("20200101"), json!("3")),
    ]);
    let req = AdminRuleGetRequest {
        version: Some("3".to_string()),
        ..hunryung()
    };
    let doc = get(&[history, detail_for("3")], &req).unwrap();
    assert_eq!(doc.version.id, "3");
}

// ---------- 조회: 상세 ----------

#[test]
fn get_empty_detail_is_source_format_error() {
    let mut empty = detail();
    *rows(&mut empty, "ASISTA011PR02", "mndtAmstRuleDetailDVOList") = vec![];
    let error = get(&[history(), empty], &hunryung()).unwrap_err();
    assert!(is_unexpected_structure(&error), "{error:?}");

    let mut missing = detail();
    missing["data"]["ASISTA011PR02"]["mndtAmstRuleDetailDVOList"] = Value::Null;
    let error = get(&[history(), missing], &hunryung()).unwrap_err();
    assert!(is_unexpected_structure(&error), "{error:?}");
}

#[test]
fn get_detail_row_for_another_rule_or_version_is_source_format_error() {
    for key in ["ntarBscId", "ntarBrkdId"] {
        let mut body = detail();
        rows(&mut body, "ASISTA011PR02", "mndtAmstRuleDetailDVOList")[2][key] =
            json!("100000000000999999");
        let error = get(&[history(), body], &hunryung()).unwrap_err();
        assert!(is_unexpected_structure(&error), "{key}: {error:?}");
    }
}

#[test]
fn get_full_text_joins_converted_rows_with_newlines() {
    let mut body = detail();
    let list = rows(&mut body, "ASISTA011PR02", "mndtAmstRuleDetailDVOList");
    list.truncate(3);
    list[0]["ntarTextCntn"] = json!("제1장 총칙<br>");
    list[1]["ntarTextCntn"] = json!("<p>제1조(목적)</p><p>이 규정은 &amp; 한다.</p>");
    list[2]["ntarTextCntn"] = json!("   ");
    let doc = get(&[history(), body], &hunryung()).unwrap();
    assert_eq!(doc.full_text.status, FullTextStatus::Provided);
    assert_eq!(
        doc.full_text.text.as_deref(),
        Some("제1장 총칙\n제1조(목적)\n이 규정은 & 한다.")
    );
    assert_eq!(doc.full_text.total_chars, Some(26));
    assert_matches_schema_def(&serde_json::to_value(&doc.full_text).unwrap(), "full_text");
}

#[test]
fn get_sample_rows_all_contribute_and_max_chars_offset_continue_reading() {
    let full = get(&[history(), detail()], &hunryung()).unwrap();
    let text = full.full_text.text.clone().unwrap();
    assert!(text.starts_with("제1장 총칙\n"), "{text}");
    assert_eq!(full.full_text.next_offset, None);
    let total = full.full_text.total_chars.unwrap();

    let req = AdminRuleGetRequest {
        max_chars: 300,
        ..hunryung()
    };
    let part = get(&[history(), detail()], &req).unwrap().full_text;
    assert_eq!(part.returned_chars, 300);
    assert!(part.truncated);
    assert_eq!(part.next_offset, Some(300));
    assert_eq!(part.total_chars, Some(total));
    assert_eq!(
        part.text.unwrap(),
        text.chars().take(300).collect::<String>()
    );

    let req = AdminRuleGetRequest {
        max_chars: 300,
        offset: 300,
        ..hunryung()
    };
    let next = get(&[history(), detail()], &req).unwrap().full_text;
    assert_eq!(next.offset, 300);
    assert_eq!(
        next.text.unwrap(),
        text.chars().skip(300).take(300).collect::<String>()
    );
}

#[test]
fn get_offset_beyond_total_is_invalid_argument() {
    let total = get(&[history(), detail()], &hunryung())
        .unwrap()
        .full_text
        .total_chars
        .unwrap();
    let req = AdminRuleGetRequest {
        offset: total,
        ..hunryung()
    };
    match get(&[history(), detail()], &req) {
        Err(Error::InvalidArgument { argument, .. }) => assert_eq!(argument, "--offset"),
        other => panic!("invalid_argument여야 한다: {other:?}"),
    }
}

#[test]
fn get_attachment_only_rule_has_no_full_text_and_keeps_file_id() {
    let doc = get(
        &[
            sample_json("admrule-history-pr03"),
            sample_json("admrule-detail-pr02"),
        ],
        &get_request(AdminRuleType::Notice, GANPYEON_ID),
    )
    .unwrap();
    assert_eq!(doc.version.id, GANPYEON_LATEST);
    assert_eq!(doc.rule.name, "간편장부 고시");
    assert_eq!(doc.full_text.status, FullTextStatus::NotProvided);
    assert_eq!(doc.full_text.text, None);
    assert_eq!(doc.full_text.total_chars, None);
    assert_eq!(doc.file_id.as_deref(), Some("300000000000978992"));
    assert_eq!(doc.versions.len(), 7);
    assert_eq!(doc.versions[6].issue_no.as_deref(), Some("03"));
}

#[test]
fn get_empty_file_id_is_null() {
    let mut body = detail();
    for row in rows(&mut body, "ASISTA011PR02", "mndtAmstRuleDetailDVOList") {
        row["fleId"] = json!("");
    }
    let doc = get(&[history(), body], &hunryung()).unwrap();
    assert_eq!(doc.file_id, None);
}

#[test]
fn get_html_over_one_mebibyte_is_source_format_error() {
    let mut body = detail();
    let list = rows(&mut body, "ASISTA011PR02", "mndtAmstRuleDetailDVOList");
    list.truncate(2);
    list[0]["ntarTextCntn"] = json!("가".repeat(600 * 1024));
    list[1]["ntarTextCntn"] = json!("나".repeat(600 * 1024));
    let error = get(&[history(), body], &hunryung()).unwrap_err();
    assert!(is_unexpected_structure(&error), "{error:?}");
}

// ---------- 캐시 ----------

const T0: i64 = 1_800_000_000_000;
const HOUR: i64 = 60 * 60 * 1000;
const DAY: i64 = 24 * HOUR;

struct CacheEnv {
    dir: tempfile::TempDir,
    clock: FakeClock,
}

impl CacheEnv {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            clock: FakeClock::at(T0),
        }
    }

    fn cache(&self) -> Rc<ClientCache> {
        let diagnostics = Rc::new(Diagnostics::new());
        let handle = Rc::new(StoreHandle::new(
            Some(
                self.dir
                    .path()
                    .join(taxsift_ingest_core::cache::CACHE_FILE_NAME),
            ),
            CacheOptions {
                busy_timeout: Duration::ZERO,
                ..CacheOptions::default()
            },
            Rc::new(self.clock.clone()),
            Rc::clone(&diagnostics),
        ));
        Rc::new(ClientCache::new(
            handle,
            Rc::new(self.clock.clone()),
            diagnostics,
            false,
        ))
    }

    fn client(&self, bodies: &[Value]) -> (NtsClient<Shared>, Rc<FakeTransport>) {
        let (client, fake) = client_with(bodies);
        (client.with_cache(self.cache()), fake)
    }
}

#[test]
fn search_second_call_is_served_from_cache_until_one_hour() {
    let env = CacheEnv::new();
    let body = sample_json("admrule-search-gosi-ganpyeon2");
    let req = search_request("간편장부 고시");
    let (first, fake) = env.client(std::slice::from_ref(&body));
    let a = first.search_admin_rules(&req).unwrap();
    assert_eq!(fake.requests.borrow().len(), 1);

    env.clock.advance(HOUR - 1);
    let (second, fake) = env.client(&[]);
    let b = second.search_admin_rules(&req).unwrap();
    assert_eq!(a, b);
    assert!(fake.requests.borrow().is_empty());

    env.clock.advance(1);
    let (third, fake) = env.client(std::slice::from_ref(&body));
    third.search_admin_rules(&req).unwrap();
    assert_eq!(fake.requests.borrow().len(), 1);
}

#[test]
fn get_history_expires_after_one_hour_but_detail_is_kept_seven_days() {
    let env = CacheEnv::new();
    let (first, fake) = env.client(&[history(), detail()]);
    first.get_admin_rule(&hunryung()).unwrap();
    assert_eq!(fake.requests.borrow().len(), 2);

    // 같은 판을 offset으로 이어 읽어도 원천 요청이 없다.
    env.clock.advance(HOUR - 1);
    let (second, fake) = env.client(&[]);
    let req = AdminRuleGetRequest {
        max_chars: 100,
        offset: 100,
        ..hunryung()
    };
    let doc = second.get_admin_rule(&req).unwrap();
    assert_eq!(doc.full_text.offset, 100);
    assert!(fake.requests.borrow().is_empty());

    // 연혁은 1시간 뒤 다시 받고, 상세는 캐시에서 채운다.
    env.clock.advance(1);
    let (third, fake) = env.client(&[history()]);
    third.get_admin_rule(&hunryung()).unwrap();
    assert_eq!(fake.requests.borrow().len(), 1);
    assert_eq!(
        form_value(&fake.requests.borrow()[0], "actionId"),
        "ASISTA011PR03"
    );

    // 상세는 7일 뒤 만료한다.
    env.clock.advance(DAY * 7);
    let (fourth, fake) = env.client(&[history(), detail()]);
    fourth.get_admin_rule(&hunryung()).unwrap();
    assert_eq!(fake.requests.borrow().len(), 2);
}

#[test]
fn unparsable_response_is_not_cached() {
    let env = CacheEnv::new();
    let mut bad = sample_json("admrule-search-gosi-ganpyeon2");
    rows(&mut bad, "ASISTF001MR01", "notcFeldDVOList")[0]["ntarPmgDt"] = json!("bad");
    let req = search_request("간편장부 고시");
    let (client, _) = env.client(&[bad]);
    assert!(client.search_admin_rules(&req).is_err());

    let (client, fake) = env.client(&[sample_json("admrule-search-gosi-ganpyeon2")]);
    client.search_admin_rules(&req).unwrap();
    assert_eq!(fake.requests.borrow().len(), 1);
}

// ---------- 목록 키 누락과 본문 타입 (리뷰 지적) ----------

#[test]
fn search_without_row_list_is_source_format_error() {
    for missing in [None, Some(Value::Null)] {
        let mut body = sample_json("admrule-search-gosi-all");
        let data = body["data"]["ASISTF001MR01"].as_object_mut().unwrap();
        match &missing {
            None => {
                data.remove("notcFeldDVOList");
            }
            Some(value) => {
                data.insert("notcFeldDVOList".into(), value.clone());
            }
        }
        let error = search(&body, &search_request("없는규칙")).unwrap_err();
        assert!(is_unexpected_structure(&error), "{missing:?}: {error:?}");
    }
}

#[test]
fn get_history_without_row_list_is_source_format_not_not_found() {
    for missing in [None, Some(Value::Null)] {
        let mut body = history();
        let data = body["data"]["ASISTA011PR03"].as_object_mut().unwrap();
        match &missing {
            None => {
                data.remove("ntarHsryInqrCtlDVOList");
            }
            Some(value) => {
                data.insert("ntarHsryInqrCtlDVOList".into(), value.clone());
            }
        }
        let error = get(&[body], &hunryung()).unwrap_err();
        assert!(is_unexpected_structure(&error), "{missing:?}: {error:?}");
    }
}

#[test]
fn get_detail_without_row_list_is_source_format_error() {
    let mut body = detail();
    body["data"]["ASISTA011PR02"]
        .as_object_mut()
        .unwrap()
        .remove("mndtAmstRuleDetailDVOList");
    let error = get(&[history(), body], &hunryung()).unwrap_err();
    assert!(is_unexpected_structure(&error), "{error:?}");
}

#[test]
fn get_non_string_body_cell_is_source_format_error() {
    for bad in [json!(1), json!({"html": "제1조"}), json!(["제1조"])] {
        let mut body = detail();
        rows(&mut body, "ASISTA011PR02", "mndtAmstRuleDetailDVOList")[1]["ntarTextCntn"] =
            bad.clone();
        let error = get(&[history(), body], &hunryung()).unwrap_err();
        assert!(is_unexpected_structure(&error), "{bad}: {error:?}");
    }
}

#[test]
fn get_non_string_file_id_is_source_format_error() {
    for bad in [
        json!(300000000001230701u64),
        json!({"id": "1"}),
        json!(true),
    ] {
        let mut body = detail();
        rows(&mut body, "ASISTA011PR02", "mndtAmstRuleDetailDVOList")[0]["fleId"] = bad.clone();
        let error = get(&[history(), body], &hunryung()).unwrap_err();
        assert!(is_unexpected_structure(&error), "{bad}: {error:?}");
    }
}

#[test]
fn get_wrong_typed_optional_history_fields_are_source_format_errors() {
    for (field, bad) in [
        ("ntarPmgNo", json!(2764)),
        ("ntarPmgNo", json!({"no": "2764"})),
        ("ntarEnfrDt", json!(20260921)),
        ("ntarEnfrDt", json!(["20260921"])),
    ] {
        let mut body = history();
        rows(&mut body, "ASISTA011PR03", "ntarHsryInqrCtlDVOList")[1][field] = bad.clone();
        let error = get(&[body, detail()], &hunryung()).unwrap_err();
        assert!(is_unexpected_structure(&error), "{field}={bad}: {error:?}");
    }
}

#[test]
fn search_wrong_typed_optional_fields_are_source_format_errors() {
    for (field, bad) in [
        ("ntstJrsdDnoNm", json!(1)),
        ("ntstSjtClCd", json!(9)),
        ("ntstSjtClNm", json!({"name": "소득"})),
    ] {
        let mut body = sample_json("admrule-search-gosi-ganpyeon2");
        rows(&mut body, "ASISTF001MR01", "notcFeldDVOList")[0][field] = bad.clone();
        let error = search(&body, &search_request("간편장부 고시")).unwrap_err();
        assert!(is_unexpected_structure(&error), "{field}={bad}: {error:?}");
    }
}

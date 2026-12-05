//! `law delegation`(#100): 위임조문 3단비교(`lawService.do?target=thdCmp&knd=2`).
//! 명세: cli-spec.md 8절 `law delegation`, output-contract.md 7절 `law_delegation`.

mod support;

use serde_json::{Value, json};
use support::{FakeTransport, response, sample};
use taxsift_ingest_core::config::{LawOc, resolve_law_oc};
use taxsift_ingest_core::http::{Request, TransportError};
use taxsift_ingest_core::law::{DelegatedArticle, LawClient, LawDelegation};
use taxsift_ingest_core::model::Source;
use taxsift_ingest_core::{Error, FormatReason, NotFoundTarget};

const OC: &str = "TEST-OC-9f3a71";
const BASE: &str = "https://law.test";
const DECREE: &str = "소득세법 시행령";
const RULE: &str = "소득세법 시행규칙";

fn oc() -> LawOc {
    resolve_law_oc(|k| (k == "LAW_OC").then(|| OC.to_string()), None).unwrap()
}

fn json_ok(body: &str) -> Result<taxsift_ingest_core::http::Response, TransportError> {
    Ok(response(200, Some("application/json;charset=UTF-8"), body))
}

fn client_with(
    responses: Vec<Result<taxsift_ingest_core::http::Response, TransportError>>,
) -> LawClient<FakeTransport> {
    LawClient::new(FakeTransport::new(responses), BASE, oc())
}

fn client(bodies: Vec<String>) -> LawClient<FakeTransport> {
    client_with(bodies.iter().map(|b| json_ok(b)).collect())
}

fn law_sample(name: &str) -> String {
    sample(&format!("law-samples/{name}.response.json"))
}

/// 소득세법 위임조문 3단비교 표본(제1조·제2조·제12조·제20조의 39행).
fn income_tax() -> Value {
    serde_json::from_str(&law_sample("thdcmp-001565-knd2")).unwrap()
}

fn rows_mut(body: &mut Value) -> &mut Vec<Value> {
    body["LspttnThdCmpLawXService"]["위임조문삼단비교"]["법률조문"]
        .as_array_mut()
        .unwrap()
}

fn basic_mut(body: &mut Value) -> &mut Value {
    &mut body["LspttnThdCmpLawXService"]["기본정보"]
}

/// "소득세법" 검색 표본(법률·시행령·시행규칙 3건)에서 `names`의 행만 남긴 현행법령 검색 응답.
fn search_of(names: &[&str]) -> String {
    let mut body: Value = serde_json::from_str(&law_sample("search-law-income")).unwrap();
    let rows: Vec<Value> = body["LawSearch"]["law"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| names.contains(&row["법령명한글"].as_str().unwrap()))
        .cloned()
        .collect();
    body["LawSearch"]["totalCnt"] = json!(rows.len().to_string());
    body["LawSearch"]["law"] = json!(rows);
    body.to_string()
}

/// 표본 전체와 하위 법령 이름 검색 두 번(시행령, 시행규칙 순서).
fn income_tax_client() -> LawClient<FakeTransport> {
    client(vec![
        income_tax().to_string(),
        search_of(&[DECREE]),
        search_of(&[RULE]),
    ])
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

fn labels(articles: &[DelegatedArticle]) -> Vec<&str> {
    articles.iter().map(|a| a.label.as_str()).collect()
}

fn entry<'a>(
    delegation: &'a LawDelegation,
    label: &str,
) -> &'a taxsift_ingest_core::law::DelegatingArticle {
    delegation
        .articles
        .iter()
        .find(|a| a.article.label == label)
        .unwrap_or_else(|| panic!("{label} 없음"))
}

// ---------- 요청 ----------

#[test]
fn delegation_requests_delegation_comparison_by_law_id_then_searches_each_sub_law_name_once() {
    let client = income_tax_client();

    client.delegation("001565", None, false).unwrap();

    let sent = requests(client.transport());
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[0].url, format!("{BASE}/DRF/lawService.do"));
    assert_eq!(param(&sent[0], "target"), Some("thdCmp"));
    assert_eq!(param(&sent[0], "knd"), Some("2"));
    assert_eq!(param(&sent[0], "ID"), Some("001565"));
    assert_eq!(param(&sent[0], "MST"), None);
    for (request, name) in sent[1..].iter().zip([DECREE, RULE]) {
        assert_eq!(request.url, format!("{BASE}/DRF/lawSearch.do"));
        assert_eq!(param(request, "target"), Some("law"));
        assert_eq!(param(request, "query"), Some(name));
        assert_eq!(param(request, "display"), Some("100"));
    }
    for request in &sent {
        assert_eq!(param(request, "type"), Some("JSON"));
        assert_eq!(param(request, "OC"), Some(OC));
        assert!(!request.url.contains(OC), "{}", request.url);
        assert!(!format!("{request:?}").contains(OC));
    }
}

// ---------- 결과 ----------

#[test]
fn delegation_of_article_20_links_decree_38_and_rule_15_4_with_resolved_law_ids() {
    // 소득세법 제20조 → 소득세법 시행령 제38조 → 소득세법 시행규칙 제15조의4(law-interface.md 15절).
    let client = income_tax_client();

    let delegation = client.delegation("001565", Some("제20조"), false).unwrap();

    let law = &delegation.law;
    assert_eq!(law.law_id, "001565");
    assert_eq!(law.law_serial_no, "280405");
    assert_eq!(law.name, "소득세법");
    assert_eq!(law.promulgation_date.raw, "20251223");
    assert_eq!(law.promulgation_no, "21221");
    assert_eq!(law.effective_date.raw, "20260101");
    assert_eq!(law.revision_type.as_deref(), Some("일부개정"));
    assert!(delegation.available);
    assert_eq!(delegation.articles.len(), 1);
    let article = &delegation.articles[0];
    assert_eq!(article.article.number, 20);
    assert_eq!(article.article.branch, None);
    assert_eq!(article.article.label, "제20조");
    assert_eq!(article.article.jo, "002000");
    assert_eq!(article.decrees.len(), 1);
    let decree = &article.decrees[0];
    assert_eq!(
        decree.article,
        DelegatedArticle {
            law_id: Some("003956".to_string()),
            law_name: DECREE.to_string(),
            number: 38,
            branch: None,
            label: "제38조".to_string(),
            jo: "003800".to_string(),
        }
    );
    assert_eq!(
        decree.rules,
        [DelegatedArticle {
            law_id: Some("007507".to_string()),
            law_name: RULE.to_string(),
            number: 15,
            branch: Some(4),
            label: "제15조의4".to_string(),
            jo: "001504".to_string(),
        }]
    );
    assert!(article.direct_rules.is_empty());
}

#[test]
fn delegation_without_article_keeps_every_law_article_once_in_source_order() {
    let client = income_tax_client();

    let delegation = client.delegation("001565", None, false).unwrap();

    let order: Vec<&str> = delegation
        .articles
        .iter()
        .map(|a| a.article.label.as_str())
        .collect();
    assert_eq!(
        order,
        [
            "제1조",
            "제1조의2",
            "제2조",
            "제2조의2",
            "제2조의3",
            "제12조",
            "제20조",
            "제20조의2",
            "제20조의3",
        ]
    );
    // 위임한 조문이 없는 조문도 빈 목록으로 낸다(삭제된 제20조의2).
    let deleted = entry(&delegation, "제20조의2");
    assert!(deleted.decrees.is_empty() && deleted.direct_rules.is_empty());
}

#[test]
fn delegation_merges_a_decree_row_with_an_empty_law_name_into_the_previous_decree() {
    // 제20조의3 → 시행령 제40조의2 → 시행규칙 제100조, 제16조의2. 둘째 행의 시행령 법령명이 빈 문자열이다.
    let client = income_tax_client();

    let delegation = client.delegation("001565", Some("20의3"), false).unwrap();

    let article = &delegation.articles[0];
    let decrees: Vec<&str> = article
        .decrees
        .iter()
        .map(|d| d.article.label.as_str())
        .collect();
    assert_eq!(decrees, ["제40조", "제40조의2", "제40조의3", "제40조의4"]);
    assert_eq!(labels(&article.decrees[1].rules), ["제100조", "제16조의2"]);
    assert_eq!(article.decrees[1].article.law_name, DECREE);
    assert_eq!(article.decrees[1].article.law_id.as_deref(), Some("003956"));
    assert_eq!(labels(&article.decrees[3].rules), ["제100조"]);
    assert!(article.decrees[0].rules.is_empty());
}

#[test]
fn delegation_keeps_a_rule_without_a_decree_as_a_direct_rule() {
    let client = income_tax_client();

    let delegation = client.delegation("001565", Some("제12조"), false).unwrap();

    let article = &delegation.articles[0];
    assert_eq!(labels(&article.direct_rules), ["제10조의2"]);
    assert_eq!(article.direct_rules[0].law_id.as_deref(), Some("007507"));
    assert_eq!(article.decrees.len(), 19);
    let decree_12 = article
        .decrees
        .iter()
        .find(|d| d.article.label == "제12조")
        .unwrap();
    assert_eq!(
        labels(&decree_12.rules),
        ["제6조의5", "제7조", "제6조의4", "제6조의3"]
    );
}

#[test]
fn delegation_serializes_only_contract_fields_without_headings_titles_or_links() {
    let client = income_tax_client();

    let delegation = client.delegation("001565", Some("제20조"), false).unwrap();

    let value = serde_json::to_value(&delegation).unwrap();
    let keys = |v: &Value| {
        let mut keys: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
        keys.sort_unstable();
        keys
    };
    assert_eq!(keys(&value), ["articles", "available", "law"]);
    assert_eq!(
        keys(&value["law"]),
        [
            "effective_date",
            "law_id",
            "law_serial_no",
            "name",
            "promulgation_date",
            "promulgation_no",
            "revision_type",
        ]
    );
    let article = &value["articles"][0];
    assert_eq!(
        keys(article),
        ["admin_rules", "article", "decrees", "direct_rules"]
    );
    assert_eq!(
        keys(&article["article"]),
        ["branch", "jo", "label", "number"]
    );
    assert_eq!(keys(&article["decrees"][0]), ["article", "rules"]);
    assert_eq!(
        keys(&article["decrees"][0]["article"]),
        ["branch", "jo", "label", "law_id", "law_name", "number"]
    );
    let text = value.to_string();
    assert!(!text.contains("DRF") && !text.contains("제2관"), "{text}");
}

// ---------- 하위 법령ID ----------

#[test]
fn sub_law_id_is_null_unless_exactly_one_current_law_has_the_same_name() {
    let empty = law_sample("search-law-empty");
    let two = {
        let one: Value = serde_json::from_str(&search_of(&[DECREE])).unwrap();
        let row = one["LawSearch"]["law"][0].clone();
        let mut other = row.clone();
        other["법령ID"] = json!("999998");
        json!({"LawSearch": {"totalCnt": "2", "page": "1", "law": [row, other]}}).to_string()
    };
    // 이름이 같은 행은 1건이지만 원천 건수가 받은 행보다 많다(다음 쪽에 같은 이름이 있을 수 있다).
    let truncated = {
        let mut one: Value = serde_json::from_str(&search_of(&[DECREE])).unwrap();
        one["LawSearch"]["totalCnt"] = json!("101");
        one.to_string()
    };
    // 부분 일치만 있는 경우("소득세법"으로 "소득세법 시행령"을 찾지 않는다).
    let partial = search_of(&["소득세법"]);
    for decree_search in [empty, two, truncated, partial] {
        let client = client(vec![
            income_tax().to_string(),
            decree_search.clone(),
            search_of(&[RULE]),
        ]);
        let delegation = client.delegation("001565", Some("제20조"), false).unwrap();
        let decree = &delegation.articles[0].decrees[0];
        assert_eq!(decree.article.law_id, None, "{decree_search}");
        assert_eq!(decree.article.law_name, DECREE);
        assert_eq!(decree.rules[0].law_id.as_deref(), Some("007507"));
    }
}

#[test]
fn sub_law_search_failure_fails_the_whole_command() {
    let auth =
        json!({"result": "사용자 정보 검증에 실패하였습니다.", "msg": "IP 확인"}).to_string();
    let client = client(vec![income_tax().to_string(), auth]);

    let error = client
        .delegation("001565", Some("제20조"), false)
        .unwrap_err();

    assert!(matches!(error, Error::SourceAuth { .. }), "{error:?}");
}

#[test]
fn delegation_without_any_sub_article_sends_no_search() {
    let client = client(vec![income_tax().to_string()]);

    let delegation = client
        .delegation("001565", Some("제20조의2"), false)
        .unwrap();

    assert!(delegation.articles[0].decrees.is_empty());
    assert_eq!(requests(client.transport()).len(), 1);
}

// ---------- 없음과 입력 ----------

#[test]
fn delegation_of_an_article_missing_from_the_table_is_not_found_article_without_searches() {
    let client = client(vec![income_tax().to_string()]);

    let error = client
        .delegation("001565", Some("9999"), false)
        .unwrap_err();

    assert!(
        matches!(
            &error,
            Error::NotFound { target: NotFoundTarget::Article { law_id, article } }
                if law_id == "001565" && article == "제9999조"
        ),
        "{error:?}"
    );
    assert_eq!(requests(client.transport()).len(), 1);
}

#[test]
fn delegation_of_a_decree_law_id_is_invalid_argument_because_another_statute_comes_back() {
    // 소득세법 시행령의 법령ID를 넣으면 법인세법의 비교가 온다(law-interface.md 15절).
    let client = client(vec![law_sample("thdcmp-003956-knd2")]);

    let error = client.delegation("003956", None, false).unwrap_err();

    assert!(
        matches!(&error, Error::InvalidArgument { argument, value, .. }
            if *argument == "--law-id" && value == "003956"),
        "{error:?}"
    );
    assert_eq!(requests(client.transport()).len(), 1);
}

#[test]
fn delegation_without_a_comparison_is_unavailable_with_no_articles() {
    // 대한민국헌법: 삼단비교존재여부 N, 기본정보만 온다.
    for article in [None, Some("제1조")] {
        let client = client(vec![law_sample("thdcmp-001444-knd2")]);

        let delegation = client.delegation("001444", article, false).unwrap();

        assert!(!delegation.available);
        assert!(delegation.articles.is_empty());
        assert_eq!(delegation.law.name, "대한민국헌법");
        assert_eq!(requests(client.transport()).len(), 1);
    }
}

/// 소득세법 시행본 목록에서 첫 행만 남긴 쪽(`display=1` 응답).
fn one_version_of_001565() -> String {
    let mut body: Value = serde_json::from_str(&law_sample("versions-eflaw-lid-001565")).unwrap();
    let first = body["LawSearch"]["law"][0].clone();
    body["LawSearch"]["law"] = json!([first]);
    body.to_string()
}

#[test]
fn empty_body_of_a_missing_law_id_is_not_found_law_after_checking_the_version_list() {
    // 없는 법령ID의 실측 응답은 HTTP 200, application/json, 본문 0바이트다.
    let client = client(vec![
        String::new(),
        law_sample("versions-eflaw-lid-missing"),
    ]);

    let error = client.delegation("999999", None, false).unwrap_err();

    assert!(
        matches!(
            &error,
            Error::NotFound { target: NotFoundTarget::Law { law_id } } if law_id == "999999"
        ),
        "{error:?}"
    );
    let sent = requests(client.transport());
    assert_eq!(sent.len(), 2);
    assert_eq!(param(&sent[1], "target"), Some("eflaw"));
    assert_eq!(param(&sent[1], "LID"), Some("999999"));
    assert_eq!(param(&sent[1], "display"), Some("1"));
}

#[test]
fn empty_body_of_an_existing_law_is_unexpected_structure() {
    let client = client(vec![String::new(), one_version_of_001565()]);

    assert_unexpected_structure(client.delegation("001565", None, false).unwrap_err());
}

#[test]
fn invalid_law_id_or_article_is_rejected_without_a_request() {
    for (law_id, article, argument) in [
        ("1565", None, "--law-id"),
        ("001565", Some("20-1"), "--article"),
        ("001565", Some("제0조"), "--article"),
    ] {
        let client = client(vec![]);
        let error = client.delegation(law_id, article, false).unwrap_err();
        assert!(
            matches!(&error, Error::InvalidArgument { argument: a, .. } if *a == argument),
            "{law_id} {article:?}: {error:?}"
        );
        assert!(requests(client.transport()).is_empty());
    }
}

// ---------- 형식 검사 ----------

fn assert_rejected_after_one_request(body: Value) {
    let client = client(vec![
        body.to_string(),
        search_of(&[DECREE]),
        search_of(&[RULE]),
    ]);
    let error = client.delegation("001565", None, false).unwrap_err();
    assert_unexpected_structure(error);
    assert_eq!(requests(client.transport()).len(), 1);
}

#[test]
fn basic_info_of_another_law_or_with_a_malformed_identifier_is_unexpected_structure() {
    let edits: [(&str, Value); 6] = [
        ("법령ID", json!("001563")),
        ("법령일련번호", json!("28040X")),
        ("공포일자", json!("2025-12-23")),
        ("공포번호", json!("")),
        ("시행일자", json!("20261301")),
        ("삼단비교존재여부", json!("Q")),
    ];
    for (key, value) in edits {
        let mut body = income_tax();
        basic_mut(&mut body)[key] = value;
        assert_rejected_after_one_request(body);
    }
}

#[test]
fn comparison_marked_available_without_rows_is_unexpected_structure() {
    let mut missing = income_tax();
    missing["LspttnThdCmpLawXService"]
        .as_object_mut()
        .unwrap()
        .remove("위임조문삼단비교");
    assert_rejected_after_one_request(missing);

    // 빈 배열이면 조문 지정 조회도 not_found(article)가 아니라 구조 오류다.
    let mut empty = income_tax();
    rows_mut(&mut empty).clear();
    assert_rejected_after_one_request(empty.clone());
    let client = client(vec![empty.to_string()]);
    assert_unexpected_structure(
        client
            .delegation("001565", Some("제20조"), false)
            .unwrap_err(),
    );
}

#[test]
fn sub_law_search_row_with_a_malformed_law_id_is_unexpected_structure() {
    let mut decree: Value = serde_json::from_str(&search_of(&[DECREE])).unwrap();
    decree["LawSearch"]["law"][0]["법령ID"] = json!("3956");
    let client = client(vec![
        income_tax().to_string(),
        decree.to_string(),
        search_of(&[RULE]),
    ]);

    assert_unexpected_structure(
        client
            .delegation("001565", Some("제20조"), false)
            .unwrap_err(),
    );
}

#[test]
fn rows_of_one_law_article_split_by_another_article_are_unexpected_structure() {
    let mut body = income_tax();
    let rows = rows_mut(&mut body);
    let first = rows[0].clone();
    rows.push(first);
    assert_rejected_after_one_request(body);
}

#[test]
fn decree_continuation_that_does_not_follow_the_same_decree_is_unexpected_structure() {
    // 표본 첫 행(제1조, 하위 조문 없음) 뒤에 법령명이 빈 시행령 조문 행이 온다.
    let mut body = income_tax();
    rows_mut(&mut body)[1]["시행령조문"] =
        json!({"조제목": "", "조가지번호": "00", "법령명": "", "조내용": "", "조번호": "0003"});
    assert_rejected_after_one_request(body);

    // 같은 법률 조문이지만 앞 행의 시행령 조문 번호와 다르다(제20조의3의 제40조의2 다음 행).
    let mut body = income_tax();
    let rows = rows_mut(&mut body);
    let index = rows
        .iter()
        .position(|row| row["시행령조문"]["법령명"] == json!(""))
        .unwrap();
    rows[index]["시행령조문"]["조번호"] = json!("0041");
    assert_rejected_after_one_request(body);
}

#[test]
fn rule_without_a_law_name_or_malformed_article_numbers_are_unexpected_structure() {
    let index = |body: &Value, key: &str| {
        body["LspttnThdCmpLawXService"]["위임조문삼단비교"]["법률조문"]
            .as_array()
            .unwrap()
            .iter()
            .position(|row| row.get(key).is_some())
            .unwrap()
    };
    let mut cases = Vec::new();
    let mut body = income_tax();
    let i = index(&body, "시행규칙조문");
    rows_mut(&mut body)[i]["시행규칙조문"]["법령명"] = json!("");
    cases.push(body);
    let mut body = income_tax();
    rows_mut(&mut body)[0]["조번호"] = json!("1");
    cases.push(body);
    let mut body = income_tax();
    rows_mut(&mut body)[0]["조번호"] = json!("0000");
    cases.push(body);
    let mut body = income_tax();
    rows_mut(&mut body)[0]["조가지번호"] = json!("0");
    cases.push(body);
    let mut body = income_tax();
    let i = index(&body, "시행령조문");
    rows_mut(&mut body)[i]["시행령조문"]["조번호"] = json!("38");
    cases.push(body);
    let mut body = income_tax();
    let i = index(&body, "시행령조문");
    rows_mut(&mut body)[i]["시행령조문"] = json!("소득세법 시행령");
    cases.push(body);
    for body in cases {
        assert_rejected_after_one_request(body);
    }
}

#[test]
fn non_json_body_is_still_not_json() {
    let client = client_with(vec![Ok(response(
        200,
        Some("text/html;charset=UTF-8"),
        "<html>미신청된 목록/본문에 대한 접근입니다</html>",
    ))]);

    let error = client.delegation("001565", None, false).unwrap_err();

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

// ---------- 인증키 ----------

#[test]
fn oc_echoed_in_a_returned_value_is_rejected_not_returned() {
    let mut name = income_tax();
    for key in ["법령명", "기준법령명"] {
        basic_mut(&mut name)[key] = json!(format!("소득세법 {OC}"));
    }
    let mut sub = income_tax();
    let rows = rows_mut(&mut sub);
    let index = rows
        .iter()
        .position(|row| row["조번호"] == json!("0020") && row.get("시행규칙조문").is_some())
        .unwrap();
    rows[index]["시행규칙조문"]["법령명"] = json!(format!("{RULE} {OC}"));
    for body in [name, sub] {
        let client = client(vec![
            body.to_string(),
            search_of(&[DECREE]),
            search_of(&[RULE]),
        ]);
        assert_unexpected_structure(
            client
                .delegation("001565", Some("제20조"), false)
                .unwrap_err(),
        );
    }
}

// ---------- 위임 행정규칙(`--include admin-rules`, #106) ----------

fn knd1_fixture() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/law/thdcmp-knd1-admrules.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn knd1_rows_mut(body: &mut Value) -> &mut Vec<Value> {
    body["ThdCmpLawXService"]["인용조문삼단비교"]["법률조문"]
        .as_array_mut()
        .unwrap()
}

/// 제12조 행(규칙 배열)의 자리.
fn knd1_row_12(body: &mut Value) -> &mut Value {
    knd1_rows_mut(body)
        .iter_mut()
        .find(|row| row["조번호"] == json!("0012") && row.get("위임행정규칙목록").is_some())
        .unwrap()
}

/// 위임조문 표본 → 인용조문 → 시행령 이름 검색 → 시행규칙 이름 검색 순서의 응답.
fn admin_rules_client(knd1: Value) -> LawClient<FakeTransport> {
    client(vec![
        income_tax().to_string(),
        knd1.to_string(),
        search_of(&[DECREE]),
        search_of(&[RULE]),
    ])
}

fn rule_names(delegation: &LawDelegation, label: &str) -> Vec<String> {
    entry(delegation, label)
        .admin_rules
        .as_ref()
        .unwrap()
        .iter()
        .map(|rule| format!("{} {}", rule.name, rule.label))
        .collect()
}

#[test]
fn include_admin_rules_requests_the_citation_comparison_once_after_the_delegation_comparison() {
    let client = admin_rules_client(knd1_fixture());

    client.delegation("001565", None, true).unwrap();

    let sent = requests(client.transport());
    assert_eq!(sent.len(), 4);
    for (request, knd) in sent[..2].iter().zip(["2", "1"]) {
        assert_eq!(request.url, format!("{BASE}/DRF/lawService.do"));
        assert_eq!(param(request, "target"), Some("thdCmp"));
        assert_eq!(param(request, "knd"), Some(knd));
        assert_eq!(param(request, "ID"), Some("001565"));
        assert_eq!(param(request, "type"), Some("JSON"));
    }
    assert!(
        sent[2..]
            .iter()
            .all(|r| r.url == format!("{BASE}/DRF/lawSearch.do"))
    );
}

#[test]
fn without_include_no_citation_request_is_sent_and_admin_rules_are_none() {
    let client = income_tax_client();

    let delegation = client.delegation("001565", None, false).unwrap();

    assert_eq!(requests(client.transport()).len(), 3);
    assert!(delegation.articles.iter().all(|a| a.admin_rules.is_none()));
    let json = serde_json::to_value(&delegation).unwrap();
    assert_eq!(json["articles"][0]["admin_rules"], Value::Null);
}

#[test]
fn admin_rules_parse_array_and_object_forms_and_dedupe_in_first_seen_order() {
    let client = admin_rules_client(knd1_fixture());

    let delegation = client.delegation("001565", None, true).unwrap();

    let long_name = "소득세법시행령 제16조제1항제2호의 국외근로자의 비과세급여의 범위 및 금액";
    assert_eq!(
        rule_names(&delegation, "제12조"),
        [
            "한국표준산업분류 제9조의5".to_string(),
            "제8차 한국표준직업분류 제12조".to_string(),
            format!("{long_name} 제16조"),
            "소득세법시행령 제16조제1항제2호의 재외공관 행정직원과 유사한 업무를 수행하는 사람의 범위에 관한 고시 제16조".to_string(),
            "국민연금 재평가율 및 연금액 조정 제40조".to_string(),
            "가상 고시 제13조".to_string(),
        ]
    );
    // 객체 하나로 온 규칙.
    assert_eq!(
        rule_names(&delegation, "제20조의3"),
        ["간편장부 고시 제208조"]
    );
    // 규칙이 없는 조문은 빈 배열이다(None이 아니다).
    assert_eq!(rule_names(&delegation, "제2조"), Vec::<String>::new());
    assert_eq!(rule_names(&delegation, "제1조의2"), Vec::<String>::new());
    let rule = &entry(&delegation, "제12조").admin_rules.as_ref().unwrap()[0];
    assert_eq!((rule.number, rule.branch), (9, Some(5)));
    let rule = &entry(&delegation, "제20조의3")
        .admin_rules
        .as_ref()
        .unwrap()[0];
    assert_eq!((rule.number, rule.branch), (208, None));
}

#[test]
fn admin_rules_serialize_only_name_number_branch_and_label() {
    let client = admin_rules_client(knd1_fixture());

    let delegation = client
        .delegation("001565", Some("제20조의3"), true)
        .unwrap();

    let json = serde_json::to_value(&delegation).unwrap();
    assert_eq!(
        json["articles"][0]["admin_rules"],
        json!([{"name": "간편장부 고시", "number": 208, "branch": null, "label": "제208조"}])
    );
}

#[test]
fn unavailable_comparison_skips_the_citation_request_even_with_include() {
    let client = client(vec![law_sample("thdcmp-001444-knd2")]);

    let delegation = client.delegation("001444", None, true).unwrap();

    assert!(!delegation.available);
    assert!(delegation.articles.is_empty());
    assert_eq!(requests(client.transport()).len(), 1);
}

#[test]
fn include_with_an_article_returns_only_that_article_with_its_rules() {
    let client = client(vec![
        income_tax().to_string(),
        knd1_fixture().to_string(),
        search_of(&[DECREE]),
        search_of(&[RULE]),
    ]);

    let delegation = client.delegation("001565", Some("제12조"), true).unwrap();

    assert_eq!(delegation.articles.len(), 1);
    assert_eq!(rule_names(&delegation, "제12조").len(), 6);
    assert_eq!(requests(client.transport()).len(), 4);
}

#[test]
fn rules_of_other_articles_do_not_fail_an_article_filtered_request() {
    let mut knd1 = knd1_fixture();
    knd1_rows_mut(&mut knd1).push(json!({
        "조제목": "제99조(기준시가의 산정)", "조가지번호": "00", "조번호": "0099",
        "위임행정규칙목록": {"위임행정규칙": {
            "위임행정규칙조번호": "0099", "위임행정규칙명": "건물기준시가", "위임행정규칙조가지번호": "00"
        }}
    }));
    let client = admin_rules_client(knd1);

    let delegation = client.delegation("001565", Some("제12조"), true).unwrap();

    assert_eq!(delegation.articles.len(), 1);
}

#[test]
fn an_article_missing_from_the_table_is_still_not_found_with_include() {
    let client = client(vec![income_tax().to_string(), knd1_fixture().to_string()]);

    let error = client
        .delegation("001565", Some("제3조"), true)
        .unwrap_err();

    assert!(matches!(
        error,
        Error::NotFound {
            target: NotFoundTarget::Article { .. }
        }
    ));
}

fn assert_admin_rules_rejected(knd1: Value) {
    let client = admin_rules_client(knd1);
    let error = client.delegation("001565", None, true).unwrap_err();
    assert_unexpected_structure(error);
    // 하위 법령 이름 검색 전에 끝난다.
    assert_eq!(requests(client.transport()).len(), 2);
}

#[test]
fn malformed_admin_rule_values_are_unexpected_structure() {
    let edits: [(&str, Value); 8] = [
        ("위임행정규칙명", json!("")),
        ("위임행정규칙명", json!(null)),
        ("위임행정규칙조번호", json!("0000")),
        ("위임행정규칙조번호", json!("12")),
        ("위임행정규칙조번호", json!("12AB")),
        ("위임행정규칙조가지번호", json!("5")),
        ("위임행정규칙조가지번호", json!("")),
        ("위임행정규칙조가지번호", json!(5)),
    ];
    for (key, value) in edits {
        let mut knd1 = knd1_fixture();
        knd1_row_12(&mut knd1)["위임행정규칙목록"]["위임행정규칙"][1][key] = value.clone();
        assert_admin_rules_rejected(knd1);
        // 객체 하나로 온 규칙도 같다.
        let mut object = knd1_fixture();
        let row = knd1_rows_mut(&mut object)
            .iter_mut()
            .find(|row| row["조번호"] == json!("0020"))
            .unwrap();
        row["위임행정규칙목록"]["위임행정규칙"][key] = value;
        assert_admin_rules_rejected(object);
    }
}

#[test]
fn malformed_citation_rows_are_unexpected_structure() {
    let mut bad_number = knd1_fixture();
    knd1_rows_mut(&mut bad_number)[1]["조번호"] = json!("12");
    assert_admin_rules_rejected(bad_number);

    let mut bad_branch = knd1_fixture();
    knd1_rows_mut(&mut bad_branch)[1]["조가지번호"] = json!("X0");
    assert_admin_rules_rejected(bad_branch);

    let mut not_list = knd1_fixture();
    knd1_row_12(&mut not_list)["위임행정규칙목록"]["위임행정규칙"] = json!("한국표준산업분류");
    assert_admin_rules_rejected(not_list);

    let mut no_rows = knd1_fixture();
    no_rows["ThdCmpLawXService"]
        .as_object_mut()
        .unwrap()
        .remove("인용조문삼단비교");
    assert_admin_rules_rejected(no_rows);

    // knd=2 최상위 키는 받지 않는다.
    let knd1 = knd1_fixture();
    let renamed = json!({"LspttnThdCmpLawXService": knd1["ThdCmpLawXService"].clone()});
    assert_admin_rules_rejected(renamed);
}

#[test]
fn citation_basic_info_of_another_law_or_without_a_comparison_is_unexpected_structure() {
    for (key, value) in [
        ("법령ID", json!("001563")),
        ("삼단비교존재여부", json!("N")),
        ("삼단비교존재여부", json!("Q")),
    ] {
        let mut knd1 = knd1_fixture();
        knd1["ThdCmpLawXService"]["기본정보"][key] = value;
        assert_admin_rules_rejected(knd1);
    }
}

#[test]
fn an_article_with_admin_rules_that_the_delegation_comparison_lacks_is_unexpected_structure() {
    let mut knd1 = knd1_fixture();
    knd1_rows_mut(&mut knd1).push(json!({
        "조제목": "제99조(기준시가의 산정)", "조가지번호": "00", "조번호": "0099",
        "위임행정규칙목록": {"위임행정규칙": {
            "위임행정규칙조번호": "0099", "위임행정규칙명": "건물기준시가", "위임행정규칙조가지번호": "00"
        }}
    }));
    assert_admin_rules_rejected(knd1);
}

#[test]
fn citation_request_failure_fails_the_whole_command() {
    let client = client_with(vec![
        json_ok(&income_tax().to_string()),
        Ok(response(500, Some("text/html"), "error")),
    ]);

    let error = client.delegation("001565", None, true).unwrap_err();

    assert!(matches!(
        error,
        Error::SourceFormat {
            reason: FormatReason::HttpStatus,
            ..
        }
    ));
    assert_eq!(requests(client.transport()).len(), 2);
}

#[test]
fn oc_echoed_in_an_admin_rule_name_is_rejected_not_returned() {
    let mut knd1 = knd1_fixture();
    knd1_row_12(&mut knd1)["위임행정규칙목록"]["위임행정규칙"][0]["위임행정규칙명"] =
        json!(format!("고시 {OC}"));
    let client = admin_rules_client(knd1);

    assert_unexpected_structure(client.delegation("001565", None, true).unwrap_err());
}

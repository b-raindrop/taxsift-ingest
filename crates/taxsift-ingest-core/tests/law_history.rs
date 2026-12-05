//! `law history`(#92): 조문 하나의 변경 이력(`lawService.do?target=lsJoHstInf`).
//! 명세: cli-spec.md 8절 `law history`, output-contract.md 7절 `law_article_history`.

mod support;

use serde_json::{Value, json};
use support::{FakeTransport, response, sample};
use taxsift_ingest_core::config::{LawOc, resolve_law_oc};
use taxsift_ingest_core::http::{Request, TransportError};
use taxsift_ingest_core::law::LawClient;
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

fn history_sample(name: &str) -> String {
    sample(&format!("law-samples/{name}.response.json"))
}

fn history_body(name: &str) -> Value {
    serde_json::from_str(&history_sample(name)).unwrap()
}

fn history_rows(name: &str) -> Vec<Value> {
    history_body(name)["LawService"]["law"]
        .as_array()
        .unwrap()
        .clone()
}

/// 국세기본법(`001586`) 이력 응답 한 쪽.
fn history_page(total: usize, rows: &[Value]) -> String {
    json!({"LawService": {
        "법령ID": "001586",
        "법령명한글": "국세기본법",
        "target": "lsJoHstInf",
        "totalCnt": total.to_string(),
        "law": rows,
    }})
    .to_string()
}

fn history_client(pages: Vec<String>) -> LawClient<FakeTransport> {
    client(FakeTransport::new(
        pages.iter().map(|p| json_ok(p)).collect(),
    ))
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

// ---------- 요청과 항목 ----------

#[test]
fn history_requests_article_history_by_law_id_and_jo_with_oc_only_as_query() {
    let client = history_client(vec![history_sample("jo-history-001586-002602")]);

    client.history("001586", "제26조의2").unwrap();

    let sent = requests(client.transport());
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].url, format!("{BASE}/DRF/lawService.do"));
    assert_eq!(param(&sent[0], "target"), Some("lsJoHstInf"));
    assert_eq!(param(&sent[0], "ID"), Some("001586"));
    assert_eq!(param(&sent[0], "JO"), Some("002602"));
    assert_eq!(param(&sent[0], "display"), Some("100"));
    assert_eq!(param(&sent[0], "page"), Some("1"));
    assert_eq!(param(&sent[0], "type"), Some("JSON"));
    assert_eq!(param(&sent[0], "OC"), Some(OC));
    assert!(!sent[0].url.contains(OC), "{}", sent[0].url);
    assert!(!format!("{:?}", sent[0]).contains(OC));
}

#[test]
fn history_maps_law_article_and_the_first_change_of_the_sample() {
    // 국세기본법 제26조의2: 50행, 가장 이른 변경은 1985-01-01 시행 본조신설(law-interface.md 14절).
    let client = history_client(vec![history_sample("jo-history-001586-002602")]);

    let history = client.history("001586", "제26조의2").unwrap();

    assert_eq!(history.law.law_id, "001586");
    assert_eq!(history.law.name, "국세기본법");
    assert_eq!(history.article.number, 26);
    assert_eq!(history.article.branch, Some(2));
    assert_eq!(history.article.label, "제26조의2");
    assert_eq!(history.article.jo, "002602");
    assert_eq!(history.total, 50);
    assert_eq!(history.items.len(), 50);
    let first = &history.items[0];
    assert_eq!(first.effective_date.raw, "19850101");
    assert_eq!(first.effective_date.value.as_deref(), Some("1985-01-01"));
    assert_eq!(first.law_serial_no, "58378");
    assert_eq!(first.change_reason.as_deref(), Some("본조신설"));
    assert_eq!(first.promulgation_date.raw, "19840807");
    assert_eq!(first.promulgation_no, "03746");
    assert_eq!(first.revision_type.as_deref(), Some("일부개정"));
    assert_eq!(
        first.law_effective_date.as_ref().map(|d| d.raw.as_str()),
        Some("19850101")
    );
    assert_eq!(first.law_kind.as_deref(), Some("법률"));
    let ministry = first.ministry.as_ref().unwrap();
    assert_eq!(ministry.code, "1053000");
    assert_eq!(ministry.name.as_deref(), Some("재정경제부"));
}

#[test]
fn history_item_serializes_only_contract_fields_without_the_article_link() {
    // 조문링크는 키가 들어갈 수 있는 값이라 어떤 필드에도 넣지 않는다(output-contract.md 7절).
    let client = history_client(vec![history_sample("jo-history-001586-002602")]);

    let history = client.history("001586", "제26조의2").unwrap();

    let value = serde_json::to_value(&history).unwrap();
    let mut top: Vec<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    top.sort_unstable();
    assert_eq!(top, ["article", "items", "law", "total"]);
    let mut item: Vec<&str> = value["items"][0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    item.sort_unstable();
    assert_eq!(
        item,
        [
            "change_reason",
            "effective_date",
            "law_effective_date",
            "law_kind",
            "law_serial_no",
            "ministry",
            "promulgation_date",
            "promulgation_no",
            "revision_type",
        ]
    );
    assert!(!value.to_string().contains("DRF"), "{value}");
}

// ---------- 순서 ----------

#[test]
fn history_items_are_sorted_by_change_date_then_promulgation_date_and_number() {
    // 원천 순서는 조문변경일 순서가 아니다(4행 19940101 다음에 5행 19931231). 기대 순서는 표본 50행을
    // 조문변경일, 공포일자, 공포번호로 손으로 정렬한 것이다(cli-spec.md 8절).
    let client = history_client(vec![history_sample("jo-history-001586-002602")]);

    let history = client.history("001586", "제26조의2").unwrap();

    let got: Vec<(&str, &str)> = history
        .items
        .iter()
        .map(|i| (i.effective_date.raw.as_str(), i.law_serial_no.as_str()))
        .collect();
    let expected = [
        ("19850101", "58378"),
        ("19900101", "58371"),
        ("19910101", "58373"),
        ("19931231", "58365"),
        ("19940101", "58364"),
        ("19940701", "58375"),
        ("19950101", "58374"),
        ("19961230", "58368"),
        ("19970101", "58369"),
        ("19970701", "58368"),
        ("19980101", "58360"),
        ("19980301", "58374"),
        ("19980301", "58360"),
        ("19990101", "58370"),
        ("20000101", "58367"),
        ("20000101", "58366"),
        ("20000701", "58367"),
        ("20000701", "58366"),
        ("20001229", "58362"),
        ("20040101", "2052"),
        ("20050105", "66481"),
        ("20070101", "76549"),
        ("20080101", "82383"),
        ("20090101", "90462"),
        ("20090206", "91629"),
        ("20100101", "98313"),
        ("20110803", "112864"),
        ("20120101", "90453"),
        ("20120101", "120462"),
        ("20120701", "120462"),
        ("20130101", "131384"),
        ("20130701", "141082"),
        ("20150101", "165306"),
        ("20170101", "188347"),
        ("20180101", "188347"),
        ("20180101", "199736"),
        ("20190101", "98313"),
        ("20190101", "199736"),
        ("20190101", "206291"),
        ("20200101", "206291"),
        ("20200101", "212999"),
        ("20210101", "224309"),
        ("20210101", "224313"),
        ("20210101", "224819"),
        ("20220101", "91419"),
        ("20220101", "238033"),
        ("20230101", "247433"),
        ("20240101", "257977"),
        ("20250101", "247433"),
        ("20250101", "267577"),
    ];
    assert_eq!(got, expected);
}

#[test]
fn history_compares_promulgation_numbers_as_numbers() {
    // 같은 날 같은 공포일자면 공포번호로 정렬한다. 문자열로 비교하면 "10000"이 "9999"보다 앞선다.
    let rows = history_rows("jo-history-001586-002602");
    let mut later = rows[42].clone();
    later["법령정보"]["공포번호"] = json!("10000");
    later["법령정보"]["법령일련번호"] = json!("900002");
    let mut earlier = rows[42].clone();
    earlier["법령정보"]["공포번호"] = json!("9999");
    earlier["법령정보"]["법령일련번호"] = json!("900001");
    let client = history_client(vec![history_page(2, &[later, earlier])]);

    let history = client.history("001586", "제26조의2").unwrap();

    let serials: Vec<&str> = history
        .items
        .iter()
        .map(|i| i.law_serial_no.as_str())
        .collect();
    assert_eq!(serials, ["900001", "900002"]);
}

#[test]
fn history_keeps_source_order_when_all_three_sort_keys_are_equal() {
    let rows = history_rows("jo-history-001586-002602");
    let mut first = rows[42].clone();
    first["법령정보"]["법령일련번호"] = json!("900009");
    let mut second = rows[42].clone();
    second["법령정보"]["법령일련번호"] = json!("900001");
    let client = history_client(vec![history_page(2, &[first, second])]);

    let history = client.history("001586", "제26조의2").unwrap();

    let serials: Vec<&str> = history
        .items
        .iter()
        .map(|i| i.law_serial_no.as_str())
        .collect();
    assert_eq!(serials, ["900009", "900001"]);
}

#[test]
fn history_keeps_a_scheduled_change_and_the_name_given_by_the_source() {
    // 개별소비세법 제20조: 26행, 시행예정 시행본(91416, 20280101) 행이 원천 순서 18번째다.
    // 최상위 법령명한글은 지금 이름이 아닌 `특별소비세법`이다(law-interface.md 14절 "명세(#92)").
    let client = history_client(vec![history_sample("jo-history-001570-002000")]);

    let history = client.history("001570", "제20조").unwrap();

    assert_eq!(history.law.law_id, "001570");
    assert_eq!(history.law.name, "특별소비세법");
    assert_eq!(history.total, 26);
    let last = history.items.last().unwrap();
    assert_eq!(last.effective_date.raw, "20280101");
    assert_eq!(last.law_serial_no, "91416");
    assert_eq!(last.promulgation_no, "09346");
}

// ---------- 쪽 넘김 ----------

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

/// `n`개의 서로 다른 제26조의2 행(법령일련번호만 다르다).
fn distinct_rows(n: usize) -> Vec<Value> {
    let row = history_rows("jo-history-001586-002602")[42].clone();
    (0..n)
        .map(|i| {
            let mut r = row.clone();
            r["법령정보"]["법령일련번호"] = json!(format!("{}", 100_000 + i));
            r
        })
        .collect()
}

#[test]
fn history_pages_through_until_the_total_is_seen() {
    let rows = history_rows("jo-history-001586-002602");
    let client = history_client(vec![
        history_page(50, &rows[..30]),
        history_page(50, &rows[30..]),
    ]);

    let history = client.history("001586", "제26조의2").unwrap();

    assert_eq!(history.total, 50);
    assert_eq!(history.items.len(), 50);
    let sent = requests(client.transport());
    assert_eq!(sent.len(), 2);
    assert_eq!(param(&sent[1], "page"), Some("2"));
    assert_eq!(param(&sent[1], "JO"), Some("002602"));
}

#[test]
fn history_page_repeating_the_previous_rows_is_unexpected_structure() {
    let rows = distinct_rows(5);
    let client = history_client(vec![
        history_page(5, &rows[..3]),
        history_page(5, &rows[..3]),
    ]);

    assert_unexpected_structure(client.history("001586", "제26조의2").unwrap_err());
}

#[test]
fn history_more_rows_than_the_total_is_unexpected_structure() {
    let client = history_client(vec![history_page(3, &distinct_rows(5))]);

    assert_unexpected_structure(client.history("001586", "제26조의2").unwrap_err());
}

#[test]
fn history_page_with_more_rows_than_requested_is_unexpected_structure() {
    let client = history_client(vec![history_page(150, &distinct_rows(101))]);

    assert_unexpected_structure(client.history("001586", "제26조의2").unwrap_err());
}

#[test]
fn history_total_changing_between_pages_is_unexpected_structure() {
    let rows = distinct_rows(5);
    for later_total in [4, 6, 0] {
        let client = history_client(vec![
            history_page(5, &rows[..3]),
            history_page(later_total, &rows[3..]),
        ]);
        let error = client.history("001586", "제26조의2").unwrap_err();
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
fn history_empty_page_before_the_total_is_unexpected_structure() {
    // 마지막 쪽 뒤의 실측 응답(`jo-history-001586-002602-d10-p6`)처럼 행도 법령ID도 없는 쪽이다.
    let rows = distinct_rows(5);
    let client = history_client(vec![
        history_page(5, &rows[..3]),
        history_sample("jo-history-001586-002602-d10-p6"),
    ]);

    assert_unexpected_structure(client.history("001586", "제26조의2").unwrap_err());
}

#[test]
fn history_identical_rows_counted_in_the_total_is_unexpected_structure() {
    // 완전히 같은 행은 한 항목으로 센다. 원천이 두 번 셌다면 건수를 채우지 못해 실패한다.
    let row = distinct_rows(1).remove(0);
    let client = history_client(vec![
        history_page(2, &[row.clone(), row]),
        history_page(2, &[]),
    ]);

    assert_unexpected_structure(client.history("001586", "제26조의2").unwrap_err());
    assert_eq!(requests(client.transport()).len(), 2);
}

#[test]
fn history_total_over_twenty_pages_fails_on_the_first_page() {
    let client = history_client(vec![history_page(2001, &distinct_rows(100))]);

    assert_unexpected_structure(client.history("001586", "제26조의2").unwrap_err());
    assert_eq!(requests(client.transport()).len(), 1);
}

#[test]
fn history_stops_after_twenty_pages_without_reaching_the_total() {
    // 쪽마다 99행만 오면 20쪽(1,980행)으로 2,000건을 채우지 못한다. 21쪽은 요청하지 않는다.
    let rows = distinct_rows(1980);
    let pages = rows
        .chunks(99)
        .map(|chunk| history_page(2000, chunk))
        .collect();
    let client = history_client(pages);

    assert_unexpected_structure(client.history("001586", "제26조의2").unwrap_err());
    assert_eq!(requests(client.transport()).len(), 20);
}

// ---------- 행 검사 ----------

/// 표본 50행 가운데 `index`행만 `edit`으로 바꾼 응답.
fn edited_sample(index: usize, edit: impl FnOnce(&mut Value)) -> String {
    let mut body = history_body("jo-history-001586-002602");
    edit(&mut body["LawService"]["law"][index]);
    body.to_string()
}

#[test]
fn history_row_of_another_article_is_unexpected_structure() {
    let body = edited_sample(7, |row| row["조문정보"]["조문번호"] = json!("002600"));
    let client = history_client(vec![body]);

    assert_unexpected_structure(client.history("001586", "제26조의2").unwrap_err());
}

#[test]
fn history_response_of_another_law_is_unexpected_structure() {
    let mut body = history_body("jo-history-001586-002602");
    body["LawService"]["법령ID"] = json!("001561");
    let client = history_client(vec![body.to_string()]);

    assert_unexpected_structure(client.history("001586", "제26조의2").unwrap_err());
}

#[test]
fn history_rows_without_the_top_level_law_id_are_unexpected_structure() {
    let mut body = history_body("jo-history-001586-002602");
    body["LawService"].as_object_mut().unwrap().remove("법령ID");
    let client = history_client(vec![body.to_string()]);

    assert_unexpected_structure(client.history("001586", "제26조의2").unwrap_err());
}

#[test]
fn history_later_page_with_a_row_of_another_article_is_unexpected_structure() {
    let rows = distinct_rows(5);
    let mut later = rows.clone();
    later[4]["조문정보"]["조문번호"] = json!("002700");
    let client = history_client(vec![
        history_page(5, &rows[..3]),
        history_page(5, &later[3..]),
    ]);

    assert_unexpected_structure(client.history("001586", "제26조의2").unwrap_err());
}

#[test]
fn history_row_with_a_missing_or_malformed_identifying_field_is_unexpected_structure() {
    // 시행본을 가리키고 개정 사건을 잇는 네 값이다(cli-spec.md 8절).
    let cases: [(&str, &str, Option<&str>); 9] = [
        ("법령정보", "법령일련번호", None),
        ("법령정보", "법령일련번호", Some("58378A")),
        ("조문정보", "조문변경일", None),
        ("조문정보", "조문변경일", Some("1985-01-01")),
        ("조문정보", "조문변경일", Some("19851301")),
        ("법령정보", "공포일자", None),
        ("법령정보", "공포일자", Some("1984087")),
        ("법령정보", "공포번호", None),
        ("법령정보", "공포번호", Some("제3746호")),
    ];
    for (group, key, value) in cases {
        let body = edited_sample(0, |row| match value {
            Some(v) => row[group][key] = json!(v),
            None => {
                row[group].as_object_mut().unwrap().remove(key);
            }
        });
        let client = history_client(vec![body]);
        let error = client.history("001586", "제26조의2").unwrap_err();
        assert!(
            matches!(
                error,
                Error::SourceFormat {
                    reason: FormatReason::UnexpectedStructure,
                    ..
                }
            ),
            "{group}.{key} = {value:?}: {error:?}"
        );
    }
}

// ---------- 없는 법령·조문 ----------

/// 국세기본법 시행본 목록의 첫 행만 남긴 쪽(`display=1` 응답). `totalCnt`는 표본 그대로 108이다.
fn one_version_of_001586() -> String {
    let mut body: Value = serde_json::from_str(&sample(
        "law-samples/versions-eflaw-lid-001586-p1.response.json",
    ))
    .unwrap();
    let first = body["LawSearch"]["law"][0].clone();
    body["LawSearch"]["law"] = json!([first]);
    body.to_string()
}

#[test]
fn history_of_a_missing_law_id_is_not_found_law_after_checking_the_version_list() {
    // 없는 법령ID와 없는 조문의 이력 응답은 같다. 시행본 목록이 0건이면 법령이 없다(cli-spec.md 8절).
    let client = history_client(vec![
        history_sample("jo-history-missing-law"),
        sample("law-samples/versions-eflaw-lid-missing.response.json"),
    ]);

    let error = client.history("999999", "제1조").unwrap_err();

    assert!(
        matches!(
            &error,
            Error::NotFound { target: NotFoundTarget::Law { law_id } } if law_id == "999999"
        ),
        "{error:?}"
    );
    let sent = requests(client.transport());
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].url, format!("{BASE}/DRF/lawSearch.do"));
    assert_eq!(param(&sent[1], "target"), Some("eflaw"));
    assert_eq!(param(&sent[1], "LID"), Some("999999"));
    assert_eq!(param(&sent[1], "nw"), Some("1,2,3"));
    assert_eq!(param(&sent[1], "display"), Some("1"));
    assert_eq!(param(&sent[1], "OC"), Some(OC));
}

#[test]
fn history_of_a_missing_article_of_an_existing_law_is_not_found_article() {
    let client = history_client(vec![
        history_sample("jo-history-missing-jo"),
        one_version_of_001586(),
    ]);

    let error = client.history("001586", "9999").unwrap_err();

    assert!(
        matches!(
            &error,
            Error::NotFound { target: NotFoundTarget::Article { law_id, article } }
                if law_id == "001586" && article == "제9999조"
        ),
        "{error:?}"
    );
    assert_eq!(requests(client.transport()).len(), 2);
}

#[test]
fn history_version_check_returning_another_law_is_unexpected_structure() {
    let client = history_client(vec![
        history_sample("jo-history-missing-jo"),
        one_version_of_001586(),
    ]);

    assert_unexpected_structure(client.history("001570", "제20조").unwrap_err());
}

#[test]
fn history_zero_total_with_rows_is_unexpected_structure_without_a_version_check() {
    // totalCnt보다 많은 행이다. 빈 이력으로 보고 없는 대상을 찾으면 안 된다.
    let client = history_client(vec![history_page(0, &distinct_rows(2))]);

    assert_unexpected_structure(client.history("001586", "제26조의2").unwrap_err());
    assert_eq!(requests(client.transport()).len(), 1);
}

#[test]
fn history_version_check_whose_count_contradicts_its_rows_is_unexpected_structure() {
    // display=1로 받은 시행본 목록: 건수는 있는데 행이 없거나, 건수가 0인데 행이 있거나, 행이 둘 이상이다.
    let one: Value = serde_json::from_str(&one_version_of_001586()).unwrap();
    let row = one["LawSearch"]["law"][0].clone();
    let cases = [
        json!({"LawSearch": {"totalCnt": "108", "page": "1", "law": []}}),
        json!({"LawSearch": {"totalCnt": "0", "page": "1", "law": [row.clone()]}}),
        json!({"LawSearch": {"totalCnt": "108", "page": "1", "law": [row.clone(), row]}}),
    ];
    for check in cases {
        let client = history_client(vec![
            history_sample("jo-history-missing-jo"),
            check.to_string(),
        ]);
        let error = client.history("001586", "제9999조").unwrap_err();
        assert!(
            matches!(
                error,
                Error::SourceFormat {
                    reason: FormatReason::UnexpectedStructure,
                    ..
                }
            ),
            "{check}: {error:?}"
        );
    }
}

// ---------- 인자와 인증키 ----------

#[test]
fn history_invalid_law_id_or_article_is_rejected_without_a_request() {
    for (law_id, article, argument) in [
        ("1586", "제26조의2", "--law-id"),
        ("001586", "26-2", "--article"),
        ("001586", "제0조", "--article"),
    ] {
        let client = history_client(vec![]);
        let error = client.history(law_id, article).unwrap_err();
        assert!(
            matches!(&error, Error::InvalidArgument { argument: a, .. } if *a == argument),
            "{law_id} {article}: {error:?}"
        );
        assert!(requests(client.transport()).is_empty());
    }
}

#[test]
fn history_oc_echoed_in_a_returned_value_is_rejected_not_returned() {
    let reason = edited_sample(3, |row| {
        row["조문정보"]["변경사유"] = json!(format!("조문변경 {OC}"))
    });
    let mut name = history_body("jo-history-001586-002602");
    name["LawService"]["법령명한글"] = json!(format!("국세기본법 {OC}"));
    for body in [reason, name.to_string()] {
        let client = history_client(vec![body]);
        assert_unexpected_structure(client.history("001586", "제26조의2").unwrap_err());
    }
}

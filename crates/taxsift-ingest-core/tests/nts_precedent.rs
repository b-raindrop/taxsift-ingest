//! 결정례·판례(심사청구 07, 심판청구 08, 판례 09) 상세와 문서번호 후보(#12).
//! 표본은 2026-11-21 13:19 KST에 실측한 응답이다(source-interface.md 11절).

mod support;

use serde_json::{Value, json};
use support::{FakeTransport, assert_matches_schema_def, sample};
use taxsift_ingest_core::Error;
use taxsift_ingest_core::model::{CodeName, FullTextStatus};
use taxsift_ingest_core::nts::{
    BASE_URL, ConclusionStatus, Document, Group, NtsClient, RelatedPage, decision_type_name,
    instance_name,
};

fn get(file: &str, id: &str, max_chars: usize) -> Document {
    NtsClient::new(
        FakeTransport::json(&sample(&format!("source-samples/{file}"))),
        BASE_URL,
    )
    .get_by_id(id, max_chars, 0, RelatedPage::default())
    .unwrap()
}

fn code_name(code: &str, name: Option<&str>) -> Option<CodeName> {
    Some(CodeName {
        code: code.to_string(),
        name: name.map(str::to_string),
    })
}

#[test]
fn review_decision_keeps_its_notice_sentence_decision_type_and_long_body() {
    let doc = get("detail-review.response.json", "200000000000024078", 20_000);

    assert_eq!(doc.group, Some(Group::Precedent));
    assert_eq!(doc.document_number, "심사-양도-2025-0010");
    // 심사청구는 결정 요지 대신 안내 문장만 준다. 실제 내용은 본문에 있다.
    assert_eq!(doc.conclusion.status, ConclusionStatus::NoticeOnly);
    assert_eq!(
        doc.conclusion.text.as_deref(),
        Some("결정내용은 붙임과 같습니다.")
    );
    assert_eq!(doc.decision_type_code.as_deref(), Some("05"));
    assert_eq!(doc.decision_type_name, Some("기각"));
    assert_eq!(doc.instance, code_name("ZZ", Some("해당없음")));
    assert_eq!(doc.producing_org, code_name("01", Some("국세청")));
    // 긴 본문은 잘렸다고 표시하고 이어 읽을 위치를 준다.
    assert_eq!(doc.full_text.status, FullTextStatus::Provided);
    assert!(doc.full_text.truncated);
    assert_eq!(doc.full_text.next_offset, Some(20_000));
    assert!(doc.full_text.total_chars.unwrap() > 20_000);
    // 표본은 관련 문서를 앞 25건만 남겼다(원본 1,826건). 20건만 넣고 잘렸다고 표시한다.
    assert_eq!(doc.related_documents.total, 25);
    assert!(doc.related_documents.truncated);
    assert_eq!(doc.related_documents.items.len(), 20);
    assert_eq!(
        doc.related_documents.items[0].instance,
        code_name("ZZ", Some("해당없음"))
    );
}

#[test]
fn tribunal_decision_has_its_ruling_text_and_the_tribunal_as_producer() {
    let doc = get(
        "detail-tribunal.response.json",
        "200000000000023931",
        20_000,
    );

    assert_eq!(doc.document_number, "조심-2026-서-2119");
    assert_eq!(doc.conclusion.status, ConclusionStatus::Provided);
    assert_eq!(doc.conclusion.text.as_deref(), Some("심판청구를 기각한다."));
    assert_eq!(doc.decision_type_name, Some("기각"));
    assert_eq!(doc.producing_org, code_name("04", Some("조세심판원")));
    assert_eq!(doc.instance, code_name("ZZ", Some("해당없음")));
}

#[test]
fn court_judgment_keeps_instance_and_outcome_and_names_the_court_code() {
    let doc = get("detail-court.response.json", "200000000000024304", 20_000);

    assert_eq!(doc.document_number, "서울행정법원-2025-구합-55962");
    assert_eq!(doc.conclusion.status, ConclusionStatus::NoticeOnly);
    assert_eq!(doc.decision_type_code.as_deref(), Some("10"));
    assert_eq!(doc.decision_type_name, Some("국승"));
    assert_eq!(doc.instance, code_name("05", Some("1심")));
    // 생산기관 코드 51은 출처기관 코드표(공통코드 19425)의 지방법원이다.
    assert_eq!(doc.producing_org, code_name("51", Some("지방법원")));
    assert_eq!(
        doc.related_documents.items[0].instance,
        code_name("05", Some("1심"))
    );
    assert_eq!(doc.full_text.status, FullTextStatus::Provided);
}

#[test]
fn precedent_documents_match_the_document_schema() {
    for (file, id) in [
        ("detail-review.response.json", "200000000000024078"),
        ("detail-tribunal.response.json", "200000000000023931"),
        ("detail-court.response.json", "200000000000024304"),
    ] {
        let doc = get(file, id, 2_000);
        assert_matches_schema_def(&serde_json::to_value(&doc).unwrap(), "document");
    }
}

/// 원천 공통코드표(19374 심급구분, 19375 결정구분)의 모든 코드가 같은 이름으로 나온다.
#[test]
fn code_names_follow_the_source_code_tables() {
    for (file, lookup) in [
        (
            "codes-19374.response.json",
            instance_name as fn(&str) -> Option<&'static str>,
        ),
        ("codes-19375.response.json", decision_type_name),
    ] {
        let table: Value =
            serde_json::from_str(&sample(&format!("source-samples/{file}"))).unwrap();
        let rows = table["data"]["ACMCMA001MR01"]["cmCodeDVOList"]
            .as_array()
            .unwrap();
        assert!(rows.len() > 5, "{file}");
        for row in rows {
            let code = row["cdVval"].as_str().unwrap();
            assert_eq!(lookup(code), row["cdVvalKrnNm"].as_str(), "{file}: {code}");
        }
        assert_eq!(lookup("XX"), None, "{file}");
    }
}

#[test]
fn candidates_with_the_same_case_number_carry_date_and_producer_to_tell_them_apart() {
    let number = "서울행정법원-2025-구합-55962";
    let mut search: Value =
        serde_json::from_str(&sample("source-samples/search-court.response.json")).unwrap();
    search["data"]["ASIPDI002PR01"]["body"][1]["dcm"]["NTST_DCM_DSCM_CNTN"] = json!(number);
    let error = NtsClient::new(FakeTransport::json(&search.to_string()), BASE_URL)
        .get_by_number(Group::Precedent, number, 2_000, 0, RelatedPage::default())
        .unwrap_err();

    let Error::Ambiguous { candidates, .. } = error else {
        panic!("{error:?}");
    };
    assert_eq!(candidates.len(), 2);
    assert_eq!(candidates[0].id, "200000000000024304");
    assert_eq!(
        candidates[0].produced_date.value.as_deref(),
        Some("2026-10-14")
    );
    assert_eq!(
        candidates[0].producing_org,
        code_name("51", Some("지방법원"))
    );
    assert_eq!(candidates[1].id, "200000000000024142");
    assert_eq!(
        candidates[1].produced_date.value.as_deref(),
        Some("2026-10-01")
    );
    for candidate in &candidates {
        assert_matches_schema_def(&serde_json::to_value(candidate).unwrap(), "candidate");
    }
}

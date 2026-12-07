//! 출력 계약: docs/architecture/output-examples/*.json 이 output.schema.json 을 만족하는지 검증한다.

use std::fs;
use std::path::PathBuf;

use serde_json::{Value, json};

fn docs_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/architecture")
}

fn load(path: &PathBuf) -> Value {
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn example(name: &str) -> Value {
    load(&docs_dir().join("output-examples").join(name))
}

/// 루트 스키마는 `kind`별 `oneOf`라서, 위반하면 오류 위치가 루트 하나로 뭉친다.
/// 진단용으로 `kind`가 가리키는 `$defs` 분기에도 따로 검증해 실제 필드 경로를 얻는다.
fn branch_for_kind(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "search_result" => "search_result",
        "document" => "document_result",
        "law_search_result" => "law_search_result",
        "law_document" => "law_document_result",
        "law_article" => "law_article_result",
        "law_version_list" => "law_version_list_result",
        "law_article_history" => "law_article_history_result",
        "law_delegation" => "law_delegation_result",
        "capabilities" => "capabilities",
        "cache_result" => "cache_result",
        "case_search_result" => "case_search_result",
        "case_document" => "case_document_result",
        "bill_search_result" => "bill_search_result",
        "bill_document" => "bill_document_result",
        "admin_rule_search_result" => "admin_rule_search_result",
        "admin_rule_document" => "admin_rule_document_result",
        "error" => "error_result",
        _ => return None,
    })
}

fn errors_against(schema: &Value, instance: &Value) -> Vec<String> {
    jsonschema::draft202012::new(schema)
        .expect("스키마가 유효해야 한다")
        .iter_errors(instance)
        .map(|e| format!("{}: {e}", e.instance_path()))
        .collect()
}

/// 스키마 위반 목록 (`<인스턴스 경로>: <메시지>`). 비어 있으면 통과.
/// 루트 스키마 판정이 기준이고, 분기 검증은 위치를 알려 주는 진단이다.
fn violations(instance: &Value) -> Vec<String> {
    let schema = load(&docs_dir().join("schemas/output.schema.json"));
    let root = errors_against(&schema, instance);
    if root.is_empty() {
        return root;
    }
    let Some(branch) = instance["kind"].as_str().and_then(branch_for_kind) else {
        return root;
    };
    let mut branch_schema = schema.clone();
    let object = branch_schema.as_object_mut().unwrap();
    object.remove("oneOf");
    object.insert("$ref".into(), json!(format!("#/$defs/{branch}")));
    let detailed = errors_against(&branch_schema, instance);
    if detailed.is_empty() { root } else { detailed }
}

#[test]
fn schema_rejects_example_missing_required_field() {
    let mut doc = example("search-empty.json");
    doc.as_object_mut()
        .unwrap()
        .remove("pagination")
        .expect("pagination 이 있어야 한다");

    assert!(
        !violations(&doc).is_empty(),
        "pagination 없는 문서가 통과했다"
    );
}

#[test]
fn schema_rejects_unknown_error_details_key() {
    let original = example("error-network.json");
    assert!(
        violations(&original).is_empty(),
        "원본 예시가 먼저 통과해야 한다"
    );
    let mut doc = original;
    doc["error"]["details"]["extra"] = json!(1);

    let errors = violations(&doc);
    assert!(
        errors.iter().any(|e| e.starts_with("/error/details")),
        "error.details.extra 가 /error/details 위반으로 잡히지 않았다: {errors:?}"
    );
}

#[test]
fn all_output_examples_match_schema() {
    let mut files: Vec<PathBuf> = fs::read_dir(docs_dir().join("output-examples"))
        .expect("output-examples 디렉터리를 읽을 수 있어야 한다")
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "예제 파일이 하나도 없다");

    let failures: Vec<String> = files
        .iter()
        .filter_map(|p| {
            let errs = violations(&load(p));
            (!errs.is_empty()).then(|| {
                format!(
                    "{}:\n  {}",
                    p.file_name().unwrap().to_string_lossy(),
                    errs.join("\n  ")
                )
            })
        })
        .collect();

    assert!(
        failures.is_empty(),
        "스키마 위반 예제:\n{}",
        failures.join("\n")
    );
}

/// 필터를 모두 쓴 검색 문서. 예시의 `request`만 바꾼다.
fn filtered_search() -> Value {
    let mut doc = example("search-inquiry.json");
    doc["request"]["sort"] = json!("registered-asc");
    doc["request"]["from"] = json!("2025-01-01");
    doc["request"]["exclude"] = json!(["증여", "양도"]);
    doc["request"]["tax"] = json!(["양도소득세", "상속증여세"]);
    doc["request"]["date_field"] = json!("registered");
    doc
}

#[test]
fn schema_accepts_a_search_request_with_every_filter() {
    let errors = violations(&filtered_search());
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn schema_accepts_every_sort_value_and_both_date_fields() {
    for sort in [
        "produced-desc",
        "produced-asc",
        "registered-desc",
        "registered-asc",
    ] {
        let mut doc = filtered_search();
        doc["request"]["sort"] = json!(sort);
        assert!(violations(&doc).is_empty(), "{sort}");
    }
    for field in ["produced", "registered"] {
        let mut doc = filtered_search();
        doc["request"]["date_field"] = json!(field);
        assert!(violations(&doc).is_empty(), "{field}");
    }
}

#[test]
fn schema_rejects_invalid_search_request_filters() {
    let long_word = "가".repeat(51);
    let eleven: Vec<String> = (0..11).map(|i| format!("제외{i}")).collect();
    let cases = [
        ("sort", json!("relevance")),
        ("date_field", json!("created")),
        ("tax", json!(["income"])),
        ("tax", json!(["양도소득세", "양도소득세"])),
        ("tax", json!("양도소득세")),
        ("exclude", json!([""])),
        ("exclude", json!([long_word])),
        ("exclude", json!(eleven)),
        ("exclude", json!(["증여", "증여"])),
        ("exclude", json!("증여")),
    ];
    for (field, value) in cases {
        let mut doc = filtered_search();
        doc["request"][field] = value.clone();
        let errors = violations(&doc);
        assert!(!errors.is_empty(), "{field}={value}가 통과했다");
    }
}

#[test]
fn schema_requires_the_new_search_request_fields() {
    for field in ["exclude", "tax", "date_field"] {
        let mut doc = filtered_search();
        doc["request"].as_object_mut().unwrap().remove(field);
        assert!(!violations(&doc).is_empty(), "{field} 없이 통과했다");
    }
}

#[test]
fn every_example_declares_schema_version_one_point_fifteen() {
    for entry in fs::read_dir(docs_dir().join("output-examples")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|x| x == "json") {
            assert_eq!(load(&path)["schema_version"], "1.15", "{}", path.display());
        }
    }
}

/// 1.0 계약의 검색 출력(main 311b3f7의 `search-inquiry.json`과 같은 내용).
fn search_output_1_0() -> Value {
    let mut doc = example("search-inquiry.json");
    doc["schema_version"] = json!("1.0");
    let request = doc["request"].as_object_mut().unwrap();
    for field in ["exclude", "tax", "date_field"] {
        request.remove(field);
    }
    doc
}

#[test]
fn schema_accepts_a_one_point_zero_search_output_without_the_new_fields() {
    let errors = violations(&search_output_1_0());
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn schema_rejects_a_one_point_one_search_output_missing_any_new_field() {
    for field in ["exclude", "tax", "date_field"] {
        let mut doc = search_output_1_0();
        doc["schema_version"] = json!("1.1");
        let mut with_two = doc.clone();
        for other in ["exclude", "tax", "date_field"] {
            with_two["request"][other] = match other {
                "date_field" => json!("produced"),
                _ => json!([]),
            };
        }
        with_two["request"].as_object_mut().unwrap().remove(field);
        assert!(
            !violations(&with_two).is_empty(),
            "{field} 없는 1.1이 통과했다"
        );
    }
    let mut none = search_output_1_0();
    none["schema_version"] = json!("1.1");
    assert!(!violations(&none).is_empty());
}

#[test]
fn schema_still_validates_new_field_values_in_a_one_point_zero_labelled_document() {
    let mut doc = search_output_1_0();
    doc["request"]["tax"] = json!(["income"]);
    assert!(!violations(&doc).is_empty());
}

// ---------- 1.2: diagnostics, cache_result, budget_exceeded ----------

fn diagnostics(cache: &str) -> Value {
    json!({"requests": 1, "retries": 0, "cache": cache, "elapsed_ms": 12})
}

#[test]
fn schema_accepts_diagnostics_on_success_and_error_documents() {
    for name in [
        "search-inquiry.json",
        "document-inquiry-truncated.json",
        "law-search.json",
        "law-document-truncated.json",
        "law-article.json",
        "capabilities.json",
        "error-network.json",
        "error-not-found.json",
    ] {
        let mut doc = example(name);
        doc["diagnostics"] = diagnostics("miss");
        let errors = violations(&doc);
        assert!(errors.is_empty(), "{name}: {errors:?}");
    }
}

#[test]
fn schema_accepts_every_cache_state() {
    for cache in ["hit", "miss", "partial", "bypass", "unavailable", "none"] {
        let mut doc = example("search-inquiry.json");
        doc["diagnostics"] = diagnostics(cache);
        assert!(violations(&doc).is_empty(), "{cache}");
    }
}

#[test]
fn schema_rejects_malformed_diagnostics() {
    let cases = [
        ("cache", json!("stale")),
        ("requests", json!(-1)),
        ("retries", json!("1")),
        ("elapsed_ms", json!(1.5)),
    ];
    for (field, value) in cases {
        let mut doc = example("search-inquiry.json");
        doc["diagnostics"] = diagnostics("miss");
        doc["diagnostics"][field] = value.clone();
        assert!(!violations(&doc).is_empty(), "{field}={value}가 통과했다");
    }
    for field in ["requests", "retries", "cache", "elapsed_ms"] {
        let mut doc = example("search-inquiry.json");
        doc["diagnostics"] = diagnostics("miss");
        doc["diagnostics"].as_object_mut().unwrap().remove(field);
        assert!(!violations(&doc).is_empty(), "{field} 없이 통과했다");
    }
    let mut doc = example("search-inquiry.json");
    doc["diagnostics"] = diagnostics("miss");
    doc["diagnostics"]["extra"] = json!(1);
    assert!(!violations(&doc).is_empty(), "알 수 없는 키가 통과했다");
}

#[test]
fn the_examples_show_diagnostics_on_a_success_and_an_error_document() {
    for name in [
        "search-inquiry.json",
        "error-network.json",
        "cache-clear.json",
        "capabilities.json",
    ] {
        assert!(
            example(name).get("diagnostics").is_some(),
            "{name}에 diagnostics가 없다"
        );
    }
}

#[test]
fn schema_accepts_the_cache_clear_example_and_pins_its_fields() {
    let doc = example("cache-clear.json");
    assert_eq!(doc["kind"], "cache_result");
    assert_eq!(doc["action"], "clear");
    assert!(violations(&doc).is_empty(), "{:?}", violations(&doc));

    let mut unresolved = doc.clone();
    unresolved["path"] = Value::Null;
    unresolved["removed"] = json!(false);
    assert!(violations(&unresolved).is_empty());

    for (field, value) in [
        ("action", json!("purge")),
        ("removed", json!("yes")),
        ("path", json!(5)),
        ("extra", json!(1)),
    ] {
        let mut bad = doc.clone();
        bad[field] = value.clone();
        assert!(!violations(&bad).is_empty(), "{field}={value}가 통과했다");
    }
    for field in ["action", "path", "removed"] {
        let mut bad = doc.clone();
        bad.as_object_mut().unwrap().remove(field);
        assert!(!violations(&bad).is_empty(), "{field} 없이 통과했다");
    }
}

#[test]
fn schema_accepts_budget_exceeded_as_a_network_reason_and_rejects_unknown_ones() {
    let mut doc = example("error-network.json");
    doc["error"]["details"]["reason"] = json!("budget_exceeded");
    assert!(violations(&doc).is_empty(), "{:?}", violations(&doc));
    for reason in ["timeout", "connect", "tls"] {
        doc["error"]["details"]["reason"] = json!(reason);
        assert!(violations(&doc).is_empty(), "{reason}");
    }
    doc["error"]["details"]["reason"] = json!("retry_exhausted");
    assert!(!violations(&doc).is_empty());
}

#[test]
fn schema_requires_the_cache_dir_config_from_one_point_two_on() {
    let doc = example("capabilities.json");
    assert!(
        doc["config"]["cache_dir"].is_object(),
        "예시에 cache_dir가 있어야 한다"
    );
    assert!(violations(&doc).is_empty(), "{:?}", violations(&doc));
    let mut without = doc.clone();
    without["config"]
        .as_object_mut()
        .unwrap()
        .remove("cache_dir");
    assert!(
        !violations(&without).is_empty(),
        "1.2에서 cache_dir 없이 통과했다"
    );
    for old in ["1.0", "1.1"] {
        let mut legacy = without.clone();
        legacy["schema_version"] = json!(old);
        assert!(
            violations(&legacy).is_empty(),
            "{old}: {:?}",
            violations(&legacy)
        );
    }
}

#[test]
fn schema_rejects_a_malformed_cache_dir_config() {
    let mut doc = example("capabilities.json");
    doc["config"]["cache_dir"]["extra"] = json!(1);
    assert!(!violations(&doc).is_empty());
    let mut doc = example("capabilities.json");
    doc["config"]["cache_dir"]["env"] = json!("TAXSIFT_INGEST_CACHE_DIR");
    assert!(!violations(&doc).is_empty());
}

#[test]
fn schema_still_accepts_one_point_zero_and_one_point_one_documents_without_diagnostics() {
    for name in [
        "search-inquiry.json",
        "search-empty.json",
        "document-inquiry-truncated.json",
        "law-search.json",
        "law-article.json",
        "error-network.json",
        "error-source-format.json",
    ] {
        for version in ["1.0", "1.1"] {
            let mut doc = example(name);
            doc.as_object_mut().unwrap().remove("diagnostics");
            doc["schema_version"] = json!(version);
            if doc["kind"] == "search_result" && version == "1.0" {
                let request = doc["request"].as_object_mut().unwrap();
                for field in ["exclude", "tax", "date_field"] {
                    request.remove(field);
                }
            }
            let errors = violations(&doc);
            assert!(errors.is_empty(), "{name} {version}: {errors:?}");
        }
    }
}

// ---------- 1.4: 관련 문서 쪽(related_offset, related_limit) ----------

const RELATED_PAGE_FIELDS: [(&str, &str); 5] = [
    ("/request", "related_offset"),
    ("/request", "related_limit"),
    ("/document/related_documents", "offset"),
    ("/document/related_documents", "returned"),
    ("/document/related_documents", "next_offset"),
];

fn without(doc: &Value, parent: &str, field: &str) -> Value {
    let mut doc = doc.clone();
    doc.pointer_mut(parent)
        .and_then(Value::as_object_mut)
        .unwrap()
        .remove(field);
    doc
}

#[test]
fn schema_requires_the_related_page_fields_from_one_point_four_on() {
    for name in [
        "document-inquiry-truncated.json",
        "document-full-text-not-provided.json",
    ] {
        let doc = example(name);
        assert!(
            violations(&doc).is_empty(),
            "{name}: {:?}",
            violations(&doc)
        );
        for (parent, field) in RELATED_PAGE_FIELDS {
            let missing = without(&doc, parent, field);
            assert!(
                !violations(&missing).is_empty(),
                "{name}: 1.4에서 {field} 없이 통과했다"
            );
            for old in ["1.0", "1.1", "1.2", "1.3"] {
                let mut legacy = missing.clone();
                legacy["schema_version"] = json!(old);
                if old != "1.3" {
                    let document = legacy["document"].as_object_mut().unwrap();
                    document.remove("decision_type_name");
                    document.remove("instance");
                }
                let errors = violations(&legacy);
                assert!(errors.is_empty(), "{name} {old} {field}: {errors:?}");
            }
        }
    }
}

#[test]
fn schema_ties_related_next_offset_to_truncated_and_caps_the_page_at_a_thousand() {
    let doc = example("document-inquiry-truncated.json");
    let mut truncated_without_next = doc.clone();
    truncated_without_next["document"]["related_documents"]["truncated"] = json!(true);
    truncated_without_next["document"]["related_documents"]["next_offset"] = Value::Null;
    assert!(!violations(&truncated_without_next).is_empty());

    let mut too_large = doc.clone();
    too_large["request"]["related_limit"] = json!(1001);
    assert!(!violations(&too_large).is_empty());
}

// ---------- 1.5: law_version_list ----------

#[test]
fn schema_requires_total_items_and_attribution_in_a_law_version_list() {
    let doc = example("law-versions.json");
    assert!(violations(&doc).is_empty(), "{:?}", violations(&doc));
    for field in ["total", "items", "attribution", "request"] {
        let mut missing = doc.clone();
        missing.as_object_mut().unwrap().remove(field);
        assert!(!violations(&missing).is_empty(), "{field} 없이 통과했다");
    }
    let mut empty = doc.clone();
    empty["items"] = json!([]);
    empty["total"] = json!(0);
    assert!(
        !violations(&empty).is_empty(),
        "빈 목록은 not_found라 출력하지 않는다"
    );
    let mut bad_id = doc.clone();
    bad_id["request"]["law_id"] = json!("14989");
    assert!(!violations(&bad_id).is_empty());
}

// ---------- 1.6: law get --include ----------

#[test]
fn schema_requires_include_and_the_three_parts_in_a_law_document_from_one_point_six_on() {
    for name in ["law-document-truncated.json", "law-document-extras.json"] {
        let doc = example(name);
        assert!(
            violations(&doc).is_empty(),
            "{name}: {:?}",
            violations(&doc)
        );
        let missing = [
            without(&doc, "/request", "include"),
            without(&doc, "", "supplementary_provisions"),
            without(&doc, "", "amendment_text"),
            without(&doc, "", "revision_reason"),
        ];
        for doc in missing {
            assert!(
                !violations(&doc).is_empty(),
                "{name}: 1.6에서 필드가 빠졌는데 통과했다"
            );
        }
        // 1.0~1.5 출력에는 include와 세 필드가 모두 없다.
        let mut legacy = without(&doc, "/request", "include");
        for field in [
            "supplementary_provisions",
            "amendment_text",
            "revision_reason",
        ] {
            legacy.as_object_mut().unwrap().remove(field);
        }
        for old in ["1.0", "1.1", "1.2", "1.3", "1.4", "1.5"] {
            legacy["schema_version"] = json!(old);
            let errors = violations(&legacy);
            assert!(errors.is_empty(), "{name} {old}: {errors:?}");
        }
    }
}

#[test]
fn schema_ties_each_part_to_include_and_checks_its_shape() {
    let doc = example("law-document-extras.json");
    let cases = [
        ("/request/include", json!(["appendix"])),
        (
            "/request/include",
            json!(["amendment-text", "amendment-text"]),
        ),
        (
            "/request/include",
            json!(["supplementary-provisions", "revision-reason"]),
        ),
        ("/revision_reason", Value::Null),
        ("/supplementary_provisions/status", json!("notice_only")),
        ("/supplementary_provisions/items", json!([])),
        ("/supplementary_provisions/items/0/key", json!("")),
        (
            "/supplementary_provisions/items/0/promulgation_no",
            json!(5193),
        ),
        (
            "/supplementary_provisions/items/0/promulgation_date",
            json!("1996-12-30"),
        ),
        ("/amendment_text/text", Value::Null),
        ("/amendment_text/text", json!("")),
        (
            "/revision_reason",
            json!({"status": "not_provided", "text": "이유"}),
        ),
        ("/revision_reason", json!("이유")),
    ];
    for (pointer, value) in cases {
        let mut bad = doc.clone();
        *bad.pointer_mut(pointer).unwrap() = value.clone();
        assert!(!violations(&bad).is_empty(), "{pointer}={value}가 통과했다");
    }
    let mut not_provided = doc.clone();
    not_provided["supplementary_provisions"] = json!({"status": "not_provided", "items": []});
    not_provided["amendment_text"] = json!({"status": "not_provided", "text": null});
    assert!(
        violations(&not_provided).is_empty(),
        "{:?}",
        violations(&not_provided)
    );
}

// ---------- 1.7: case(판례·헌재결정례) ----------

const CASE_EXAMPLES: [&str; 3] = [
    "case-search.json",
    "case-document.json",
    "case-document-constitutional.json",
];

#[test]
fn schema_accepts_the_case_examples() {
    for name in CASE_EXAMPLES {
        let doc = example(name);
        assert!(
            violations(&doc).is_empty(),
            "{name}: {:?}",
            violations(&doc)
        );
    }
    assert_eq!(example("case-search.json")["kind"], "case_search_result");
    assert_eq!(example("case-document.json")["kind"], "case_document");
}

#[test]
fn schema_requires_every_case_field() {
    for (name, fields) in [
        (
            "case-search.json",
            &[
                "source",
                "request",
                "retrieved_at",
                "pagination",
                "items",
                "attribution",
            ][..],
        ),
        (
            "case-document.json",
            &[
                "source",
                "request",
                "retrieved_at",
                "case",
                "holdings",
                "summary",
                "referenced_provisions",
                "referenced_cases",
                "target_provisions",
                "full_text",
                "attribution",
            ][..],
        ),
    ] {
        for field in fields {
            let missing = without(&example(name), "", field);
            assert!(
                !violations(&missing).is_empty(),
                "{name}: {field} 없이 통과했다"
            );
        }
    }
    for field in ["type", "query", "scope", "page", "limit"] {
        let missing = without(&example("case-search.json"), "/request", field);
        assert!(
            !violations(&missing).is_empty(),
            "request.{field} 없이 통과했다"
        );
    }
    for field in ["type", "by", "id", "number", "max_chars", "offset"] {
        let missing = without(&example("case-document.json"), "/request", field);
        assert!(
            !violations(&missing).is_empty(),
            "request.{field} 없이 통과했다"
        );
    }
}

#[test]
fn schema_checks_the_case_item_shape() {
    let doc = example("case-search.json");
    let cases = [
        ("/items/0/id", json!("1;x")),
        ("/items/0/id", json!("")),
        ("/items/0/id", json!("12345678901")),
        ("/items/0/type", json!("tax")),
        ("/items/0/case_number", json!("")),
        ("/items/0/decided_date", json!("2024-01-25")),
        ("/items/0/court_name", json!("헌법재판소")),
        ("/items/0/decision_type", json!("결정")),
        ("/request/scope", json!("all")),
        ("/request/type", json!("review")),
        ("/request/limit", json!(101)),
        ("/request/query", json!("")),
        ("/attribution", json!("다른 출처")),
        ("/source", json!("taxlaw.nts.go.kr")),
    ];
    for (pointer, value) in cases {
        let mut bad = doc.clone();
        *bad.pointer_mut(pointer).unwrap() = value.clone();
        assert!(!violations(&bad).is_empty(), "{pointer}={value}가 통과했다");
    }
    let mut with_url = doc.clone();
    with_url["items"][0]["url"] = json!("/DRF/lawService.do");
    assert!(
        !violations(&with_url).is_empty(),
        "case_item에 url이 통과했다"
    );
    let mut without_field = doc.clone();
    without_field["items"][0]
        .as_object_mut()
        .unwrap()
        .remove("case_type_name");
    assert!(!violations(&without_field).is_empty());

    // 법원 판결의 법원명·판결유형·사건종류명은 비어 있을 수 있다(null).
    let mut court = doc.clone();
    court["request"]["type"] = json!("court");
    court["items"] = json!([court["items"][0].clone()]);
    court["pagination"]["returned"] = json!(1);
    court["items"][0]["type"] = json!("court");
    court["items"][0]["court_name"] = Value::Null;
    court["items"][0]["decision_type"] = Value::Null;
    court["items"][0]["case_type_name"] = Value::Null;
    assert!(violations(&court).is_empty(), "{:?}", violations(&court));
}

#[test]
fn schema_ties_the_case_request_to_by_and_the_parts_to_the_type() {
    let doc = example("case-document.json");
    let mut by_number = doc.clone();
    by_number["request"]["by"] = json!("number");
    by_number["request"]["number"] = json!("2021두55364");
    by_number["request"]["id"] = Value::Null;
    assert!(
        violations(&by_number).is_empty(),
        "{:?}",
        violations(&by_number)
    );

    let mut both = doc.clone();
    both["request"]["number"] = json!("2021두55364");
    assert!(!violations(&both).is_empty(), "by=id인데 number가 있다");
    let mut neither = by_number.clone();
    neither["request"]["number"] = Value::Null;
    assert!(
        !violations(&neither).is_empty(),
        "by=number인데 number가 없다"
    );
    let mut bad_id = doc.clone();
    bad_id["request"]["id"] = json!("1;x");
    assert!(!violations(&bad_id).is_empty());

    // target_provisions는 헌재 결정에만 있고, 법원 판결에서는 null이다.
    let mut court_with_target = doc.clone();
    court_with_target["target_provisions"] = json!({"status": "provided", "text": "조문"});
    assert!(!violations(&court_with_target).is_empty());
    let constitutional = example("case-document-constitutional.json");
    let mut without_target = constitutional.clone();
    without_target["target_provisions"] = Value::Null;
    assert!(!violations(&without_target).is_empty());
    let mut empty_provided = doc.clone();
    empty_provided["holdings"] = json!({"status": "provided", "text": ""});
    assert!(!violations(&empty_provided).is_empty());
    let mut not_provided_with_text = doc.clone();
    not_provided_with_text["summary"] = json!({"status": "not_provided", "text": "내용"});
    assert!(!violations(&not_provided_with_text).is_empty());
    let mut constitutional_court_name = constitutional.clone();
    constitutional_court_name["case"]["court_name"] = json!("헌법재판소");
    assert!(!violations(&constitutional_court_name).is_empty());
}

#[test]
fn schema_does_not_accept_case_kinds_in_an_older_minor_version() {
    for name in CASE_EXAMPLES {
        for old in ["1.0", "1.5", "1.6"] {
            let mut doc = example(name);
            doc["schema_version"] = json!(old);
            assert!(!violations(&doc).is_empty(), "{name} {old}가 통과했다");
        }
    }
}

fn case_item_json(id: &str) -> Value {
    json!({
        "type": "court",
        "id": id,
        "case_number": "2021두55364",
        "case_name": "취득세등부과처분취소",
        "court_name": "대법원",
        "decided_date": { "value": "2025-12-04", "raw": "2025.12.04" },
        "decision_type": "판결",
        "case_type_name": "일반행정"
    })
}

#[test]
fn schema_accepts_case_error_details() {
    let mut not_found = example("error-not-found.json");
    for details in [
        json!({"target": "case", "id": "608773"}),
        json!({"target": "case", "number": "2021두55364"}),
    ] {
        not_found["error"]["details"] = details;
        assert!(
            violations(&not_found).is_empty(),
            "{:?}",
            violations(&not_found)
        );
    }
    not_found["error"]["details"] = json!({"target": "decision"});
    assert!(!violations(&not_found).is_empty());

    let mut ambiguous = example("error-ambiguous.json");
    ambiguous["error"]["details"]["candidates"] = json!([case_item_json("1"), case_item_json("2")]);
    assert!(
        violations(&ambiguous).is_empty(),
        "{:?}",
        violations(&ambiguous)
    );
    // 후보가 둘 미만이면 모호하지 않다.
    ambiguous["error"]["details"]["candidates"] = json!([case_item_json("1")]);
    assert!(!violations(&ambiguous).is_empty());
    // 국세 후보와 case_item을 섞은 필드는 받지 않는다.
    let mut mixed = case_item_json("1");
    mixed["group"] = json!("ruling");
    ambiguous["error"]["details"]["candidates"] = json!([mixed, case_item_json("2")]);
    assert!(!violations(&ambiguous).is_empty());

    let mut incomplete = example("error-lookup-incomplete.json");
    incomplete["error"]["details"]["candidates"] = json!([case_item_json("618305")]);
    for collection in ["prec", "detc"] {
        incomplete["error"]["details"]["checked"] =
            json!([{"collection": collection, "rows": 100, "complete": false}]);
        assert!(
            violations(&incomplete).is_empty(),
            "{:?}",
            violations(&incomplete)
        );
    }
    incomplete["error"]["details"]["checked"] =
        json!([{"collection": "decc", "rows": 100, "complete": false}]);
    assert!(!violations(&incomplete).is_empty());
    incomplete["error"]["details"]["checked"] =
        json!([{"collection": "prec", "rows": 100, "complete": false}]);
    incomplete["error"]["details"]["candidates"] = json!([]);
    assert!(violations(&incomplete).is_empty());
}

#[test]
fn schema_still_requires_nts_candidate_fields_from_one_point_three_on() {
    let mut doc = example("error-ambiguous.json");
    doc["error"]["details"]["candidates"][0]
        .as_object_mut()
        .unwrap()
        .remove("produced_date");
    assert!(!violations(&doc).is_empty());
    doc["schema_version"] = json!("1.2");
    assert!(violations(&doc).is_empty(), "{:?}", violations(&doc));
}

#[test]
fn schema_accepts_case_types_in_capabilities_and_rejects_unknown_pairs() {
    let doc = example("capabilities.json");
    let types = doc["types"].as_array().unwrap();
    for (group, value, code) in [
        ("case", "court", "prec"),
        ("case", "constitutional", "detc"),
    ] {
        assert!(
            types
                .iter()
                .any(|t| t["group"] == group && t["value"] == value && t["code"] == code),
            "{group} {value}가 예시에 없다"
        );
    }
    for (pointer, value) in [("group", json!("other")), ("value", json!("decision"))] {
        let mut bad = doc.clone();
        let index = types.iter().position(|t| t["group"] == "case").unwrap();
        bad["types"][index][pointer] = value;
        assert!(!violations(&bad).is_empty());
    }
    let mut mismatched = doc.clone();
    let index = types.iter().position(|t| t["group"] == "case").unwrap();
    mismatched["types"][index]["value"] = json!("review");
    assert!(
        !violations(&mismatched).is_empty(),
        "case 그룹에 국세 유형이 통과했다"
    );
    // court는 prec, constitutional은 detc와만 짝이 된다.
    for (value, code) in [("court", "detc"), ("constitutional", "prec")] {
        let mut crossed = doc.clone();
        crossed["types"][index]["value"] = json!(value);
        crossed["types"][index]["code"] = json!(code);
        assert!(
            !violations(&crossed).is_empty(),
            "{{case, {value}, {code}}}가 통과했다"
        );
    }
    for (value, code) in [("court", "prec"), ("constitutional", "detc")] {
        let mut paired = doc.clone();
        paired["types"][index]["value"] = json!(value);
        paired["types"][index]["code"] = json!(code);
        assert!(violations(&paired).is_empty(), "{:?}", violations(&paired));
    }
}

#[test]
fn schema_binds_case_search_items_to_the_request_type() {
    let doc = example("case-search.json");
    assert_eq!(doc["request"]["type"], "constitutional");
    // 요청은 헌재인데 항목이 법원 판결이면 거절한다. 반대도 같다.
    let mut court_item = doc.clone();
    court_item["items"][1]["type"] = json!("court");
    court_item["items"][1]["court_name"] = json!("대법원");
    assert!(
        !violations(&court_item).is_empty(),
        "헌재 요청에 법원 항목이 통과했다"
    );
    let mut constitutional_item = doc.clone();
    constitutional_item["request"]["type"] = json!("court");
    assert!(
        !violations(&constitutional_item).is_empty(),
        "법원 요청에 헌재 항목이 통과했다"
    );
    // 비어 있는 목록은 어느 type이든 받는다.
    let mut empty = doc.clone();
    empty["items"] = json!([]);
    empty["pagination"]["returned"] = json!(0);
    empty["request"]["type"] = json!("court");
    assert!(violations(&empty).is_empty(), "{:?}", violations(&empty));
}

// ---------- 1.8: bill(의안) ----------

const BILL_EXAMPLES: [&str; 3] = [
    "bill-search.json",
    "bill-document.json",
    "bill-document-merged.json",
];

#[test]
fn schema_accepts_the_bill_examples() {
    for name in BILL_EXAMPLES.iter().chain(&["error-bill-unsupported.json"]) {
        let doc = example(name);
        assert!(
            violations(&doc).is_empty(),
            "{name}: {:?}",
            violations(&doc)
        );
    }
    assert_eq!(example("bill-search.json")["kind"], "bill_search_result");
    assert_eq!(example("bill-document.json")["kind"], "bill_document");
}

#[test]
fn schema_requires_every_bill_field() {
    for (name, fields) in [
        (
            "bill-search.json",
            &[
                "source",
                "request",
                "retrieved_at",
                "pagination",
                "items",
                "attribution",
            ][..],
        ),
        (
            "bill-document.json",
            &[
                "source",
                "request",
                "retrieved_at",
                "bill",
                "process",
                "report_links",
                "proposal_reason",
                "meetings",
                "merged_bills",
                "attribution",
            ][..],
        ),
    ] {
        for field in fields {
            let missing = without(&example(name), "", field);
            assert!(
                !violations(&missing).is_empty(),
                "{name}: {field} 없이 통과했다"
            );
        }
    }
    for field in [
        "query",
        "assembly",
        "proposer_kind",
        "result",
        "page",
        "limit",
    ] {
        let missing = without(&example("bill-search.json"), "/request", field);
        assert!(
            !violations(&missing).is_empty(),
            "request.{field} 없이 통과했다"
        );
    }
    for field in [
        "id",
        "bill_no",
        "assembly",
        "name",
        "bill_kind",
        "proposer",
        "proposed_date",
        "committee",
        "plenary_result",
        "plenary_decided_date",
        "promulgation",
        "detail_url",
    ] {
        let missing = without(&example("bill-search.json"), "/items/0", field);
        assert!(
            !violations(&missing).is_empty(),
            "items[0].{field} 없이 통과했다"
        );
    }
    for (parent, field) in [
        ("/request", "id"),
        ("/request", "include"),
        ("/process", "committee"),
        ("/process", "judiciary_review"),
        ("/process", "plenary"),
        ("/process", "government_transfer_date"),
        ("/report_links", "review_reports"),
        ("/report_links", "legal_review_reports"),
        ("/meetings", "total"),
        ("/merged_bills", "items"),
    ] {
        let missing = without(&example("bill-document.json"), parent, field);
        assert!(
            !violations(&missing).is_empty(),
            "{parent}.{field} 없이 통과했다"
        );
    }
}

#[test]
fn schema_checks_the_bill_values() {
    let search = example("bill-search.json");
    let document = example("bill-document.json");
    let merged = example("bill-document-merged.json");
    let cases = [
        (&search, "/items/0/id", json!("PRC_1;x")),
        (&search, "/items/0/id", json!("")),
        (&search, "/items/0/bill_no", json!("21a")),
        (&search, "/items/0/assembly", json!(16)),
        (&search, "/items/0/proposer/kind", json!("president")),
        (&search, "/items/0/proposed_date", json!("2023-12-01")),
        (&search, "/request/assembly", json!(23)),
        (&search, "/request/result", json!("rejected")),
        (&search, "/request/limit", json!(101)),
        (&search, "/source", json!("law.go.kr")),
        (&search, "/attribution", json!("법제처 국가법령정보센터")),
        (&document, "/request/include", json!(["votes"])),
        (
            &document,
            "/request/include",
            json!(["meetings", "meetings"]),
        ),
        (&document, "/proposal_reason/status", json!("truncated")),
        (
            &document,
            "/report_links/review_reports/hwp",
            json!("https://x"),
        ),
        (&document, "/meetings/items/0/date", json!("2022-08-24")),
        (&merged, "/merged_bills/items/0/id", json!("1;x")),
    ];
    for (doc, pointer, value) in cases {
        let mut changed = doc.clone();
        *changed.pointer_mut(pointer).unwrap() = value.clone();
        assert!(
            !violations(&changed).is_empty(),
            "{pointer} = {value} 이 통과했다"
        );
    }
}

#[test]
fn schema_ties_each_bill_part_to_include() {
    // 요청하지 않은 항목은 null이고, 요청한 항목은 객체다.
    let mut unrequested = example("bill-document.json");
    unrequested["request"]["include"] = json!(["meetings", "merged-bills"]);
    assert!(
        !violations(&unrequested).is_empty(),
        "요청하지 않은 제안이유가 통과했다"
    );

    let mut missing = example("bill-document-merged.json");
    missing["merged_bills"] = Value::Null;
    assert!(
        !violations(&missing).is_empty(),
        "요청한 반영 의안이 null로 통과했다"
    );

    let mut none = example("bill-document-merged.json");
    none["request"]["include"] = json!([]);
    none["merged_bills"] = Value::Null;
    assert!(violations(&none).is_empty(), "{:?}", violations(&none));

    // 제공되지 않은 제안이유는 text가 null이다.
    let mut not_provided = example("bill-document.json");
    not_provided["proposal_reason"] = json!({"status": "not_provided", "text": null});
    assert!(
        violations(&not_provided).is_empty(),
        "{:?}",
        violations(&not_provided)
    );
    not_provided["proposal_reason"]["text"] = json!("x");
    assert!(!violations(&not_provided).is_empty());
}

#[test]
fn schema_does_not_accept_bill_kinds_in_an_older_minor_version() {
    for name in BILL_EXAMPLES {
        for old in ["1.0", "1.6", "1.7"] {
            let mut doc = example(name);
            doc["schema_version"] = json!(old);
            assert!(!violations(&doc).is_empty(), "{name} {old}가 통과했다");
        }
    }
}

#[test]
fn schema_accepts_bill_error_details() {
    let error = |code: &str, exit_code: i64, retryable: bool, details: Value| {
        let mut doc = example("error-not-found.json");
        doc["error"]["code"] = json!(code);
        doc["error"]["exit_code"] = json!(exit_code);
        doc["error"]["retryable"] = json!(retryable);
        doc["error"]["details"] = details;
        doc
    };
    let accepted = [
        error(
            "not_found",
            4,
            false,
            json!({"target": "bill", "id": "PRC_U2N2E0T7Y0I5C1L3X5C1S2U4O6H0C8"}),
        ),
        error(
            "source_auth",
            6,
            false,
            json!({"source": "open.assembly.go.kr", "source_result": "ERROR-290", "source_message": null}),
        ),
        error(
            "source_error",
            7,
            true,
            json!({"source": "open.assembly.go.kr", "source_result": "ERROR-337", "source_message": "일별 트래픽 제한"}),
        ),
        error(
            "source_format",
            7,
            true,
            json!({"source": "open.assembly.go.kr", "http_status": 200,
                "content_type": "text/html;charset=UTF-8", "reason": "unexpected_structure"}),
        ),
        error(
            "network",
            8,
            true,
            json!({"source": "open.assembly.go.kr", "reason": "budget_exceeded"}),
        ),
    ];
    for doc in accepted {
        assert!(violations(&doc).is_empty(), "{doc}: {:?}", violations(&doc));
    }
    // 국세 원천 오류에는 원천 코드가 없다.
    let nts_result = error(
        "source_auth",
        6,
        false,
        json!({"source": "taxlaw.nts.go.kr", "source_result": "x", "source_message": null}),
    );
    assert!(!violations(&nts_result).is_empty());
}

#[test]
fn schema_requires_the_assembly_key_config_from_one_point_eight_on() {
    let doc = example("capabilities.json");
    assert_eq!(
        doc["config"]["assembly_key"],
        json!({"env": ["TAXSIFT_INGEST_ASSEMBLY_KEY"],
            "file": "~/.config/taxsift-ingest/config.json", "file_key": "assembly.key"})
    );
    let mut without_key = doc.clone();
    without_key["config"]
        .as_object_mut()
        .unwrap()
        .remove("assembly_key");
    assert!(
        !violations(&without_key).is_empty(),
        "1.8에서 assembly_key 없이 통과했다"
    );
    without_key["schema_version"] = json!("1.7");
    without_key["commands"] = json!(
        doc["commands"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| !c["name"].as_str().unwrap().starts_with("bill "))
            .collect::<Vec<_>>()
    );
    assert!(
        violations(&without_key).is_empty(),
        "{:?}",
        violations(&without_key)
    );
}

// ---------- 1.9: 국세 출력의 출처 표시(#88) ----------

const NTS_EXAMPLES: [&str; 5] = [
    "search-inquiry.json",
    "search-empty.json",
    "document-full-text-not-provided.json",
    "document-inquiry-truncated.json",
    "document-related-page.json",
];

#[test]
fn nts_examples_carry_the_nts_attribution() {
    for name in NTS_EXAMPLES {
        assert_eq!(
            example(name)["attribution"],
            "국세청 국세법령정보시스템",
            "{name}"
        );
    }
}

#[test]
fn schema_requires_the_nts_attribution_from_one_point_nine_on() {
    for name in NTS_EXAMPLES {
        let doc = example(name);
        let mut without = doc.clone();
        without.as_object_mut().unwrap().remove("attribution");
        assert!(
            !violations(&without).is_empty(),
            "{name}: 1.9에서 attribution 없이 통과했다"
        );
        let mut other = doc.clone();
        other["attribution"] = json!("법제처 국가법령정보센터");
        assert!(
            !violations(&other).is_empty(),
            "{name}: 국세 출력이 다른 출처로 통과했다"
        );
        without["schema_version"] = json!("1.8");
        assert!(
            violations(&without).is_empty(),
            "{name}: 1.8 출력은 attribution 없이 통과해야 한다: {:?}",
            violations(&without)
        );
    }
}

// ---------- 1.10: case get의 전심 표지(#89) ----------

#[test]
fn schema_requires_prior_decisions_in_a_case_document_from_one_point_ten_on() {
    for name in ["case-document.json", "case-document-constitutional.json"] {
        let missing = without(&example(name), "", "prior_decisions");
        assert!(
            !violations(&missing).is_empty(),
            "{name}: 1.10에서 prior_decisions 없이 통과했다"
        );
        let mut older = missing.clone();
        older["schema_version"] = json!("1.9");
        assert!(
            violations(&older).is_empty(),
            "{name}: 1.9 출력은 prior_decisions 없이 통과해야 한다: {:?}",
            violations(&older)
        );
    }
}

#[test]
fn schema_checks_the_prior_decision_shape_and_ties_it_to_the_type() {
    let doc = example("case-document.json");
    let unparsed = json!({"label": "원심판결", "text": "서울고법 판결", "court": null,
        "date": null, "case_number": null});
    for accepted in [json!([]), json!([unparsed.clone()])] {
        let mut ok = doc.clone();
        ok["prior_decisions"] = accepted;
        assert!(violations(&ok).is_empty(), "{:?}", violations(&ok));
    }
    let parsed = doc["prior_decisions"][0].clone();
    let mut rejected = vec![json!(null), json!([{"label": "원심판결"}])];
    for (key, value) in [
        ("label", json!("")),
        ("text", json!("")),
        ("court", json!("")),
        ("case_number", json!("")),
        ("date", json!("2021-10-01")),
        ("extra", json!(1)),
    ] {
        let mut item = parsed.clone();
        item[key] = value;
        rejected.push(json!([item]));
    }
    for value in rejected {
        let mut bad = doc.clone();
        bad["prior_decisions"] = value.clone();
        assert!(
            !violations(&bad).is_empty(),
            "법원 판결에서 통과했다: {value}"
        );
    }
    // 헌법재판소 결정은 표지를 읽지 않는 유형이라 null만 받는다.
    let mut constitutional = example("case-document-constitutional.json");
    constitutional["prior_decisions"] = json!([]);
    assert!(!violations(&constitutional).is_empty());
}

// ---------- 1.11: law history(#92) ----------

#[test]
fn schema_requires_every_law_article_history_field() {
    let doc = example("law-history.json");
    assert!(violations(&doc).is_empty(), "{:?}", violations(&doc));
    for field in ["request", "law", "article", "total", "items", "attribution"] {
        let missing = without(&doc, "", field);
        assert!(!violations(&missing).is_empty(), "{field} 없이 통과했다");
    }
    for field in ["law_id", "article"] {
        let missing = without(&doc, "/request", field);
        assert!(
            !violations(&missing).is_empty(),
            "request.{field} 없이 통과했다"
        );
    }
    for field in ["law_id", "name"] {
        let missing = without(&doc, "/law", field);
        assert!(
            !violations(&missing).is_empty(),
            "law.{field} 없이 통과했다"
        );
    }
    for field in ["number", "branch", "label", "jo"] {
        let missing = without(&doc, "/article", field);
        assert!(
            !violations(&missing).is_empty(),
            "article.{field} 없이 통과했다"
        );
    }
    let item = doc["items"][0].as_object().unwrap().clone();
    for field in item.keys() {
        let mut missing = doc.clone();
        missing["items"][0].as_object_mut().unwrap().remove(field);
        assert!(
            !violations(&missing).is_empty(),
            "items[].{field} 없이 통과했다"
        );
    }
}

#[test]
fn schema_checks_the_law_article_history_values() {
    let doc = example("law-history.json");
    // 0건은 not_found라 출력하지 않는다(output-contract.md 7절).
    let mut empty = doc.clone();
    empty["items"] = json!([]);
    empty["total"] = json!(0);
    assert!(!violations(&empty).is_empty(), "빈 이력이 통과했다");
    let mut nullable = doc.clone();
    for key in [
        "change_reason",
        "revision_type",
        "law_effective_date",
        "law_kind",
        "ministry",
    ] {
        nullable["items"][0][key] = json!(null);
    }
    assert!(
        violations(&nullable).is_empty(),
        "{:?}",
        violations(&nullable)
    );
    let mut rejected = Vec::new();
    for (pointer, value) in [
        ("/request/law_id", json!("1586")),
        ("/article/jo", json!("3000")),
        ("/article/number", json!(0)),
        ("/law/law_id", json!("1586")),
        ("/items/0/law_serial_no", json!("58382A")),
        ("/items/0/effective_date", json!(null)),
        ("/items/0/promulgation_date", json!("1974-12-21")),
        ("/items/0/promulgation_no", json!(null)),
        ("/items/0/article_link", json!("/DRF/lawService.do?OC=test")),
        ("/attribution", json!("국가법령정보센터")),
    ] {
        let mut bad = doc.clone();
        let (parent, key) = pointer.rsplit_once('/').unwrap();
        bad.pointer_mut(parent).unwrap()[key] = value.clone();
        rejected.push((pointer, bad));
    }
    for (pointer, bad) in rejected {
        assert!(!violations(&bad).is_empty(), "{pointer} 값이 통과했다");
    }
}

#[test]
fn schema_does_not_accept_law_article_history_in_an_older_minor_version() {
    for old in ["1.0", "1.5", "1.10"] {
        let mut doc = example("law-history.json");
        doc["schema_version"] = json!(old);
        assert!(!violations(&doc).is_empty(), "{old}가 통과했다");
    }
}

// ---------- 1.12: law delegation(#100) ----------

#[test]
fn schema_requires_every_law_delegation_field() {
    let doc = example("law-delegation.json");
    assert!(violations(&doc).is_empty(), "{:?}", violations(&doc));
    for field in ["request", "law", "available", "articles", "attribution"] {
        let missing = without(&doc, "", field);
        assert!(!violations(&missing).is_empty(), "{field} 없이 통과했다");
    }
    for field in ["law_id", "article"] {
        let missing = without(&doc, "/request", field);
        assert!(
            !violations(&missing).is_empty(),
            "request.{field} 없이 통과했다"
        );
    }
    let law = doc["law"].as_object().unwrap().clone();
    for field in law.keys() {
        let missing = without(&doc, "/law", field);
        assert!(
            !violations(&missing).is_empty(),
            "law.{field} 없이 통과했다"
        );
    }
    for field in ["article", "decrees", "direct_rules"] {
        let missing = without(&doc, "/articles/0", field);
        assert!(
            !violations(&missing).is_empty(),
            "articles[].{field} 없이 통과했다"
        );
    }
    for field in ["article", "rules"] {
        let missing = without(&doc, "/articles/0/decrees/1", field);
        assert!(
            !violations(&missing).is_empty(),
            "decrees[].{field} 없이 통과했다"
        );
    }
    for field in ["law_id", "law_name", "number", "branch", "label", "jo"] {
        let missing = without(&doc, "/articles/0/decrees/1/rules/0", field);
        assert!(
            !violations(&missing).is_empty(),
            "rules[].{field} 없이 통과했다"
        );
    }
}

#[test]
fn schema_checks_the_law_delegation_values() {
    let doc = example("law-delegation.json");
    let mut accepted = vec![];
    let mut whole = doc.clone();
    whole["request"]["article"] = json!(null);
    accepted.push(("request.article null", whole));
    let mut unknown_id = doc.clone();
    unknown_id["articles"][0]["decrees"][0]["article"]["law_id"] = json!(null);
    accepted.push(("law_id null", unknown_id));
    let mut unavailable = doc.clone();
    unavailable["available"] = json!(false);
    unavailable["articles"] = json!([]);
    unavailable["law"]["revision_type"] = json!(null);
    accepted.push(("unavailable", unavailable));
    for (name, ok) in accepted {
        assert!(violations(&ok).is_empty(), "{name}: {:?}", violations(&ok));
    }
    let mut rejected = Vec::new();
    for (pointer, value) in [
        ("/request/law_id", json!("1565")),
        ("/law/law_serial_no", json!("28040X")),
        ("/law/promulgation_no", json!(null)),
        ("/law/effective_date", json!("2026-01-01")),
        ("/available", json!("Y")),
        ("/articles/0/article/jo", json!("2003")),
        ("/articles/0/article/number", json!(0)),
        ("/articles/0/decrees/0/article/law_id", json!("3956")),
        ("/articles/0/decrees/0/article/law_name", json!("")),
        ("/articles/0/decrees/0/article/title", json!("제40조")),
        ("/articles/0/heading", json!("제2관 소득의 종류와 금액")),
        ("/attribution", json!("국가법령정보센터")),
    ] {
        let mut bad = doc.clone();
        let (parent, key) = pointer.rsplit_once('/').unwrap();
        bad.pointer_mut(parent).unwrap()[key] = value.clone();
        rejected.push((pointer, bad));
    }
    for (pointer, bad) in rejected {
        assert!(!violations(&bad).is_empty(), "{pointer} 값이 통과했다");
    }
    // 비교가 없으면(available false) 조문 목록은 비어 있어야 한다.
    let mut contradiction = doc.clone();
    contradiction["available"] = json!(false);
    assert!(
        !violations(&contradiction).is_empty(),
        "available false에 조문이 있는데 통과했다"
    );
}

#[test]
fn schema_does_not_accept_law_delegation_in_an_older_minor_version() {
    for old in ["1.0", "1.5", "1.11"] {
        let mut doc = example("law-delegation.json");
        doc["schema_version"] = json!(old);
        assert!(!violations(&doc).is_empty(), "{old}가 통과했다");
    }
}

// ---------- 1.13: law delegation --include admin-rules(#106) ----------

#[test]
fn schema_requires_include_and_admin_rules_in_law_delegation_from_one_point_thirteen_on() {
    for name in ["law-delegation.json", "law-delegation-admin-rules.json"] {
        let doc = example(name);
        assert!(
            violations(&doc).is_empty(),
            "{name}: {:?}",
            violations(&doc)
        );
        let missing = without(&doc, "/request", "include");
        assert!(
            !violations(&missing).is_empty(),
            "{name}: include 없이 통과했다"
        );
        let missing = without(&doc, "/articles/0", "admin_rules");
        assert!(
            !violations(&missing).is_empty(),
            "{name}: admin_rules 없이 통과했다"
        );
        // 1.12 출력에는 두 필드가 없어도 된다.
        let mut legacy = without(
            &without(&doc, "/request", "include"),
            "/articles/0",
            "admin_rules",
        );
        legacy["schema_version"] = json!("1.12");
        let errors = violations(&legacy);
        assert!(errors.is_empty(), "{name}: {errors:?}");
    }
}

#[test]
fn schema_ties_admin_rules_to_include() {
    let with_rules = example("law-delegation-admin-rules.json");
    let without_rules = example("law-delegation.json");
    let mut accepted = vec![];
    let mut empty = with_rules.clone();
    empty["articles"][0]["admin_rules"] = json!([]);
    accepted.push(("규칙 없는 조문 []", empty));
    let mut unavailable = with_rules.clone();
    unavailable["available"] = json!(false);
    unavailable["articles"] = json!([]);
    accepted.push(("available false", unavailable));
    for (name, ok) in accepted {
        assert!(violations(&ok).is_empty(), "{name}: {:?}", violations(&ok));
    }
    let mut rejected = vec![];
    let mut null_with_include = with_rules.clone();
    null_with_include["articles"][0]["admin_rules"] = json!(null);
    rejected.push(("include가 있는데 null", null_with_include));
    let mut array_without_include = without_rules.clone();
    array_without_include["articles"][0]["admin_rules"] = json!([]);
    rejected.push(("include가 없는데 배열", array_without_include));
    for (pointer, value) in [
        ("/request/include", json!(["appendix"])),
        ("/request/include", json!(["admin-rules", "admin-rules"])),
        ("/request/include", json!(null)),
        ("/articles/0/admin_rules/0/name", json!("")),
        ("/articles/0/admin_rules/0/number", json!(0)),
        ("/articles/0/admin_rules/0/branch", json!(0)),
        ("/articles/0/admin_rules/0/label", json!("")),
        ("/articles/0/admin_rules/0/law_id", json!("003956")),
    ] {
        let mut bad = with_rules.clone();
        let (parent, key) = pointer.rsplit_once('/').unwrap();
        bad.pointer_mut(parent).unwrap()[key] = value;
        rejected.push((pointer, bad));
    }
    for field in ["name", "number", "branch", "label"] {
        rejected.push((
            field,
            without(&with_rules, "/articles/0/admin_rules/0", field),
        ));
    }
    for (name, bad) in rejected {
        assert!(!violations(&bad).is_empty(), "{name}이 통과했다");
    }
}

#[test]
fn schema_accepts_admin_rule_not_found_with_a_version_id() {
    let mut doc = example("error-not-found.json");
    doc["error"]["details"] = json!({"target": "admin_rule", "id": "100000000000035013", "version_id": "2000000000000000"});
    assert!(violations(&doc).is_empty(), "{:?}", violations(&doc));
    doc["error"]["details"]["version_id"] = json!(1);
    assert!(!violations(&doc).is_empty());
}

// ---------- 1.13: admrule search·get(#106) ----------

const ADMIN_RULE_EXAMPLES: [&str; 2] = ["admrule-search.json", "admrule-document.json"];

#[test]
fn schema_accepts_the_admin_rule_examples_and_their_kinds() {
    assert_eq!(
        example("admrule-search.json")["kind"],
        "admin_rule_search_result"
    );
    assert_eq!(
        example("admrule-document.json")["kind"],
        "admin_rule_document"
    );
    for name in ADMIN_RULE_EXAMPLES {
        let doc = example(name);
        assert!(
            violations(&doc).is_empty(),
            "{name}: {:?}",
            violations(&doc)
        );
        assert_eq!(doc["source"], "taxlaw.nts.go.kr", "{name}");
        assert_eq!(doc["attribution"], "국세청 국세법령정보시스템", "{name}");
    }
}

#[test]
fn schema_does_not_accept_admin_rule_kinds_in_an_older_minor_version() {
    for name in ADMIN_RULE_EXAMPLES {
        for old in ["1.0", "1.8", "1.12"] {
            let mut doc = example(name);
            doc["schema_version"] = json!(old);
            assert!(!violations(&doc).is_empty(), "{name}: {old}가 통과했다");
        }
    }
}

#[test]
fn schema_requires_the_admin_rule_fields() {
    let search = example("admrule-search.json");
    for field in ["request", "pagination", "items", "attribution", "source"] {
        let missing = without(&search, "", field);
        assert!(
            !violations(&missing).is_empty(),
            "search: {field} 없이 통과했다"
        );
    }
    for field in ["id", "type", "name", "issued_date", "department", "subject"] {
        let missing = without(&search, "/items/0", field);
        assert!(
            !violations(&missing).is_empty(),
            "item: {field} 없이 통과했다"
        );
    }
    for field in ["type", "query", "page", "limit"] {
        let missing = without(&search, "/request", field);
        assert!(
            !violations(&missing).is_empty(),
            "request: {field} 없이 통과했다"
        );
    }
    let document = example("admrule-document.json");
    for field in [
        "request",
        "rule",
        "version",
        "versions",
        "full_text",
        "file_id",
        "url",
        "attribution",
    ] {
        let missing = without(&document, "", field);
        assert!(
            !violations(&missing).is_empty(),
            "document: {field} 없이 통과했다"
        );
    }
    for field in ["type", "id", "version", "max_chars", "offset"] {
        let missing = without(&document, "/request", field);
        assert!(
            !violations(&missing).is_empty(),
            "request: {field} 없이 통과했다"
        );
    }
    for field in ["id", "issued_date", "issue_no", "effective_date"] {
        let missing = without(&document, "/version", field);
        assert!(
            !violations(&missing).is_empty(),
            "version: {field} 없이 통과했다"
        );
    }
}

#[test]
fn schema_rejects_invalid_admin_rule_values() {
    let search = example("admrule-search.json");
    let document = example("admrule-document.json");
    let cases = [
        (&search, "/request/type", json!("guideline")),
        (&search, "/request/limit", json!(101)),
        (&search, "/items/0/id", json!("abc")),
        (&search, "/items/0/type", json!("guideline")),
        (&search, "/items/0/subject", json!({"code": "09"})),
        (&search, "/attribution", json!("법제처 국가법령정보센터")),
        (&search, "/source", json!("law.go.kr")),
        (&document, "/request/id", json!("12ab")),
        (&document, "/request/version", json!("")),
        (&document, "/file_id", json!("abc")),
        (&document, "/url", json!("https://taxlaw.nts.go.kr/")),
        (&document, "/versions", json!([])),
        (&document, "/version/issued_date", json!("2026-09-21")),
        (&document, "/attribution", json!("국세청")),
    ];
    for (doc, pointer, value) in cases {
        let mut bad = doc.clone();
        let (parent, key) = pointer.rsplit_once('/').unwrap();
        bad.pointer_mut(if parent.is_empty() { "" } else { parent })
            .unwrap()[key] = value.clone();
        assert!(!violations(&bad).is_empty(), "{pointer}={value}가 통과했다");
    }
}

#[test]
fn schema_accepts_null_admin_rule_optional_values() {
    let mut search = example("admrule-search.json");
    search["items"][0]["department"] = json!(null);
    search["items"][0]["subject"] = json!(null);
    assert!(violations(&search).is_empty(), "{:?}", violations(&search));
    let mut document = example("admrule-document.json");
    document["file_id"] = json!(null);
    document["request"]["version"] = json!("100000000000000535");
    assert!(
        violations(&document).is_empty(),
        "{:?}",
        violations(&document)
    );
}

// ---------- 1.14: capabilities의 빌드 커밋(#101) ----------

#[test]
fn schema_requires_the_build_info_in_capabilities_from_one_point_fourteen_on() {
    let doc = example("capabilities.json");
    assert!(doc["build"].is_object(), "예시에 build가 있어야 한다");
    assert!(violations(&doc).is_empty(), "{:?}", violations(&doc));
    let mut without = doc.clone();
    without.as_object_mut().unwrap().remove("build");
    assert!(
        !violations(&without).is_empty(),
        "1.14에서 build 없이 통과했다"
    );
    without["schema_version"] = json!("1.13");
    assert!(
        violations(&without).is_empty(),
        "{:?}",
        violations(&without)
    );
}

#[test]
fn schema_accepts_unknown_build_values_as_null() {
    let mut doc = example("capabilities.json");
    for build in [
        json!({"commit": null, "dirty": null}),
        json!({"commit": "0123456789abcdef0123456789abcdef01234567", "dirty": null}),
        json!({"commit": "0123456789abcdef0123456789abcdef01234567", "dirty": false}),
    ] {
        doc["build"] = build.clone();
        assert!(
            violations(&doc).is_empty(),
            "{build}: {:?}",
            violations(&doc)
        );
    }
}

#[test]
fn schema_rejects_a_malformed_build_info() {
    let mut doc = example("capabilities.json");
    for build in [
        json!({"commit": "0123456", "dirty": false}),
        json!({"commit": "0123456789ABCDEF0123456789ABCDEF01234567", "dirty": false}),
        json!({"commit": "0123456789abcdef0123456789abcdef01234567", "dirty": "no"}),
        json!({"commit": "0123456789abcdef0123456789abcdef01234567"}),
        json!({"commit": "0123456789abcdef0123456789abcdef01234567", "dirty": false, "x": 1}),
        json!({"commit": null, "dirty": true}),
    ] {
        doc["build"] = build.clone();
        assert!(!violations(&doc).is_empty(), "{build}가 통과했다");
    }
}

// ---------- 1.15: 국세 검색 항목의 출처기관(#111) ----------

#[test]
fn schema_requires_producing_org_in_nts_search_items_from_one_point_fifteen_on() {
    let doc = example("search-inquiry.json");
    assert_eq!(
        doc["items"][0]["producing_org"],
        json!({"code": "01", "name": "국세청"}),
        "예시에 producing_org가 있어야 한다"
    );
    assert!(violations(&doc).is_empty(), "{:?}", violations(&doc));
    let mut without = doc.clone();
    without["items"][0]
        .as_object_mut()
        .unwrap()
        .remove("producing_org");
    assert!(
        !violations(&without).is_empty(),
        "1.15에서 producing_org 없이 통과했다"
    );
    without["schema_version"] = json!("1.14");
    assert!(
        violations(&without).is_empty(),
        "{:?}",
        violations(&without)
    );
}

#[test]
fn schema_accepts_a_null_or_unnamed_producing_org_in_nts_search_items() {
    let mut doc = example("search-inquiry.json");
    for org in [json!(null), json!({"code": "07", "name": null})] {
        doc["items"][0]["producing_org"] = org.clone();
        assert!(violations(&doc).is_empty(), "{org}: {:?}", violations(&doc));
    }
    doc["items"][0]["producing_org"] = json!({"code": "01"});
    assert!(!violations(&doc).is_empty());
}

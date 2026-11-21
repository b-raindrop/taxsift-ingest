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
        "capabilities" => "capabilities",
        "cache_result" => "cache_result",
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
fn every_example_declares_schema_version_one_point_three() {
    for entry in fs::read_dir(docs_dir().join("output-examples")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|x| x == "json") {
            assert_eq!(load(&path)["schema_version"], "1.3", "{}", path.display());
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

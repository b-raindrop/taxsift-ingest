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

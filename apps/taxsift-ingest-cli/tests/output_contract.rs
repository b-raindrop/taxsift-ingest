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

/// 스키마 위반 목록 (`<인스턴스 경로>: <메시지>`). 비어 있으면 통과.
fn violations(instance: &Value) -> Vec<String> {
    let schema = load(&docs_dir().join("schemas/output.schema.json"));
    let validator = jsonschema::draft202012::new(&schema).expect("스키마가 유효해야 한다");
    validator
        .iter_errors(instance)
        .map(|e| format!("{}: {e}", e.instance_path()))
        .collect()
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

    assert!(
        !violations(&doc).is_empty(),
        "error.details.extra 가 통과했다"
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

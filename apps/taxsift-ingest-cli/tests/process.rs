//! 실행 파일을 자식 프로세스로 실행하는 테스트. 네트워크를 쓰지 않는 명령만 확인한다.

mod support;

use assert_cmd::Command;
use serde_json::Value;
use support::assert_matches_schema;

fn cli() -> Command {
    Command::new(assert_cmd::cargo::cargo_bin!("taxsift-ingest"))
}

#[test]
fn capabilities_prints_schema_valid_json_line_with_exit_zero() {
    let assert = cli().arg("capabilities").assert().success().stderr("");
    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();
    assert!(stdout.ends_with('\n'));
    assert_eq!(stdout.matches('\n').count(), 1);
    let value: Value = serde_json::from_str(&stdout).unwrap();
    assert_matches_schema(&value);
    assert_eq!(value["kind"], "capabilities");
    assert_eq!(value["cli_version"], env!("CARGO_PKG_VERSION"));
}

#[test]
fn invalid_argument_exits_two_with_error_json_on_stderr_only() {
    let assert = cli()
        .args(["ruling", "search", "상속주택", "--type", "tribunal"])
        .assert()
        .code(2)
        .stdout("");
    let stderr = String::from_utf8(assert.get_output().stderr.clone()).unwrap();
    let value: Value = serde_json::from_str(&stderr).unwrap();
    assert_matches_schema(&value);
    assert_eq!(value["error"]["code"], "invalid_argument");
    assert_eq!(value["error"]["exit_code"], 2);
}

#[test]
fn planned_command_exits_two_as_unsupported_without_network() {
    let assert = cli()
        .args(["law", "search", "상속세 및 증여세법"])
        .assert()
        .code(2)
        .stdout("");
    let stderr = String::from_utf8(assert.get_output().stderr.clone()).unwrap();
    let value: Value = serde_json::from_str(&stderr).unwrap();
    assert_matches_schema(&value);
    assert_eq!(value["error"]["code"], "unsupported");
    assert_eq!(value["error"]["details"]["issue"], 19);
}

#[test]
fn text_format_error_exits_with_same_code_and_text_on_stderr() {
    let assert = cli()
        .args([
            "--format",
            "text",
            "ruling",
            "get",
            "--number",
            "서면-2025-법규재산-4289",
        ])
        .assert()
        .code(2)
        .stdout("");
    let stderr = String::from_utf8(assert.get_output().stderr.clone()).unwrap();
    assert!(stderr.starts_with("오류(unsupported): "), "{stderr}");
}

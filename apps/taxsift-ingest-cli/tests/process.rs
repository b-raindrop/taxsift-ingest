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
        .args(["precedent", "get", "--id", "200000000000023931"])
        .assert()
        .code(2)
        .stdout("");
    let stderr = String::from_utf8(assert.get_output().stderr.clone()).unwrap();
    let value: Value = serde_json::from_str(&stderr).unwrap();
    assert_matches_schema(&value);
    assert_eq!(value["error"]["code"], "unsupported");
    assert_eq!(value["error"]["details"]["issue"], 12);
}

#[test]
fn law_command_without_any_key_exits_three_as_config_missing() {
    // 실제 홈의 설정 파일을 읽지 않도록 HOME과 APPDATA를 빈 임시 폴더로 돌린다.
    let home =
        std::env::temp_dir().join(format!("taxsift-ingest-empty-home-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let assert = cli()
        .env_remove("TAXSIFT_INGEST_LAW_OC")
        .env_remove("LAW_OC")
        .env("HOME", &home)
        .env("APPDATA", &home)
        .args(["law", "search", "상속세"])
        .assert()
        .code(3)
        .stdout("");
    let stderr = String::from_utf8(assert.get_output().stderr.clone()).unwrap();
    let value: Value = serde_json::from_str(&stderr).unwrap();
    assert_matches_schema(&value);
    assert_eq!(value["error"]["code"], "config_missing");
    assert_eq!(value["error"]["exit_code"], 3);
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn text_format_error_exits_with_same_code_and_text_on_stderr() {
    let assert = cli()
        // 요청 전에 거절되는 인자 오류라 네트워크를 쓰지 않는다.
        .args(["--format", "text", "ruling", "get", "--id", "12a34"])
        .assert()
        .code(2)
        .stdout("");
    let stderr = String::from_utf8(assert.get_output().stderr.clone()).unwrap();
    assert!(stderr.starts_with("오류(invalid_argument): "), "{stderr}");
}

#[test]
fn cache_clear_uses_the_cache_dir_env_var_and_removes_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("cache.sqlite3");

    // 파일이 없으면 지운 것이 없다.
    let assert = cli()
        .env("TAXSIFT_INGEST_CACHE_DIR", dir.path())
        .args(["cache", "clear"])
        .assert()
        .success()
        .stderr("");
    let value: Value =
        serde_json::from_slice(&assert.get_output().stdout).expect("stdout은 JSON이어야 한다");
    assert_matches_schema(&value);
    assert_eq!(value["kind"], "cache_result");
    assert_eq!(value["path"], file.display().to_string());
    assert_eq!(value["removed"], false);

    // 캐시 파일을 만들어 두면 지우고 알린다(우리 표시가 없는 파일은 지우지 않는다).
    drop(
        taxsift_ingest_core::cache::CacheStore::open(
            &file,
            &taxsift_ingest_core::cache::CacheOptions::default(),
            &taxsift_ingest_core::runtime::SystemClock,
        )
        .unwrap(),
    );
    let assert = cli()
        .env("TAXSIFT_INGEST_CACHE_DIR", dir.path())
        .args(["cache", "clear"])
        .assert()
        .success();
    let value: Value = serde_json::from_slice(&assert.get_output().stdout).unwrap();
    assert_eq!(value["removed"], true);
    assert!(!file.exists());
}

#[test]
fn commands_that_read_no_source_do_not_create_the_cache_directory() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("cache-home");
    cli()
        .env("TAXSIFT_INGEST_CACHE_DIR", &target)
        .arg("capabilities")
        .assert()
        .success();
    assert!(!target.exists());
}

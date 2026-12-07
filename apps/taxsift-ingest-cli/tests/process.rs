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

const SOURCE_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// 소스 루트에서 `git`을 실행해 출력을 돌려준다. git이 없거나 실패하면 `None`.
/// 테스트를 부른 환경(예: git hook 안의 `GIT_DIR`)이 다른 저장소를 가리켜도 소스 루트의 저장소를 읽는다.
fn git(args: &[&str]) -> Option<String> {
    let run = |command: &mut std::process::Command| {
        let output = command.output().ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8(output.stdout).unwrap())
    };
    let local_env_vars =
        run(std::process::Command::new("git").args(["rev-parse", "--local-env-vars"]))?;
    let mut command = std::process::Command::new("git");
    for name in local_env_vars.lines() {
        command.env_remove(name);
    }
    run(command.arg("-C").arg(SOURCE_ROOT).args(args))
}

/// 소스 루트가 저장소의 최상위일 때만 HEAD 커밋. 다른 저장소 안에 풀린 소스면 `None`.
fn source_head() -> Option<String> {
    let out = git(&["rev-parse", "--show-toplevel", "HEAD"])?;
    let mut lines = out.lines();
    let toplevel = std::fs::canonicalize(lines.next()?).ok()?;
    if toplevel != std::fs::canonicalize(SOURCE_ROOT).ok()? {
        return None;
    }
    lines.next().map(str::to_owned)
}

#[test]
fn capabilities_reports_the_commit_and_dirty_state_of_the_build_inputs() {
    let assert = cli().arg("capabilities").assert().success();
    let value: Value = serde_json::from_slice(&assert.get_output().stdout).unwrap();
    // 이 실행 파일은 지금 작업 트리로 빌드했으므로 git이 보는 지금 상태와 같아야 한다.
    // dirty는 빌드에 들어가는 파일 중 추적 중인 파일의 변경만 센다.
    let (commit, dirty) = match source_head() {
        Some(head) => {
            let status = git(&[
                "status",
                "--porcelain",
                "--untracked-files=no",
                "--",
                "Cargo.toml",
                "Cargo.lock",
                "rust-toolchain.toml",
                "crates",
                "apps",
            ])
            .expect("git status");
            (
                serde_json::json!(head.trim()),
                serde_json::json!(!status.is_empty()),
            )
        }
        None => (Value::Null, Value::Null),
    };
    assert_eq!(
        value["build"],
        serde_json::json!({"commit": commit, "dirty": dirty})
    );
}

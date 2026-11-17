use assert_cmd::Command;

fn cli() -> Command {
    Command::new(assert_cmd::cargo::cargo_bin!("taxsift-ingest"))
}

#[test]
fn version_flag_prints_name_and_version() {
    let expected = format!("taxsift-ingest {}\n", env!("CARGO_PKG_VERSION"));
    cli()
        .arg("--version")
        .assert()
        .success()
        .stdout(expected)
        .stderr("");
}

#[test]
fn help_flag_prints_program_name_to_stdout() {
    let assert = cli().arg("--help").assert().success().stderr("");
    let stdout = String::from_utf8_lossy(&assert.get_output().stdout).into_owned();
    assert!(stdout.contains("taxsift-ingest"), "stdout: {stdout}");
}

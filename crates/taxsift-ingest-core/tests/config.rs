use std::collections::HashMap;
use std::path::PathBuf;

use taxsift_ingest_core::Error;
use taxsift_ingest_core::config::{
    ASSEMBLY_KEY_ENV, CACHE_DIR_ENV, Platform, default_config_path, resolve_assembly_key,
    resolve_cache_dir, resolve_law_oc,
};

fn vars(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: HashMap<String, String> = pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    move |key| map.get(key).cloned()
}

#[test]
fn prefixed_env_var_wins_over_law_oc_env_var() {
    let oc = resolve_law_oc(
        vars(&[
            ("TAXSIFT_INGEST_LAW_OC", "prefixed-key"),
            ("LAW_OC", "plain-key"),
        ]),
        None,
    )
    .unwrap();

    assert_eq!(oc.expose(), "prefixed-key");
}

#[test]
fn law_oc_env_var_is_used_when_prefixed_var_is_absent() {
    let oc = resolve_law_oc(vars(&[("LAW_OC", "plain-key")]), None).unwrap();

    assert_eq!(oc.expose(), "plain-key");
}

fn config_file(content: &str) -> tempfile::NamedTempFile {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    std::io::Write::write_all(&mut file, content.as_bytes()).unwrap();
    file
}

#[test]
fn config_file_law_oc_is_used_when_env_vars_are_absent() {
    let file = config_file(r#"{"law": {"oc": "file-key"}}"#);

    let oc = resolve_law_oc(vars(&[]), Some(file.path())).unwrap();

    assert_eq!(oc.expose(), "file-key");
}

#[test]
fn empty_env_var_is_treated_as_unset() {
    let oc = resolve_law_oc(
        vars(&[("TAXSIFT_INGEST_LAW_OC", ""), ("LAW_OC", "plain-key")]),
        None,
    )
    .unwrap();

    assert_eq!(oc.expose(), "plain-key");
}

#[test]
fn missing_key_everywhere_returns_config_missing_with_checked_sources() {
    let dir = tempfile::tempdir().unwrap();
    let missing_file = dir.path().join("config.json");

    let err = resolve_law_oc(vars(&[]), Some(&missing_file)).unwrap_err();

    assert_eq!(err.code(), "config_missing");
    match err {
        Error::ConfigMissing { sources_checked } => assert_eq!(
            sources_checked,
            vec![
                "env:TAXSIFT_INGEST_LAW_OC".to_string(),
                "env:LAW_OC".to_string(),
                format!("file:{}#law.oc", missing_file.display()),
            ]
        ),
        other => panic!("ConfigMissing가 아니다: {other:?}"),
    }
}

#[test]
fn malformed_config_file_returns_unreadable_error_without_file_content() {
    let file = config_file(r#"{"law": {"oc": "secret-key""#);

    let err = resolve_law_oc(vars(&[]), Some(file.path())).unwrap_err();

    assert_eq!(err.code(), "config_missing");
    assert!(matches!(err, Error::ConfigUnreadable { .. }), "{err:?}");
    assert!(!err.to_string().contains("secret-key"), "{err}");
}

#[test]
fn config_file_with_wrong_type_does_not_leak_value_in_error() {
    let file = config_file(r#"{"law": "secret-key"}"#);

    let err = resolve_law_oc(vars(&[]), Some(file.path())).unwrap_err();

    assert!(matches!(err, Error::ConfigUnreadable { .. }), "{err:?}");
    assert!(!err.to_string().contains("secret-key"), "Display: {err}");
    assert!(!format!("{err:?}").contains("secret-key"), "Debug: {err:?}");
}

#[test]
fn empty_law_oc_in_config_file_is_treated_as_missing() {
    let file = config_file(r#"{"law": {"oc": ""}}"#);

    let err = resolve_law_oc(vars(&[]), Some(file.path())).unwrap_err();

    assert!(matches!(err, Error::ConfigMissing { .. }), "{err:?}");
}

#[cfg(unix)]
#[test]
fn config_path_that_cannot_be_read_returns_unreadable_not_missing() {
    let dir = tempfile::tempdir().unwrap();
    let looping = dir.path().join("config.json");
    std::os::unix::fs::symlink(&looping, &looping).unwrap();

    let err = resolve_law_oc(vars(&[]), Some(&looping)).unwrap_err();

    assert!(matches!(err, Error::ConfigUnreadable { .. }), "{err:?}");
}

#[test]
fn env_var_wins_without_reading_config_file() {
    let broken_file = config_file("not json");

    let oc = resolve_law_oc(vars(&[("LAW_OC", "plain-key")]), Some(broken_file.path())).unwrap();

    assert_eq!(oc.expose(), "plain-key");
}

#[test]
fn prefixed_env_var_wins_without_reading_law_oc_env_var() {
    let var = |key: &str| match key {
        "TAXSIFT_INGEST_LAW_OC" => Some("prefixed-key".to_string()),
        other => panic!("{other}를 읽으면 안 된다"),
    };

    let oc = resolve_law_oc(var, None).unwrap();

    assert_eq!(oc.expose(), "prefixed-key");
}

#[test]
fn law_oc_debug_output_hides_the_key() {
    let oc = resolve_law_oc(vars(&[("LAW_OC", "secret-key")]), None).unwrap();

    assert!(!format!("{oc:?}").contains("secret-key"));
}

// ---------- 열린국회정보 인증키(#74) ----------

#[test]
fn assembly_key_env_var_name_is_prefixed() {
    assert_eq!(ASSEMBLY_KEY_ENV, "TAXSIFT_INGEST_ASSEMBLY_KEY");
}

#[test]
fn assembly_key_env_var_wins_without_reading_config_file() {
    let broken_file = config_file("not json");

    let key = resolve_assembly_key(
        vars(&[("TAXSIFT_INGEST_ASSEMBLY_KEY", "env-key")]),
        Some(broken_file.path()),
    )
    .unwrap();

    assert_eq!(key.expose(), "env-key");
}

#[test]
fn assembly_key_is_read_from_config_file_when_env_var_is_absent() {
    let file = config_file(
        r#"{"_comment": "memo", "law": {"oc": "law-key"}, "assembly": {"key": "file-key"}}"#,
    );

    let key = resolve_assembly_key(vars(&[]), Some(file.path())).unwrap();

    assert_eq!(key.expose(), "file-key");
}

#[test]
fn empty_assembly_key_env_var_is_treated_as_unset() {
    let file = config_file(r#"{"assembly": {"key": "file-key"}}"#);

    let key = resolve_assembly_key(
        vars(&[("TAXSIFT_INGEST_ASSEMBLY_KEY", "")]),
        Some(file.path()),
    )
    .unwrap();

    assert_eq!(key.expose(), "file-key");
}

#[test]
fn law_oc_sources_do_not_supply_the_assembly_key() {
    let file = config_file(r#"{"law": {"oc": "law-key"}}"#);

    let err = resolve_assembly_key(
        vars(&[("LAW_OC", "law-key"), ("TAXSIFT_INGEST_LAW_OC", "law-key")]),
        Some(file.path()),
    )
    .unwrap_err();

    assert_eq!(err.code(), "config_missing");
    match err {
        Error::AssemblyKeyMissing { sources_checked } => assert_eq!(
            sources_checked,
            vec![
                "env:TAXSIFT_INGEST_ASSEMBLY_KEY".to_string(),
                format!("file:{}#assembly.key", file.path().display()),
            ]
        ),
        other => panic!("AssemblyKeyMissing가 아니다: {other:?}"),
    }
}

#[test]
fn missing_assembly_key_without_config_path_lists_only_the_env_var() {
    let err = resolve_assembly_key(vars(&[]), None).unwrap_err();

    match err {
        Error::AssemblyKeyMissing { sources_checked } => assert_eq!(
            sources_checked,
            vec!["env:TAXSIFT_INGEST_ASSEMBLY_KEY".to_string()]
        ),
        other => panic!("AssemblyKeyMissing가 아니다: {other:?}"),
    }
}

#[test]
fn missing_config_file_means_missing_assembly_key() {
    let dir = tempfile::tempdir().unwrap();
    let missing_file = dir.path().join("config.json");

    let err = resolve_assembly_key(vars(&[]), Some(&missing_file)).unwrap_err();

    assert!(matches!(err, Error::AssemblyKeyMissing { .. }), "{err:?}");
}

#[test]
fn empty_assembly_key_in_config_file_is_treated_as_missing() {
    let file = config_file(r#"{"assembly": {"key": ""}}"#);

    let err = resolve_assembly_key(vars(&[]), Some(file.path())).unwrap_err();

    assert!(matches!(err, Error::AssemblyKeyMissing { .. }), "{err:?}");
}

#[test]
fn malformed_assembly_section_is_unreadable_without_leaking_the_value() {
    for content in [
        r#"{"assembly": {"key": "secret-key""#,
        r#"{"assembly": "secret-key"}"#,
    ] {
        let file = config_file(content);

        let err = resolve_assembly_key(vars(&[]), Some(file.path())).unwrap_err();

        assert_eq!(err.code(), "config_missing");
        assert!(matches!(err, Error::ConfigUnreadable { .. }), "{err:?}");
        assert!(!err.to_string().contains("secret-key"), "Display: {err}");
        assert!(!format!("{err:?}").contains("secret-key"), "Debug: {err:?}");
    }
}

#[test]
fn a_malformed_law_section_does_not_block_the_assembly_key() {
    let file = config_file(r#"{"law": "not-an-object", "assembly": {"key": "file-key"}}"#);

    let key = resolve_assembly_key(vars(&[]), Some(file.path())).unwrap();

    assert_eq!(key.expose(), "file-key");
}

#[test]
fn assembly_key_debug_output_hides_the_key() {
    let key =
        resolve_assembly_key(vars(&[("TAXSIFT_INGEST_ASSEMBLY_KEY", "secret-key")]), None).unwrap();

    assert!(!format!("{key:?}").contains("secret-key"));
}

#[test]
fn missing_assembly_key_message_names_the_assembly_key() {
    let err = resolve_assembly_key(vars(&[]), None).unwrap_err();

    assert!(err.to_string().contains("열린국회정보"), "{err}");
}

#[test]
fn unix_config_path_is_under_home_dot_config() {
    let path = default_config_path(Platform::Unix, vars(&[("HOME", "/home/agent")]));

    assert_eq!(
        path,
        Some(PathBuf::from(
            "/home/agent/.config/taxsift-ingest/config.json"
        ))
    );
}

#[test]
fn windows_config_path_is_under_appdata() {
    let path = default_config_path(
        Platform::Windows,
        vars(&[("APPDATA", r"C:\Users\agent\AppData\Roaming")]),
    );

    assert_eq!(
        path,
        Some(
            PathBuf::from(r"C:\Users\agent\AppData\Roaming")
                .join("taxsift-ingest")
                .join("config.json")
        )
    );
}

#[test]
fn config_path_is_none_when_home_is_unset() {
    assert_eq!(default_config_path(Platform::Unix, vars(&[])), None);
}

// ---------- 캐시 폴더 ----------

#[test]
fn cache_dir_env_var_wins_on_every_platform() {
    for platform in [Platform::MacOs, Platform::Unix, Platform::Windows] {
        let dir = resolve_cache_dir(
            platform,
            vars(&[
                (CACHE_DIR_ENV, "/tmp/agent-cache"),
                ("HOME", "/home/agent"),
                ("XDG_CACHE_HOME", "/xdg"),
                ("LOCALAPPDATA", "C:\\Local"),
            ]),
        );
        // 환경 변수 경로는 실행 중인 OS 기준 절대 경로로 바꾼다(Windows에서 `/tmp/..`는 현재 드라이브의 `\tmp\..`).
        let expected = std::path::absolute("/tmp/agent-cache").unwrap();
        assert_eq!(dir, Some(expected), "{platform:?}");
    }
}

#[test]
fn empty_cache_dir_env_var_is_treated_as_unset() {
    let dir = resolve_cache_dir(
        Platform::MacOs,
        vars(&[(CACHE_DIR_ENV, ""), ("HOME", "/Users/agent")]),
    );
    assert_eq!(
        dir,
        Some(PathBuf::from("/Users/agent/Library/Caches/taxsift-ingest"))
    );
}

#[test]
fn macos_default_is_library_caches_under_home() {
    let dir = resolve_cache_dir(Platform::MacOs, vars(&[("HOME", "/Users/agent")]));
    assert_eq!(
        dir,
        Some(PathBuf::from("/Users/agent/Library/Caches/taxsift-ingest"))
    );
}

#[test]
fn linux_default_uses_xdg_cache_home_when_set() {
    let dir = resolve_cache_dir(
        Platform::Unix,
        vars(&[("XDG_CACHE_HOME", "/xdg"), ("HOME", "/home/agent")]),
    );
    assert_eq!(dir, Some(PathBuf::from("/xdg/taxsift-ingest")));
}

#[test]
fn linux_default_falls_back_to_dot_cache_under_home() {
    let dir = resolve_cache_dir(Platform::Unix, vars(&[("HOME", "/home/agent")]));
    assert_eq!(
        dir,
        Some(PathBuf::from("/home/agent/.cache/taxsift-ingest"))
    );
    let empty_xdg = resolve_cache_dir(
        Platform::Unix,
        vars(&[("XDG_CACHE_HOME", ""), ("HOME", "/home/agent")]),
    );
    assert_eq!(empty_xdg, dir, "빈 XDG_CACHE_HOME은 없는 것으로 본다");
}

#[test]
fn windows_default_is_under_local_app_data() {
    let dir = resolve_cache_dir(
        Platform::Windows,
        vars(&[("LOCALAPPDATA", "C:\\Users\\agent\\AppData\\Local")]),
    );
    assert_eq!(
        dir,
        Some(PathBuf::from("C:\\Users\\agent\\AppData\\Local").join("taxsift-ingest"))
    );
}

#[test]
fn no_variables_means_no_cache_dir() {
    for platform in [Platform::MacOs, Platform::Unix, Platform::Windows] {
        assert_eq!(resolve_cache_dir(platform, vars(&[])), None, "{platform:?}");
    }
}

#[test]
fn macos_config_file_path_matches_the_unix_one() {
    let vars_home = vars(&[("HOME", "/Users/agent")]);
    assert_eq!(
        default_config_path(Platform::MacOs, vars_home),
        Some(PathBuf::from(
            "/Users/agent/.config/taxsift-ingest/config.json"
        ))
    );
}

#[test]
fn a_relative_cache_dir_env_var_is_resolved_against_the_current_directory() {
    let dir = resolve_cache_dir(Platform::Unix, vars(&[(CACHE_DIR_ENV, "agent-cache")])).unwrap();
    assert!(dir.is_absolute(), "{}", dir.display());
    assert_eq!(dir, std::env::current_dir().unwrap().join("agent-cache"));
}

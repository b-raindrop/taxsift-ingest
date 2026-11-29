//! 설정 읽기. 국가법령정보 인증키(`LAW_OC`)와 열린국회정보 인증키(#74)를 정해진 순서로 찾는다.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::Error;

/// 국가법령정보 인증키. 값이 로그나 오류에 섞이지 않도록 `Debug`는 값을 가린다.
#[derive(Clone, PartialEq, Eq)]
pub struct LawOc(String);

impl LawOc {
    /// 요청 URL을 만들 때만 쓴다. 이 값을 출력하거나 기록하지 않는다.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for LawOc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LawOc(***)")
    }
}

/// 열린국회정보 인증키(#74). 값이 로그나 오류에 섞이지 않도록 `Debug`는 값을 가린다.
#[derive(Clone, PartialEq, Eq)]
pub struct AssemblyKey(String);

impl AssemblyKey {
    /// 요청의 `KEY` 값을 만들 때만 쓴다. 이 값을 출력하거나 기록하지 않는다.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for AssemblyKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AssemblyKey(***)")
    }
}

/// 열린국회정보 인증키를 담는 환경 변수.
pub const ASSEMBLY_KEY_ENV: &str = "TAXSIFT_INGEST_ASSEMBLY_KEY";

/// `TAXSIFT_INGEST_ASSEMBLY_KEY` → 설정 파일의 `assembly.key` 순서로 인증키를 찾는다(AGENTS.md).
pub fn resolve_assembly_key(
    var: impl Fn(&str) -> Option<String>,
    config_file: Option<&Path>,
) -> Result<AssemblyKey, Error> {
    if let Some(value) = var(ASSEMBLY_KEY_ENV).filter(|v| !v.is_empty()) {
        return Ok(AssemblyKey(value));
    }
    if let Some(path) = config_file
        && let Some(file) = read_config_file::<AssemblyConfigFile>(path)?
        && let Some(value) = file
            .assembly
            .and_then(|section| section.key)
            .filter(|v| !v.is_empty())
    {
        return Ok(AssemblyKey(value));
    }
    let mut sources_checked = vec![format!("env:{ASSEMBLY_KEY_ENV}")];
    if let Some(path) = config_file {
        sources_checked.push(format!("file:{}#assembly.key", path.display()));
    }
    Err(Error::AssemblyKeyMissing { sources_checked })
}

/// 설정 파일·캐시 위치 규칙이 갈리는 플랫폼 구분.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// Linux 같은 XDG 계열.
    Unix,
    MacOs,
    Windows,
}

/// 사용자 설정 파일 경로. 경로를 만들 환경 변수가 없으면 `None`.
pub fn default_config_path(
    platform: Platform,
    var: impl Fn(&str) -> Option<String>,
) -> Option<PathBuf> {
    let (base_var, under_base): (&str, &[&str]) = match platform {
        Platform::Unix | Platform::MacOs => ("HOME", &[".config", "taxsift-ingest", "config.json"]),
        Platform::Windows => ("APPDATA", &["taxsift-ingest", "config.json"]),
    };
    let base = var(base_var).filter(|v| !v.is_empty())?;
    Some(
        under_base
            .iter()
            .fold(PathBuf::from(base), |path, part| path.join(part)),
    )
}

/// 캐시 폴더를 직접 정하는 환경 변수.
pub const CACHE_DIR_ENV: &str = "TAXSIFT_INGEST_CACHE_DIR";

/// 캐시 폴더. `TAXSIFT_INGEST_CACHE_DIR`이 있으면 그 값, 없으면 플랫폼 기본 위치.
/// 환경 변수의 상대 경로는 현재 작업 폴더 기준 절대 경로로 바꾼다(출력의 `path`가 늘 절대 경로가 되게).
/// 위치를 만들 환경 변수가 없거나 현재 폴더를 알 수 없으면 `None`이고, 그때는 캐시 없이 동작한다.
pub fn resolve_cache_dir(
    platform: Platform,
    var: impl Fn(&str) -> Option<String>,
) -> Option<PathBuf> {
    let set = |name: &str| var(name).filter(|v| !v.is_empty());
    if let Some(dir) = set(CACHE_DIR_ENV) {
        return std::path::absolute(dir).ok();
    }
    let app = "taxsift-ingest";
    match platform {
        Platform::MacOs => Some(
            PathBuf::from(set("HOME")?)
                .join("Library")
                .join("Caches")
                .join(app),
        ),
        Platform::Unix => Some(match set("XDG_CACHE_HOME") {
            Some(xdg) => PathBuf::from(xdg).join(app),
            None => PathBuf::from(set("HOME")?).join(".cache").join(app),
        }),
        Platform::Windows => Some(PathBuf::from(set("LOCALAPPDATA")?).join(app)),
    }
}

/// `TAXSIFT_INGEST_LAW_OC` → `LAW_OC` → 설정 파일의 `law.oc` 순서로 인증키를 찾는다.
pub fn resolve_law_oc(
    var: impl Fn(&str) -> Option<String>,
    config_file: Option<&Path>,
) -> Result<LawOc, Error> {
    for name in ["TAXSIFT_INGEST_LAW_OC", "LAW_OC"] {
        if let Some(value) = var(name).filter(|v| !v.is_empty()) {
            return Ok(LawOc(value));
        }
    }
    if let Some(path) = config_file
        && let Some(file) = read_config_file::<ConfigFile>(path)?
        && let Some(value) = file.law.and_then(|law| law.oc).filter(|v| !v.is_empty())
    {
        return Ok(LawOc(value));
    }
    let mut sources_checked = vec![
        "env:TAXSIFT_INGEST_LAW_OC".to_string(),
        "env:LAW_OC".to_string(),
    ];
    if let Some(path) = config_file {
        sources_checked.push(format!("file:{}#law.oc", path.display()));
    }
    Err(Error::ConfigMissing { sources_checked })
}

#[derive(serde::Deserialize)]
struct ConfigFile {
    law: Option<LawSection>,
}

#[derive(serde::Deserialize)]
struct LawSection {
    oc: Option<String>,
}

/// 열린국회정보 인증키만 읽는 설정 파일 모양. 다른 절(`law` 등)은 읽지 않아 그쪽 형식이 틀려도 막히지 않는다.
#[derive(serde::Deserialize)]
struct AssemblyConfigFile {
    assembly: Option<AssemblySection>,
}

#[derive(serde::Deserialize)]
struct AssemblySection {
    key: Option<String>,
}

/// 파일이 없으면 `None`. 그 밖의 읽기·해석 실패는 `ConfigUnreadable`이다.
/// 오류 사유에는 파일 내용을 넣지 않는다. serde 오류 문구는 입력값을 담을 수 있어서 위치와 분류만 남긴다.
fn read_config_file<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, Error> {
    let unreadable = |reason: String| Error::ConfigUnreadable {
        path: path.to_path_buf(),
        reason,
    };
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(unreadable(format!("읽기 실패({:?})", e.kind()))),
    };
    serde_json::from_str(&text).map(Some).map_err(|e| {
        unreadable(format!(
            "JSON 해석 실패({:?}, {}행 {}열)",
            e.classify(),
            e.line(),
            e.column()
        ))
    })
}

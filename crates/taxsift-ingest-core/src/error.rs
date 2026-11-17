//! core 오류. 원인 코드는 docs/architecture/output-contract.md 8절의 값을 쓴다.

use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// 인증키를 어디에서도 찾지 못했다. `sources_checked`는 찾아본 위치이고 키 값은 넣지 않는다.
    #[error("국가법령정보 인증키(OC)를 찾지 못했다")]
    ConfigMissing { sources_checked: Vec<String> },
    /// 설정 파일이 있지만 읽거나 해석하지 못했다.
    #[error("설정 파일을 읽지 못했다: {path}: {reason}")]
    ConfigUnreadable { path: PathBuf, reason: String },
}

impl Error {
    /// 출력 계약의 `error.code`.
    pub fn code(&self) -> &'static str {
        match self {
            Error::ConfigMissing { .. } | Error::ConfigUnreadable { .. } => "config_missing",
        }
    }
}

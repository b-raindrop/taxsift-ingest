//! core 오류. 원인 코드는 docs/architecture/output-contract.md 8절의 값을 쓴다.
//! 오류 문구와 필드에는 인증키(OC, 열린국회정보 KEY)와 원천 응답 본문을 넣지 않는다.

use std::path::PathBuf;

use crate::assembly::BillUnsupportedReason;
use crate::http::TransportError;
use crate::law::{CaseItem, CaseType};
use crate::model::Source;
use crate::nts::{AdminRuleType, Candidate, CheckedCollection, Group};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// 인증키를 어디에서도 찾지 못했다. `sources_checked`는 찾아본 위치이고 키 값은 넣지 않는다.
    #[error("국가법령정보 인증키(OC)를 찾지 못했다")]
    ConfigMissing { sources_checked: Vec<String> },
    /// 설정 파일이 있지만 읽거나 해석하지 못했다.
    #[error("설정 파일을 읽지 못했다: {path}: {reason}")]
    ConfigUnreadable { path: PathBuf, reason: String },
    /// 열린국회정보 인증키를 어디에서도 찾지 못했다(#74). `sources_checked`는 찾아본 위치이고 키 값은 넣지 않는다.
    #[error("열린국회정보 인증키를 찾지 못했다")]
    AssemblyKeyMissing { sources_checked: Vec<String> },
    /// 응답을 받은 뒤에야 알 수 있는 입력 오류(예: 본문 길이를 넘는 offset).
    #[error("{argument} 값 {value}을(를) 쓸 수 없다: {reason}")]
    InvalidArgument {
        argument: &'static str,
        value: String,
        reason: String,
    },
    #[error("{target}을(를) 찾지 못했다")]
    NotFound { target: NotFoundTarget },
    /// 문서번호가 해당 그룹에서 2건 이상과 일치한다. `complete`는 그 컬렉션을 끝까지 확인했는지다.
    #[error("문서번호 {number}와 일치하는 문서가 {}건 이상이다", candidates.len())]
    Ambiguous {
        number: String,
        complete: bool,
        candidates: Vec<Candidate>,
    },
    /// 문서는 있지만 요청한 그룹이 아니라 다른 그룹의 자료다.
    #[error("문서가 요청한 그룹이 아니라 다른 그룹에 있다")]
    TypeMismatch {
        expected_group: Group,
        actual_group: Group,
        candidates: Vec<Candidate>,
    },
    /// 확인 한도에 걸려 문서번호의 유일성이나 부재를 확정하지 못했다.
    #[error("문서번호 {number}를 확인 한도 안에서 확정하지 못했다")]
    LookupIncomplete {
        number: String,
        checked: Vec<CheckedCollection>,
        candidates: Vec<Candidate>,
    },
    /// 사건번호가 해당 `case` 유형에서 2건 이상과 일치한다. `complete`는 원천 `totalCnt`만큼 받았는지다.
    #[error("사건번호 {number}와 일치하는 판결·결정이 {}건 이상이다", candidates.len())]
    CaseAmbiguous {
        number: String,
        complete: bool,
        candidates: Vec<CaseItem>,
    },
    /// 확인 한도에 걸려 사건번호의 유일성이나 부재를 확정하지 못했다. `collection`은 `prec` 또는 `detc`다.
    #[error("사건번호 {number}를 확인 한도 안에서 확정하지 못했다")]
    CaseLookupIncomplete {
        number: String,
        collection: &'static str,
        rows: u64,
        candidates: Vec<CaseItem>,
    },
    /// 법령 인증 실패(OC 또는 IP 미등록, law-interface.md 10절).
    #[error("국가법령정보 사용자 검증에 실패했다")]
    SourceAuth {
        source_result: String,
        source_message: Option<String>,
    },
    /// 원천이 실패를 알렸다.
    #[error("{}이(가) 실패를 알렸다", system.as_str())]
    SourceError {
        system: Source,
        source_message: Option<String>,
    },
    /// 열린국회정보 인증 오류(`ERROR-290` 인증키 무효, `ERROR-990` 인증서 폐기, `INFO-300` 사용 제한, #74).
    #[error("열린국회정보 인증키를 쓸 수 없다({source_result})")]
    AssemblyAuth {
        source_result: String,
        source_message: Option<String>,
    },
    /// 열린국회정보가 그 밖의 `ERROR-*`로 실패를 알렸다(#74). `source_result`는 원천 코드다.
    #[error("열린국회정보가 실패를 알렸다({source_result})")]
    AssemblySourceError {
        source_result: String,
        source_message: Option<String>,
    },
    /// `bill get`의 의안을 이 프로그램이 다루지 않는다(#74, cli-spec.md 8절 "의안").
    #[error("의안 {id}은(는) 지원하지 않는다({reason})")]
    BillUnsupported {
        id: String,
        reason: BillUnsupportedReason,
    },
    /// 원천 응답이 예상한 형식이 아니다.
    #[error("{} 응답 형식이 예상과 다르다({reason:?})", system.as_str())]
    SourceFormat {
        system: Source,
        http_status: Option<u16>,
        content_type: Option<String>,
        reason: FormatReason,
    },
    #[error("{}에 연결하지 못했다({reason})", system.as_str())]
    Network {
        system: Source,
        reason: TransportError,
    },
}

/// `not_found`의 대상. 출력 계약 `details.target`과 찾은 값.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotFoundTarget {
    #[error("문서 {id}")]
    Document { id: String },
    #[error("문서번호 {number}")]
    DocumentNumber { number: String },
    #[error("법령 {law_id}")]
    Law { law_id: String },
    #[error("법령 {law_id}의 조문 {article}")]
    Article { law_id: String, article: String },
    #[error("법령 {law_id}의 {as_of} 기준 시행본")]
    Version { law_id: String, as_of: String },
    /// `case` 판례·헌재결정례를 일련번호(`--id`)로 찾지 못했다.
    #[error("판례·헌재결정례 {id}")]
    CaseId { case_type: CaseType, id: String },
    /// `case` 판례·헌재결정례를 사건번호(`--number`)로 찾지 못했다.
    #[error("판례·헌재결정례 사건번호 {number}")]
    CaseNumber { case_type: CaseType, number: String },
    /// `bill` 의안을 의안ID로 찾지 못했다(#74).
    #[error("의안 {id}")]
    Bill { id: String },
    /// `admrule get`의 연혁이 비어 규칙을 찾지 못했다(#106).
    #[error("국세청 행정규칙 {id}")]
    AdminRule {
        rule_type: AdminRuleType,
        id: String,
    },
    /// `admrule get --version`이 연혁에 없다(#106).
    #[error("국세청 행정규칙 {id}의 판 {version_id}")]
    AdminRuleVersion {
        rule_type: AdminRuleType,
        id: String,
        version_id: String,
    },
}

/// `source_format.reason`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatReason {
    /// 2xx가 아닌 HTTP 상태.
    HttpStatus,
    NotJson,
    UnexpectedStructure,
}

impl Error {
    /// 출력 계약의 `error.code`.
    pub fn code(&self) -> &'static str {
        match self {
            Error::ConfigMissing { .. }
            | Error::AssemblyKeyMissing { .. }
            | Error::ConfigUnreadable { .. } => "config_missing",
            Error::InvalidArgument { .. } => "invalid_argument",
            Error::NotFound { .. } => "not_found",
            Error::Ambiguous { .. } | Error::CaseAmbiguous { .. } => "ambiguous",
            Error::TypeMismatch { .. } => "type_mismatch",
            Error::LookupIncomplete { .. } | Error::CaseLookupIncomplete { .. } => {
                "lookup_incomplete"
            }
            Error::SourceAuth { .. } | Error::AssemblyAuth { .. } => "source_auth",
            Error::SourceError { .. } | Error::AssemblySourceError { .. } => "source_error",
            Error::SourceFormat { .. } => "source_format",
            Error::Network { .. } => "network",
            Error::BillUnsupported { .. } => "unsupported",
        }
    }
}

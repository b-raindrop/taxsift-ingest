//! 오류 출력(출력 계약 8·9절). core 오류와 clap 인자 오류를 같은 형태로 모은다.

use clap::error::{ContextKind, ContextValue, ErrorKind};
use serde_json::{Value, json};

use taxsift_ingest_core::assembly::{BillUnsupportedReason, MAX_ASSEMBLY, MIN_ASSEMBLY};
use taxsift_ingest_core::http::TransportError;
use taxsift_ingest_core::law::CaseItem;
use taxsift_ingest_core::model::Source;
use taxsift_ingest_core::nts::{AdminRuleType, Candidate, Document, Group, NtsType};
use taxsift_ingest_core::{Error, FormatReason, NotFoundTarget};

use crate::spec::{self, exit_info};

/// 출력 계약 `error` 객체의 내용.
#[derive(Debug, Clone)]
pub struct CliError {
    pub code: &'static str,
    pub message: String,
    pub hint: String,
    pub suggested_commands: Vec<String>,
    pub details: Value,
}

impl CliError {
    pub fn exit_code(&self) -> i32 {
        exit_info(self.code).0
    }

    /// stderr에 쓸 오류 JSON 문서.
    pub fn to_json(&self) -> Value {
        let (exit_code, retryable) = exit_info(self.code);
        json!({
            "schema_version": crate::SCHEMA_VERSION,
            "kind": "error",
            "error": {
                "code": self.code,
                "exit_code": exit_code,
                "retryable": retryable,
                "message": self.message,
                "hint": self.hint,
                "suggested_commands": self.suggested_commands,
                "details": self.details,
            }
        })
    }

    /// `--format text`의 오류 문장: 오류 한 줄과 힌트 한 줄. 메시지에는 인자와 원천 문구가 들어갈 수 있어
    /// 줄바꿈을 포함한 제어 문자를 모두 글자로 바꾼다.
    pub fn to_text(&self) -> String {
        use crate::text::escape_inline;
        format!(
            "오류({}): {}\n힌트: {}\n",
            self.code,
            escape_inline(&self.message),
            escape_inline(&self.hint)
        )
    }
}

fn context_strings(error: &clap::Error, kind: ContextKind) -> Vec<String> {
    match error.get(kind) {
        Some(ContextValue::String(s)) => vec![s.clone()],
        Some(ContextValue::Strings(v)) => v.clone(),
        _ => Vec::new(),
    }
}

/// `--limit <LIMIT>` 같은 clap 표기에서 인자 이름만 남긴다. 필수 그룹은 `<--id <ID>|--number <NUMBER>>` 꼴이다.
fn arg_name(raw: &str) -> &str {
    let raw = match raw.strip_prefix('<') {
        Some(rest) if rest.starts_with("--") => rest,
        _ => raw,
    };
    raw.split_whitespace().next().unwrap_or(raw)
}

const CAPABILITIES_HINT: &str =
    "`taxsift-ingest capabilities`로 명령과 인자의 형식, 허용 값을 확인한다.";

fn invalid_argument(
    argument: String,
    value: Option<String>,
    allowed_values: Vec<String>,
    message: String,
    hint: String,
) -> CliError {
    let mut details = json!({"argument": argument, "value": value});
    if !allowed_values.is_empty() {
        details["allowed_values"] = json!(allowed_values);
    }
    CliError {
        code: "invalid_argument",
        message,
        hint,
        suggested_commands: Vec::new(),
        details,
    }
}

/// 빠진 필수 옵션 하나가 값 목록을 가진 옵션이면 그 허용 값. clap은 빠진 인자의 허용 값을 오류에 담지 않아
/// 사용법 줄(`Usage: taxsift-ingest admrule search --type <TYPE> <QUERY>`)의 명령 이름으로 명령을 찾아 읽는다.
fn missing_allowed_values(error: &clap::Error, names: &[String]) -> Vec<String> {
    let [name] = names else {
        return Vec::new();
    };
    let Some(long) = name.strip_prefix("--") else {
        return Vec::new();
    };
    let usage = match error.get(ContextKind::Usage) {
        Some(ContextValue::StyledStr(usage)) => usage.to_string(),
        _ => return Vec::new(),
    };
    let mut command = crate::cli::command();
    for word in usage.split_whitespace().skip(2) {
        if let Some(sub) = command.find_subcommand(word) {
            command = sub.clone();
        }
    }
    command
        .get_arguments()
        .find(|arg| arg.get_long() == Some(long))
        .map(|arg| {
            arg.get_possible_values()
                .iter()
                .filter(|v| !v.is_hide_set())
                .map(|v| v.get_name().to_string())
                .collect()
        })
        .unwrap_or_default()
}

/// clap의 인자 오류를 `invalid_argument`로 옮긴다. 도움말·버전 표시는 호출자가 먼저 걸러야 한다.
pub fn from_clap(error: &clap::Error) -> CliError {
    let names: Vec<String> = context_strings(error, ContextKind::InvalidArg)
        .iter()
        .flat_map(|raw| raw.split('|'))
        .map(|raw| arg_name(raw).to_string())
        .collect();
    let argument = if names.is_empty() {
        None
    } else {
        Some(names.join("|"))
    };
    let value = context_strings(error, ContextKind::InvalidValue)
        .into_iter()
        .next();
    let allowed = context_strings(error, ContextKind::ValidValue);
    let shown = argument.clone().unwrap_or_else(|| "명령줄".to_string());
    match error.kind() {
        ErrorKind::UnknownArgument => invalid_argument(
            shown.clone(),
            None,
            Vec::new(),
            format!("모르는 옵션 {shown}을(를) 받을 수 없다."),
            CAPABILITIES_HINT.to_string(),
        ),
        ErrorKind::MissingRequiredArgument => {
            let allowed = missing_allowed_values(error, &names);
            let hint = if allowed.is_empty() {
                format!("{shown}을(를) 줘서 다시 실행한다. {CAPABILITIES_HINT}")
            } else {
                format!(
                    "{shown}을(를) 줘서 다시 실행한다. 허용 값: {}.",
                    allowed.join(", ")
                )
            };
            invalid_argument(
                shown.clone(),
                None,
                allowed,
                format!("필수 인자 {shown}이(가) 빠졌다."),
                hint,
            )
        }
        ErrorKind::ArgumentConflict => {
            let prior = context_strings(error, ContextKind::PriorArg)
                .iter()
                .map(|raw| arg_name(raw).to_string())
                .collect::<Vec<_>>()
                .join("|");
            invalid_argument(
                shown.clone(),
                value,
                Vec::new(),
                format!("{shown}은(는) {prior}와 함께 쓸 수 없다."),
                format!("둘 중 하나만 준다. {CAPABILITIES_HINT}"),
            )
        }
        ErrorKind::InvalidValue => {
            let hint = if allowed.is_empty() {
                CAPABILITIES_HINT.to_string()
            } else {
                format!("허용 값: {}.", allowed.join(", "))
            };
            let shown_value = value.clone().unwrap_or_default();
            invalid_argument(
                shown.clone(),
                value,
                allowed,
                format!("{shown} 값 {shown_value}을(를) 쓸 수 없다."),
                hint,
            )
        }
        ErrorKind::ValueValidation => {
            let shown_value = value.clone().unwrap_or_default();
            invalid_argument(
                shown.clone(),
                value,
                Vec::new(),
                format!("{shown} 값 {shown_value}의 형식이 틀렸다."),
                format!("정수 인자는 0 이상의 정수로 쓴다. {CAPABILITIES_HINT}"),
            )
        }
        ErrorKind::MissingSubcommand
        | ErrorKind::InvalidSubcommand
        | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => {
            let given = context_strings(error, ContextKind::InvalidSubcommand)
                .into_iter()
                .next();
            invalid_argument(
                "command".to_string(),
                given,
                Vec::new(),
                "실행할 명령이 없거나 틀렸다.".to_string(),
                format!("`taxsift-ingest --help`로 명령 목록을 본다. {CAPABILITIES_HINT}"),
            )
        }
        _ => invalid_argument(
            shown,
            value,
            Vec::new(),
            "명령줄 인자가 올바르지 않다.".to_string(),
            CAPABILITIES_HINT.to_string(),
        ),
    }
}

/// JSON만 내는 명령(`capabilities`, `cache clear`)에 `--format text`를 줬다(cli-spec.md 10절).
pub fn json_only(command: &str) -> CliError {
    CliError {
        code: "invalid_argument",
        message: format!("{command}는 --format text를 지원하지 않는다."),
        hint: "--format을 빼거나 json으로 준다. 사람이 읽는 설명은 --help가 맡는다.".to_string(),
        suggested_commands: vec![format!("taxsift-ingest {command}")],
        details: json!({"argument": "--format", "value": "text", "allowed_values": ["json"]}),
    }
}

/// 캐시를 읽지 않는 명령에 `--no-cache`를 줬다. 아무 일도 하지 않는 옵션은 무시하지 않고 거절한다.
/// 인자가 없는 명령(`cache clear`, `capabilities`)만 고친 명령을 추천한다. 인자가 있는 명령(법령)은
/// 원래 인자를 다시 만들 수 없어 반쪽짜리 명령을 추천하지 않는다.
pub fn no_cache_unused(command: &str) -> CliError {
    let runnable_without_args = matches!(command, "cache clear" | "capabilities");
    CliError {
        code: "invalid_argument",
        message: format!("{command}에는 --no-cache를 쓸 수 없다."),
        hint: "--no-cache는 캐시를 읽는 국세 명령(ruling, precedent, admrule)에서만 캐시를 건너뛴다. 법령(law), 판례·헌재결정례(case), 의안(bill)은 캐시하지 않아 늘 원천에서 읽는다. 이 명령에서는 빼고 다시 실행한다."
            .to_string(),
        suggested_commands: runnable_without_args
            .then(|| format!("taxsift-ingest {command}"))
            .into_iter()
            .collect(),
        details: json!({"argument": "--no-cache", "value": null}),
    }
}

/// 캐시 파일이 있는데 지우지 못했다(권한 등). 사용자가 정한 캐시 위치의 문제이므로 설정 오류로 알린다.
pub fn cache_unremovable(path: &std::path::Path, kind: std::io::ErrorKind) -> CliError {
    // 우리 표시가 없는 파일: 다른 프로그램의 파일일 수 있어 지우지 않았다.
    let (message, hint) = if kind == std::io::ErrorKind::InvalidData {
        (
            format!(
                "taxsift-ingest 캐시가 아니어서 지우지 않았다: {}.",
                path.display()
            ),
            "캐시 위치(TAXSIFT_INGEST_CACHE_DIR)가 맞는지 확인한다. 이 파일이 필요 없다는 것을 확인했으면 직접 지운다.",
        )
    } else {
        (
            format!("캐시 파일을 지우지 못했다: {}({kind:?}).", path.display()),
            "파일 권한을 확인하거나 TAXSIFT_INGEST_CACHE_DIR로 다른 폴더를 준다.",
        )
    };
    CliError {
        code: "config_missing",
        message,
        hint: hint.to_string(),
        suggested_commands: Vec::new(),
        details: json!({"sources_checked": [path.display().to_string()]}),
    }
}

/// 지원하지 않는 값. 구현 계획이 없으므로 출력의 `issue`는 `null`이다.
/// 지금은 `get`이 유형 표에 없는 문서구분 코드(예: 고시서면질의 `04`)를 받았을 때만 쓴다.
pub fn unsupported_argument(
    command: &str,
    argument: &str,
    value: &str,
    supported_values: &[&str],
    message: String,
) -> CliError {
    CliError {
        code: "unsupported",
        message,
        hint: format!(
            "구현 계획이 없다. 지금 쓸 수 있는 값: {}.",
            supported_values.join(", ")
        ),
        suggested_commands: Vec::new(),
        details: json!({
            "command": command,
            "argument": argument,
            "value": value,
            "issue": null,
            "supported_values": supported_values,
        }),
    }
}

/// `get`이 다른 그룹의 문서를 받았다. 맞는 그룹의 명령을 알려 준다.
pub fn type_mismatch(
    document: &Document,
    expected: Group,
    group: Group,
    nts_type: NtsType,
) -> CliError {
    let (expected, actual) = (group_name(expected), group_name(group));
    CliError {
        code: "type_mismatch",
        message: format!(
            "문서 {}은(는) {expected}이 아니라 {actual}({}) 자료다.",
            document.id,
            nts_type.name()
        ),
        hint: format!("{actual} 명령으로 조회한다."),
        suggested_commands: vec![format!("taxsift-ingest {actual} get --id {}", document.id)],
        details: json!({
            "expected_group": expected,
            "actual_group": actual,
            "candidates": [{
                "id": document.id,
                "document_number": document.document_number,
                "group": actual,
                "type": nts_type.as_str(),
                "type_code": document.type_code,
                "title": document.title,
                "produced_date": document.produced_date,
                "producing_org": document.producing_org,
            }],
        }),
    }
}

/// 명령 그룹 이름(`ruling`, `precedent`). 명령 이름과 출력의 `group`에 쓴다.
pub fn group_name(group: Group) -> &'static str {
    match group {
        Group::Ruling => "ruling",
        Group::Precedent => "precedent",
    }
}

/// core 오류를 출력 계약의 오류로 옮긴다. `command`는 오류가 난 명령 이름이다.
pub fn from_core(error: &Error, command: &str) -> CliError {
    match error {
        Error::InvalidArgument {
            argument,
            value,
            reason,
        } => invalid_from_core(error, command, argument, value, reason),
        Error::NotFound { target } => not_found(error, target),
        Error::AssemblyKeyMissing { sources_checked } => simple(
            error,
            "config_missing",
            "열린국회정보 인증키를 환경 변수 TAXSIFT_INGEST_ASSEMBLY_KEY나 설정 파일의 assembly.key에 설정한다. 키 값은 출력하지 않는다.",
            json!({"sources_checked": sources_checked}),
        ),
        Error::AssemblyAuth {
            source_result,
            source_message,
        } => simple(
            error,
            "source_auth",
            "열린국회정보 인증키가 발급된 키인지, 폐기되거나 사용이 제한되지 않았는지 확인한다.",
            json!({
                "source": Source::Assembly.as_str(),
                "source_result": source_result,
                "source_message": source_message,
            }),
        ),
        Error::AssemblySourceError {
            source_result,
            source_message,
        } => simple(
            error,
            "source_error",
            if source_result == "ERROR-337" {
                "열린국회정보의 일별 호출 한도를 넘었다. 다음 날 같은 명령을 다시 실행한다."
            } else {
                "잠시 뒤 같은 명령을 다시 실행한다. 계속되면 이슈로 보고한다."
            },
            json!({
                "source": Source::Assembly.as_str(),
                "source_message": source_message,
                "source_result": source_result,
            }),
        ),
        Error::BillUnsupported { id, reason } => simple(
            error,
            "unsupported",
            match reason {
                BillUnsupportedReason::AssemblyOutOfRange { .. } => {
                    "17~22대 의안만 지원한다. bill search --assembly 17~22로 찾은 의안의 id를 쓴다."
                }
                BillUnsupportedReason::NotInIntegratedApi => {
                    "본회의 수정안처럼 의안정보 통합 API에 없는 의안이다. 원안이나 대안을 bill search로 찾아 그 id를 쓴다."
                }
            },
            json!({
                "issue": null,
                "supported_values": (MIN_ASSEMBLY..=MAX_ASSEMBLY)
                    .map(|n| n.to_string())
                    .collect::<Vec<_>>(),
                "argument": "--id",
                "value": id,
            }),
        ),
        Error::ConfigMissing { sources_checked } => simple(
            error,
            "config_missing",
            "인증키를 아래 위치 중 한 곳에 설정한다. 키 값은 출력하지 않는다.",
            json!({"sources_checked": sources_checked}),
        ),
        Error::ConfigUnreadable { path, .. } => simple(
            error,
            "config_missing",
            "설정 파일을 고치거나 환경 변수로 인증키를 준다.",
            json!({"sources_checked": [path.display().to_string()]}),
        ),
        Error::SourceAuth {
            source_result,
            source_message,
        } => simple(
            error,
            "source_auth",
            "인증키(OC)와 서버 IP 등록 상태를 확인한다.",
            json!({
                "source": Source::Law.as_str(),
                "source_result": source_result,
                "source_message": source_message,
            }),
        ),
        Error::SourceError {
            system,
            source_message,
        } => simple(
            error,
            "source_error",
            "잠시 뒤 같은 명령을 다시 실행한다.",
            json!({"source": system.as_str(), "source_message": source_message}),
        ),
        Error::SourceFormat {
            system,
            http_status,
            content_type,
            reason,
        } => simple(
            error,
            "source_format",
            "잠시 뒤 다시 실행한다. 계속되면 이슈로 보고한다.",
            json!({
                "source": system.as_str(),
                "http_status": http_status,
                "content_type": content_type,
                "reason": match reason {
                    FormatReason::HttpStatus => "http_status",
                    FormatReason::NotJson => "not_json",
                    FormatReason::UnexpectedStructure => "unexpected_structure",
                },
            }),
        ),
        Error::Network { system, reason } => simple(
            error,
            "network",
            match (reason, system) {
                (TransportError::BudgetExceeded, Source::Nts) => {
                    "이미 받은 결과는 캐시에 남아 있다. 같은 명령을 다시 실행하면 더 적은 요청으로 끝난다."
                }
                // 법령·열린국회정보는 캐시하지 않으므로 다시 실행하면 처음부터 다시 요청한다.
                (TransportError::BudgetExceeded, Source::Law) => {
                    "한 번의 실행에서 요청 한도를 다 썼다. 잠시 뒤 같은 명령을 다시 실행한다(법령은 캐시하지 않아 처음부터 다시 요청한다)."
                }
                (TransportError::BudgetExceeded, Source::Assembly) => {
                    "한 번의 실행에서 요청 한도를 다 썼다. 잠시 뒤 같은 명령을 다시 실행한다(열린국회정보는 캐시하지 않아 처음부터 다시 요청한다)."
                }
                _ => "네트워크 연결을 확인하고 잠시 뒤 다시 실행한다.",
            },
            json!({
                "source": system.as_str(),
                "reason": match reason {
                    TransportError::Timeout => "timeout",
                    TransportError::Connect => "connect",
                    TransportError::Tls => "tls",
                    TransportError::BudgetExceeded => "budget_exceeded",
                },
            }),
        ),
        Error::Ambiguous {
            number,
            complete,
            candidates,
        } => with_candidates(
            error,
            "ambiguous",
            "첫 건을 고르지 않았다. 후보의 id로 다시 조회한다.",
            json!({"number": number, "complete": complete, "candidates": candidates}),
            candidates,
        ),
        Error::TypeMismatch {
            expected_group,
            actual_group,
            candidates,
        } => with_candidates(
            error,
            "type_mismatch",
            &format!("{} 명령으로 조회한다.", group_name(*actual_group)),
            json!({
                "expected_group": group_name(*expected_group),
                "actual_group": group_name(*actual_group),
                "candidates": candidates,
            }),
            candidates,
        ),
        Error::LookupIncomplete {
            number,
            checked,
            candidates,
        } => with_candidates(
            error,
            "lookup_incomplete",
            "후보가 맞으면 id로 조회한다. 아니면 search로 직접 찾는다.",
            json!({"number": number, "checked": checked, "candidates": candidates}),
            candidates,
        ),
        Error::CaseAmbiguous {
            number,
            complete,
            candidates,
        } => with_commands(
            error,
            "ambiguous",
            "첫 건을 고르지 않았다. 후보의 id로 다시 조회한다.",
            json!({"number": number, "complete": complete, "candidates": candidates}),
            case_commands(candidates),
        ),
        Error::CaseLookupIncomplete {
            number,
            collection,
            rows,
            candidates,
        } => with_commands(
            error,
            "lookup_incomplete",
            "후보가 맞으면 id로 조회한다. 아니면 search로 직접 찾는다.",
            json!({
                "number": number,
                "checked": [{"collection": collection, "rows": rows, "complete": false}],
                "candidates": candidates,
            }),
            case_commands(candidates),
        ),
    }
}

/// 사건번호를 찾는 `case search` 명령. `-`로 시작하는 값은 옵션으로 읽히므로 `--` 뒤 맨 끝에 둔다.
fn case_search_command(case_type: &str, number: &str) -> String {
    let quoted = crate::commands::shell_quote(number);
    if number.starts_with('-') {
        format!("taxsift-ingest case search --type {case_type} -- {quoted}")
    } else {
        format!("taxsift-ingest case search {quoted} --type {case_type}")
    }
}

/// 후보마다 `case get --type <유형> --id <id>`.
fn case_commands(candidates: &[CaseItem]) -> Vec<String> {
    candidates
        .iter()
        .map(|c| {
            format!(
                "taxsift-ingest case get --type {} --id {}",
                c.case_type.as_str(),
                c.id
            )
        })
        .collect()
}

/// 설명과 고칠 방법만 있고 실행할 명령은 없는 오류.
fn simple(error: &Error, code: &'static str, hint: &str, details: Value) -> CliError {
    CliError {
        code,
        message: format!("{error}."),
        hint: hint.to_string(),
        suggested_commands: Vec::new(),
        details,
    }
}

/// 후보가 있는 오류. 후보마다 `get --id` 명령을 붙인다.
fn with_candidates(
    error: &Error,
    code: &'static str,
    hint: &str,
    details: Value,
    candidates: &[Candidate],
) -> CliError {
    let commands = candidates
        .iter()
        .map(|c| format!("taxsift-ingest {} get --id {}", group_name(c.group), c.id))
        .collect();
    with_commands(error, code, hint, details, commands)
}

/// 실행할 명령 목록이 있는 오류.
fn with_commands(
    error: &Error,
    code: &'static str,
    hint: &str,
    details: Value,
    suggested_commands: Vec<String>,
) -> CliError {
    CliError {
        code,
        message: format!("{error}."),
        hint: hint.to_string(),
        suggested_commands,
        details,
    }
}

fn not_found(error: &Error, target: &NotFoundTarget) -> CliError {
    let details = match target {
        NotFoundTarget::Document { id } => json!({"target": "document", "id": id}),
        NotFoundTarget::Bill { id } => json!({"target": "bill", "id": id}),
        NotFoundTarget::Law { law_id } => json!({"target": "law", "law_id": law_id}),
        NotFoundTarget::Article { law_id, article } => {
            json!({"target": "article", "law_id": law_id, "article": article})
        }
        NotFoundTarget::Version { law_id, as_of } => {
            json!({"target": "version", "law_id": law_id, "as_of": as_of})
        }
        NotFoundTarget::DocumentNumber { number } => {
            json!({"target": "document", "number": number})
        }
        NotFoundTarget::CaseId { id, .. } => json!({"target": "case", "id": id}),
        NotFoundTarget::CaseNumber { number, .. } => json!({"target": "case", "number": number}),
        NotFoundTarget::AdminRule { id, .. } => json!({"target": "admin_rule", "id": id}),
        NotFoundTarget::AdminRuleVersion { id, version_id, .. } => {
            json!({"target": "version", "id": id, "version_id": version_id})
        }
    };
    let (hint, suggested_commands) = match target {
        NotFoundTarget::CaseNumber { case_type, number } => (
            "사건번호는 법원·재판소 이름 없이 2021두55364처럼 준다. 대법원 2021두55364처럼 이름을 붙이면 일치하지 않는다. search로 사건번호를 확인한다.".to_string(),
            vec![case_search_command(case_type.as_str(), number)],
        ),
        NotFoundTarget::CaseId { .. } => (
            "case search나 사건번호(--number)로 일련번호를 다시 찾는다. 국세법령정보시스템 출처 행의 일련번호는 본문이 없다.".to_string(),
            Vec::new(),
        ),
        NotFoundTarget::Bill { .. } => (
            "bill search로 의안을 다시 찾아 결과의 id를 쓴다.".to_string(),
            Vec::new(),
        ),
        // 원천은 없는 ID와 유형을 틀린 요청에 같은 빈 연혁을 준다. 다른 유형으로 다시 불러 본다.
        NotFoundTarget::AdminRule { rule_type, id } => {
            let other = other_admin_rule_type(*rule_type);
            (
                format!(
                    "행정규칙 ID가 없거나 --type이 틀렸을 수 있다. 원천은 둘을 구분하지 않는다. --type {other}로 다시 조회하거나, admrule search로 id와 유형을 다시 찾는다."
                ),
                vec![admrule_get_command(other, id)],
            )
        }
        NotFoundTarget::AdminRuleVersion { rule_type, id, .. } => (
            "--version을 빼고 조회하면 출력의 versions에 이 규칙의 판 ID 목록이 나온다. 그 id 중 하나를 --version에 쓴다.".to_string(),
            vec![admrule_get_command(rule_type.as_str(), id)],
        ),
        _ => (
            "검색으로 문서를 다시 찾아 결과의 id를 쓴다.".to_string(),
            Vec::new(),
        ),
    };
    CliError {
        code: "not_found",
        message: format!("{error}."),
        hint,
        suggested_commands,
        details,
    }
}

/// 행정규칙 `--type`의 다른 값.
fn other_admin_rule_type(rule_type: AdminRuleType) -> &'static str {
    match rule_type {
        AdminRuleType::Notice => AdminRuleType::Directive.as_str(),
        AdminRuleType::Directive => AdminRuleType::Notice.as_str(),
    }
}

fn admrule_get_command(rule_type: &str, id: &str) -> String {
    format!("taxsift-ingest admrule get --type {rule_type} --id {id}")
}

/// 범위가 있는 인자는 허용 범위를, 날짜 인자는 형식을 details에 넣는다. hint는 실제 원인을 말한다:
/// 값이 범위 밖이거나 날짜 모양이 틀렸을 때만 범위·형식을 안내하고, 그 밖에는 core가 준 이유를 쓴다
/// (본문 길이를 넘는 `--offset`, `--to`보다 늦은 `--from`, 달력에 없는 날짜).
fn invalid_from_core(
    error: &Error,
    command: &str,
    argument: &str,
    value: &str,
    reason: &str,
) -> CliError {
    let (min, max) = spec::limits(command, argument);
    let is_date = spec::is_date_arg(argument);
    let mut details = json!({"argument": argument, "value": value});
    if let Some(min) = min {
        details["min"] = json!(min);
    }
    if let Some(max) = max {
        details["max"] = json!(max);
    }
    if is_date {
        details["expected_format"] = json!("YYYY-MM-DD");
    }
    // 숫자가 아니면(검색어 길이 등) 범위 위반으로 본다.
    let out_of_range = value.parse::<i64>().map_or(true, |v| {
        min.is_some_and(|m| v < m) || max.is_some_and(|m| v > m)
    });
    let hint = match (min, max) {
        // core가 준 이유에 어긴 범위(글자 수 또는 개수)가 적혀 있다.
        _ if argument == "--exclude" => format!("{argument} {value}: {reason}."),
        (Some(min), Some(max)) if out_of_range => {
            format!("{argument}은(는) {min} 이상 {max} 이하여야 한다.")
        }
        (Some(min), None) if out_of_range => format!("{argument}은(는) {min} 이상이어야 한다."),
        _ if is_date && !is_date_shaped(value) => {
            format!("{argument}은(는) 달력에 있는 날짜를 YYYY-MM-DD 형식으로 쓴다.")
        }
        // 그 밖에는 core가 준 이유가 실제 원인이다(법령ID·조문의 허용 형식, 날짜 순서, --date-field 조합 등).
        _ => format!("{argument} {value}: {reason}."),
    };
    CliError {
        code: "invalid_argument",
        message: error.to_string(),
        hint,
        suggested_commands: Vec::new(),
        details,
    }
}

/// `YYYY-MM-DD` 모양인지만 본다. 달력에 있는 날짜인지는 core가 판단한다.
fn is_date_shaped(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 10
        && bytes.iter().enumerate().all(|(i, b)| match i {
            4 | 7 => *b == b'-',
            _ => b.is_ascii_digit(),
        })
}

#[cfg(test)]
mod tests {
    //! `run`으로는 닿지 않는 core 오류(법령 명령 전용)의 출력 변환. `law` 명령을 연결하기 전까지 여기서 확인한다.

    use std::path::PathBuf;

    use serde_json::{Value, json};

    use taxsift_ingest_core::law::CaseType;
    use taxsift_ingest_core::nts::CheckedCollection;

    use super::*;

    fn assert_schema_valid(document: &Value) {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/architecture/schemas/output.schema.json");
        let schema: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let validator = jsonschema::draft202012::new(&schema).unwrap();
        let errors: Vec<String> = validator
            .iter_errors(document)
            .map(|e| e.to_string())
            .collect();
        assert!(errors.is_empty(), "{errors:?}\n{document}");
    }

    #[test]
    fn config_missing_is_exit_three_and_lists_places_checked() {
        let error = from_core(
            &Error::ConfigMissing {
                sources_checked: vec!["TAXSIFT_INGEST_LAW_OC".into(), "LAW_OC".into()],
            },
            "law search",
        );
        let document = error.to_json();
        assert_schema_valid(&document);
        assert_eq!(error.exit_code(), 3);
        assert_eq!(document["error"]["code"], "config_missing");
        assert_eq!(document["error"]["retryable"], false);
        assert_eq!(
            document["error"]["details"],
            json!({"sources_checked": ["TAXSIFT_INGEST_LAW_OC", "LAW_OC"]})
        );
    }

    #[test]
    fn unreadable_config_file_is_config_missing_naming_the_path() {
        let error = from_core(
            &Error::ConfigUnreadable {
                path: PathBuf::from("/home/u/.config/taxsift-ingest/config.json"),
                reason: "잘못된 JSON".into(),
            },
            "law search",
        );
        let document = error.to_json();
        assert_schema_valid(&document);
        assert_eq!(error.exit_code(), 3);
        assert_eq!(
            document["error"]["details"],
            json!({"sources_checked": ["/home/u/.config/taxsift-ingest/config.json"]})
        );
    }

    #[test]
    fn source_auth_is_exit_six_with_source_result_and_message() {
        let error = from_core(
            &Error::SourceAuth {
                source_result: "사용자 정보 검증에 실패하였습니다.".into(),
                source_message: Some("IP주소 확인".into()),
            },
            "law search",
        );
        let document = error.to_json();
        assert_schema_valid(&document);
        assert_eq!(error.exit_code(), 6);
        assert_eq!(document["error"]["retryable"], false);
        assert_eq!(
            document["error"]["details"],
            json!({
                "source": "law.go.kr",
                "source_result": "사용자 정보 검증에 실패하였습니다.",
                "source_message": "IP주소 확인"
            })
        );
    }

    // ---------- 문서번호 조회(#7b) 오류 ----------

    fn candidate(id: &str, group: Group, nts_type: NtsType) -> Candidate {
        Candidate {
            id: id.into(),
            document_number: "서면-2025-법규재산-4289".into(),
            group,
            nts_type: Some(nts_type),
            type_code: nts_type.code().into(),
            title: "제목".into(),
            produced_date: taxsift_ingest_core::model::DateValue::from_source("20261029"),
            producing_org: None,
        }
    }

    #[test]
    fn ambiguous_is_exit_five_with_candidates_and_get_by_id_commands() {
        let error = from_core(
            &Error::Ambiguous {
                number: "서면-2025-법규재산-4289".into(),
                complete: true,
                candidates: vec![
                    candidate("200000000000000001", Group::Ruling, NtsType::Inquiry),
                    candidate("200000000000000002", Group::Ruling, NtsType::Inquiry),
                ],
            },
            "ruling get",
        );
        let document = error.to_json();
        assert_schema_valid(&document);
        assert_eq!(error.exit_code(), 5);
        assert_eq!(document["error"]["code"], "ambiguous");
        assert_eq!(document["error"]["details"]["complete"], true);
        assert_eq!(
            document["error"]["suggested_commands"],
            json!([
                "taxsift-ingest ruling get --id 200000000000000001",
                "taxsift-ingest ruling get --id 200000000000000002"
            ])
        );
    }

    #[test]
    fn lookup_type_mismatch_suggests_the_other_group_command() {
        let error = from_core(
            &Error::TypeMismatch {
                expected_group: Group::Ruling,
                actual_group: Group::Precedent,
                candidates: vec![candidate(
                    "200000000000023931",
                    Group::Precedent,
                    NtsType::Tribunal,
                )],
            },
            "ruling get",
        );
        let document = error.to_json();
        assert_schema_valid(&document);
        assert_eq!(error.exit_code(), 5);
        assert_eq!(document["error"]["details"]["expected_group"], "ruling");
        assert_eq!(document["error"]["details"]["actual_group"], "precedent");
        assert_eq!(
            document["error"]["suggested_commands"],
            json!(["taxsift-ingest precedent get --id 200000000000023931"])
        );
    }

    #[test]
    fn lookup_incomplete_lists_checked_collections_and_candidate_commands() {
        let error = from_core(
            &Error::LookupIncomplete {
                number: "서면-2025-법규재산-4289".into(),
                checked: vec![CheckedCollection {
                    collection: Group::Ruling,
                    rows: 100,
                    complete: false,
                }],
                candidates: vec![candidate(
                    "200000000000024072",
                    Group::Ruling,
                    NtsType::Inquiry,
                )],
            },
            "ruling get",
        );
        let document = error.to_json();
        assert_schema_valid(&document);
        assert_eq!(error.exit_code(), 5);
        assert_eq!(
            document["error"]["details"]["checked"],
            json!([{"collection": "question,question_gr", "rows": 100, "complete": false}])
        );
        assert_eq!(
            document["error"]["suggested_commands"],
            json!(["taxsift-ingest ruling get --id 200000000000024072"])
        );
    }

    #[test]
    fn missing_document_number_is_not_found_with_the_number() {
        let error = from_core(
            &Error::NotFound {
                target: NotFoundTarget::DocumentNumber {
                    number: "서면-2099-법규재산-0001".into(),
                },
            },
            "ruling get",
        );
        let document = error.to_json();
        assert_schema_valid(&document);
        assert_eq!(error.exit_code(), 4);
        assert_eq!(
            document["error"]["details"],
            json!({"target": "document", "number": "서면-2099-법규재산-0001"})
        );
    }

    // ---------- case(#60) 오류 ----------
    // 스키마는 1.7에서 case 후보를 받도록 넓힌다(#60 CLI PR). 여기서는 details 모양만 확인한다.

    fn case_item(id: &str) -> taxsift_ingest_core::law::CaseItem {
        taxsift_ingest_core::law::CaseItem {
            case_type: taxsift_ingest_core::law::CaseType::Court,
            id: id.into(),
            case_number: "2021두55364".into(),
            case_name: "취득세등부과처분취소".into(),
            court_name: Some("대법원".into()),
            decided_date: taxsift_ingest_core::model::DateValue::from_source("2025.12.04"),
            decision_type: Some("판결".into()),
            case_type_name: None,
        }
    }

    #[test]
    fn case_not_found_by_id_hints_at_searching_again() {
        let error = from_core(
            &Error::NotFound {
                target: NotFoundTarget::CaseId {
                    case_type: CaseType::Court,
                    id: "608773".into(),
                },
            },
            "case get",
        );
        assert_eq!(error.exit_code(), 4);
        let document = error.to_json();
        assert_eq!(
            document["error"]["details"],
            json!({"target": "case", "id": "608773"})
        );
        assert!(
            document["error"]["hint"]
                .as_str()
                .unwrap()
                .contains("case search")
        );
        assert!(!document["error"]["hint"].as_str().unwrap().contains("문서"));
        assert_eq!(document["error"]["suggested_commands"], json!([]));
    }

    #[test]
    fn case_not_found_by_number_explains_the_number_format_and_suggests_search() {
        let error = from_core(
            &Error::NotFound {
                target: NotFoundTarget::CaseNumber {
                    case_type: CaseType::Constitutional,
                    number: "2009헌바146".into(),
                },
            },
            "case get",
        );
        assert_eq!(error.exit_code(), 4);
        let document = error.to_json();
        assert_eq!(
            document["error"]["details"],
            json!({"target": "case", "number": "2009헌바146"})
        );
        let hint = document["error"]["hint"].as_str().unwrap();
        assert!(hint.contains("2021두55364"), "{hint}");
        assert!(hint.contains("대법원 2021두55364"), "{hint}");
        assert_eq!(
            document["error"]["suggested_commands"],
            json!(["taxsift-ingest case search 2009헌바146 --type constitutional"])
        );
    }

    #[test]
    fn case_not_found_suggested_search_quotes_the_number() {
        let error = from_core(
            &Error::NotFound {
                target: NotFoundTarget::CaseNumber {
                    case_type: CaseType::Court,
                    number: "a;b".into(),
                },
            },
            "case get",
        );
        assert_eq!(
            error.to_json()["error"]["suggested_commands"],
            json!(["taxsift-ingest case search 'a;b' --type court"])
        );
    }

    #[test]
    fn case_not_found_suggested_search_puts_a_dash_number_after_the_separator() {
        let error = from_core(
            &Error::NotFound {
                target: NotFoundTarget::CaseNumber {
                    case_type: CaseType::Court,
                    number: "--type".into(),
                },
            },
            "case get",
        );
        assert_eq!(
            error.to_json()["error"]["suggested_commands"],
            json!(["taxsift-ingest case search --type court -- --type"])
        );
    }

    #[test]
    fn case_ambiguous_lists_case_items_and_get_by_id_commands() {
        let error = from_core(
            &Error::CaseAmbiguous {
                number: "2021두55364".into(),
                complete: true,
                candidates: vec![case_item("1"), case_item("2")],
            },
            "case get",
        );
        let document = error.to_json();
        assert_eq!(error.exit_code(), 5);
        assert_eq!(document["error"]["code"], "ambiguous");
        assert_eq!(document["error"]["details"]["number"], "2021두55364");
        assert_eq!(document["error"]["details"]["complete"], true);
        assert_eq!(document["error"]["details"]["candidates"][1]["id"], "2");
        assert_eq!(
            document["error"]["details"]["candidates"][0]["type"],
            "court"
        );
        assert_eq!(
            document["error"]["suggested_commands"],
            json!([
                "taxsift-ingest case get --type court --id 1",
                "taxsift-ingest case get --type court --id 2"
            ])
        );
    }

    #[test]
    fn case_lookup_incomplete_has_one_checked_collection() {
        let error = from_core(
            &Error::CaseLookupIncomplete {
                number: "2021두55364".into(),
                collection: "prec",
                rows: 100,
                candidates: vec![case_item("618305")],
            },
            "case get",
        );
        let document = error.to_json();
        assert_eq!(error.exit_code(), 5);
        assert_eq!(document["error"]["code"], "lookup_incomplete");
        assert_eq!(
            document["error"]["details"]["checked"],
            json!([{"collection": "prec", "rows": 100, "complete": false}])
        );
        assert_eq!(
            document["error"]["suggested_commands"],
            json!(["taxsift-ingest case get --type court --id 618305"])
        );
    }

    // ---------- 의안(#74) 오류 ----------
    // 출력 스키마 1.8(의안 출처, `target` `bill`, `source_error.source_result`)은 CLI PR에서 올리므로
    // 여기서는 스키마 검사를 하지 않고 output-contract.md 7절 "의안"의 값만 본다.

    #[test]
    fn missing_assembly_key_is_config_missing_naming_the_assembly_key() {
        let error = from_core(
            &Error::AssemblyKeyMissing {
                sources_checked: vec!["env:TAXSIFT_INGEST_ASSEMBLY_KEY".into()],
            },
            "bill search",
        );
        let document = error.to_json();
        assert_eq!(error.exit_code(), 3);
        assert_eq!(document["error"]["code"], "config_missing");
        assert_eq!(
            document["error"]["details"],
            json!({"sources_checked": ["env:TAXSIFT_INGEST_ASSEMBLY_KEY"]})
        );
        let hint = document["error"]["hint"].as_str().unwrap();
        assert!(hint.contains("TAXSIFT_INGEST_ASSEMBLY_KEY"), "{hint}");
        assert!(hint.contains("assembly.key"), "{hint}");
        assert!(!hint.contains("LAW_OC"), "{hint}");
        assert!(
            document["error"]["message"]
                .as_str()
                .unwrap()
                .contains("열린국회정보")
        );
    }

    #[test]
    fn assembly_auth_is_exit_six_with_the_assembly_source_and_code() {
        let error = from_core(
            &Error::AssemblyAuth {
                source_result: "ERROR-290".into(),
                source_message: Some("인증키가 유효하지 않습니다.".into()),
            },
            "bill search",
        );
        let document = error.to_json();
        assert_eq!(error.exit_code(), 6);
        assert_eq!(document["error"]["code"], "source_auth");
        assert_eq!(
            document["error"]["details"],
            json!({
                "source": "open.assembly.go.kr",
                "source_result": "ERROR-290",
                "source_message": "인증키가 유효하지 않습니다."
            })
        );
        assert!(!document["error"]["hint"].as_str().unwrap().contains("IP"));
    }

    #[test]
    fn assembly_source_error_keeps_the_code_and_daily_limit_says_try_tomorrow() {
        let daily = from_core(
            &Error::AssemblySourceError {
                source_result: "ERROR-337".into(),
                source_message: Some("일별 트래픽 제한을 넘은 호출입니다.".into()),
            },
            "bill get",
        );
        let document = daily.to_json();
        assert_eq!(daily.exit_code(), 7);
        assert_eq!(document["error"]["code"], "source_error");
        assert_eq!(
            document["error"]["details"],
            json!({
                "source": "open.assembly.go.kr",
                "source_message": "일별 트래픽 제한을 넘은 호출입니다.",
                "source_result": "ERROR-337"
            })
        );
        assert!(
            document["error"]["hint"]
                .as_str()
                .unwrap()
                .contains("다음 날")
        );

        let server = from_core(
            &Error::AssemblySourceError {
                source_result: "ERROR-500".into(),
                source_message: None,
            },
            "bill get",
        );
        let document = server.to_json();
        assert_eq!(document["error"]["details"]["source_message"], Value::Null);
        assert_eq!(document["error"]["details"]["source_result"], "ERROR-500");
        assert!(
            !document["error"]["hint"]
                .as_str()
                .unwrap()
                .contains("다음 날")
        );
    }

    #[test]
    fn unsupported_bills_name_the_id_and_the_supported_assemblies() {
        use taxsift_ingest_core::assembly::BillUnsupportedReason;
        let cases = [
            (
                "PRC_K2C2I1Y2A2F3F1P6M3H1J0V4Z8Y3U0",
                BillUnsupportedReason::NotInIntegratedApi,
                "수정안",
            ),
            (
                "027395",
                BillUnsupportedReason::AssemblyOutOfRange { assembly: 16 },
                "17",
            ),
        ];
        for (id, reason, hint_part) in cases {
            let error = from_core(
                &Error::BillUnsupported {
                    id: id.into(),
                    reason,
                },
                "bill get",
            );
            let document = error.to_json();
            assert_eq!(error.exit_code(), 2);
            assert_eq!(document["error"]["code"], "unsupported");
            assert_eq!(
                document["error"]["details"],
                json!({
                    "issue": null,
                    "supported_values": ["17", "18", "19", "20", "21", "22"],
                    "argument": "--id",
                    "value": id
                })
            );
            let hint = document["error"]["hint"].as_str().unwrap();
            assert!(hint.contains(hint_part), "{hint}");
            assert!(hint.contains("bill search"), "{hint}");
        }
    }

    #[test]
    fn missing_bill_is_not_found_with_the_id_and_a_search_hint() {
        let error = from_core(
            &Error::NotFound {
                target: NotFoundTarget::Bill {
                    id: "PRC_U2N2E0T7Y0I5C1L3X5C1S2U4O6H0C8".into(),
                },
            },
            "bill get",
        );
        assert_eq!(error.exit_code(), 4);
        let document = error.to_json();
        assert_eq!(
            document["error"]["details"],
            json!({"target": "bill", "id": "PRC_U2N2E0T7Y0I5C1L3X5C1S2U4O6H0C8"})
        );
        assert!(
            document["error"]["hint"]
                .as_str()
                .unwrap()
                .contains("bill search")
        );
        assert_eq!(document["error"]["suggested_commands"], json!([]));
    }

    #[test]
    fn assembly_format_and_network_errors_name_the_assembly_source() {
        use taxsift_ingest_core::FormatReason;
        use taxsift_ingest_core::http::TransportError;
        use taxsift_ingest_core::model::Source;

        let format = from_core(
            &Error::SourceFormat {
                system: Source::Assembly,
                http_status: Some(200),
                content_type: Some("text/html;charset=UTF-8".into()),
                reason: FormatReason::UnexpectedStructure,
            },
            "bill search",
        );
        assert_eq!(
            format.to_json()["error"]["details"]["source"],
            "open.assembly.go.kr"
        );

        let budget = |system| {
            from_core(
                &Error::Network {
                    system,
                    reason: TransportError::BudgetExceeded,
                },
                "bill get",
            )
        };
        let assembly = budget(Source::Assembly);
        assert_eq!(
            assembly.to_json()["error"]["details"]["source"],
            "open.assembly.go.kr"
        );
        // 열린국회정보도 법령처럼 캐시하지 않는다. 캐시가 남는다는 국세 안내를 쓰지 않는다.
        assert!(assembly.hint.contains("요청 한도"), "{}", assembly.hint);
        assert!(
            assembly.hint.contains("열린국회정보는 캐시하지 않아"),
            "{}",
            assembly.hint
        );
        assert_ne!(assembly.hint, budget(Source::Nts).hint);
    }
}

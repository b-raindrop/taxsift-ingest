//! `capabilities` 출력(출력 계약 10절). 명령과 인자는 clap 정의에서 읽고,
//! clap에 없는 최솟값·최댓값·출처·제약만 `spec`의 표에서 가져온다.
//!
//! 지금은 모든 명령·인자·유형을 지원한다(#12로 예정 항목이 없어졌다). `status`·`issue`는 계약 필드라서
//! 그대로 내고, 값은 항상 `supported`·`null`이다.

use std::any::TypeId;

use clap::Arg;
use serde_json::{Value, json};
use taxsift_ingest_core::law::CaseType;
use taxsift_ingest_core::nts::NtsType;

use crate::spec;
use crate::{SCHEMA_VERSION, cli};

/// clap이 자동으로 만들거나 전역으로 따로 보여 주는 인자. 명령별 목록에서 뺀다.
const GLOBAL_ARG_IDS: [&str; 4] = ["help", "version", "format", "no_cache"];
/// 지원 상태. 예정 항목이 없으므로 모두 같다.
const SUPPORTED: &str = "supported";

pub fn build() -> Value {
    let root = cli::command();
    let global = |id: &str| {
        root.get_arguments()
            .find(|arg| arg.get_id() == id)
            .map(|arg| argument("", arg))
    };
    let format = global("format");
    let no_cache = global("no_cache");
    let flag = |name: &str| argument_json(name, "flag", "none", false, None, None, None, None);
    let mut commands = Vec::new();
    for group in root.get_subcommands() {
        if group.has_subcommands() {
            for leaf in group.get_subcommands() {
                commands.push(command(
                    &format!("{} {}", group.get_name(), leaf.get_name()),
                    leaf,
                ));
            }
        } else {
            commands.push(command(group.get_name(), group));
        }
    }
    let types: Vec<Value> = NTS_TYPES
        .iter()
        .map(|&t| type_entry(t))
        .chain(CASE_TYPES.iter().map(|&t| case_type_entry(t)))
        .collect();
    json!({
        "schema_version": SCHEMA_VERSION,
        "kind": "capabilities",
        "cli_version": env!("CARGO_PKG_VERSION"),
        "build": build_info(),
        "global_arguments": [format, no_cache, Some(flag("--help")), Some(flag("--version"))],
        "commands": commands,
        "types": types,
        "errors": spec::ERRORS
            .iter()
            .map(|&(code, exit_code, retryable)| json!({"code": code, "exit_code": exit_code, "retryable": retryable}))
            .collect::<Vec<_>>(),
        "config": {
            "law_oc": {
                "env": spec::LAW_OC_ENV,
                "file": spec::LAW_OC_FILE,
                "file_key": spec::LAW_OC_FILE_KEY,
            },
            "assembly_key": {
                "env": spec::ASSEMBLY_KEY_ENV,
                "file": spec::ASSEMBLY_KEY_FILE,
                "file_key": spec::ASSEMBLY_KEY_FILE_KEY,
            },
            "cache_dir": {
                "env": spec::CACHE_DIR_ENV,
                "defaults": {
                    "macos": spec::CACHE_DIR_DEFAULT_MACOS,
                    "linux": spec::CACHE_DIR_DEFAULT_LINUX,
                    "windows": spec::CACHE_DIR_DEFAULT_WINDOWS,
                },
                "file_name": taxsift_ingest_core::cache::CACHE_FILE_NAME,
            },
        },
    })
}

/// 실행 파일을 빌드한 소스 커밋과 빌드 입력의 변경 여부. `build.rs`가 정하고, 알 수 없으면 `null`이다.
fn build_info() -> Value {
    let commit = match env!("TAXSIFT_INGEST_BUILD_COMMIT") {
        "" => Value::Null,
        commit => json!(commit),
    };
    let dirty = match env!("TAXSIFT_INGEST_BUILD_DIRTY") {
        "true" => json!(true),
        "false" => json!(false),
        _ => Value::Null,
    };
    json!({"commit": commit, "dirty": dirty})
}

const NTS_TYPES: [NtsType; 6] = [
    NtsType::Inquiry,
    NtsType::AdvanceRuling,
    NtsType::StandardAdvice,
    NtsType::Review,
    NtsType::Tribunal,
    NtsType::Court,
];

/// `case` 그룹의 유형. `code`는 국세 문서구분 코드가 아니라 원천 `target` 값이다(출력 계약 7절).
const CASE_TYPES: [(CaseType, &str); 2] = [
    (CaseType::Court, "법원 판결"),
    (CaseType::Constitutional, "헌법재판소 결정"),
];

fn case_type_entry((case_type, name): (CaseType, &str)) -> Value {
    json!({
        "group": "case",
        "value": case_type.as_str(),
        "code": case_type.collection(),
        "name": name,
        "status": SUPPORTED,
        "issue": null,
    })
}

fn type_entry(nts_type: NtsType) -> Value {
    json!({
        "group": nts_type.group(),
        "value": nts_type.as_str(),
        "code": nts_type.code(),
        "name": nts_type.name(),
        "status": SUPPORTED,
        "issue": null,
    })
}

fn command(name: &str, command: &clap::Command) -> Value {
    let arguments: Vec<Value> = command
        .get_arguments()
        .filter(|arg| !GLOBAL_ARG_IDS.contains(&arg.get_id().as_str()))
        .map(|arg| argument(name, arg))
        .collect();
    json!({
        "name": name,
        "status": SUPPORTED,
        "issue": null,
        "source": spec::source_of(name),
        "arguments": arguments,
        "constraints": spec::constraints(name),
    })
}

/// 위치 인자는 `QUERY`, 옵션은 `--limit`.
fn arg_name(arg: &Arg) -> String {
    match arg.get_long() {
        Some(long) => format!("--{long}"),
        None => arg.get_id().as_str().to_uppercase(),
    }
}

fn argument(command: &str, arg: &Arg) -> Value {
    let name = arg_name(arg);
    // 값을 받지 않는 플래그는 clap이 `true`·`false`를 허용 값으로 돌려주지만 값이 없는 인자다.
    let values: Vec<String> = if arg.get_action().takes_values() {
        arg.get_possible_values()
            .iter()
            .filter(|v| !v.is_hide_set())
            .map(|v| v.get_name().to_string())
            .collect()
    } else {
        Vec::new()
    };
    let parser_type = arg.get_value_parser().type_id();
    let integer = parser_type == TypeId::of::<u32>() || parser_type == TypeId::of::<usize>();
    let kind = if arg.is_positional() {
        "positional"
    } else if arg.get_action().takes_values() {
        "option"
    } else {
        "flag"
    };
    let value_type = if kind == "flag" {
        "none"
    } else if !values.is_empty() {
        "enum"
    } else if integer {
        "integer"
    } else if spec::is_date_arg(&name) {
        "date"
    } else {
        "string"
    };
    let default = arg
        .get_default_values()
        .first()
        .filter(|_| kind != "flag")
        .map(|v| v.to_string_lossy().into_owned())
        .map(|v| match v.parse::<i64>() {
            Ok(number) if integer => json!(number),
            _ => json!(v),
        })
        .or_else(|| spec::applied_default(&name).map(|v| json!(v)));
    let (min, max) = spec::limits(command, &name);
    argument_json(
        &name,
        kind,
        value_type,
        arg.is_required_set(),
        default,
        min,
        max,
        (!values.is_empty()).then_some(values),
    )
}

#[allow(clippy::too_many_arguments)]
fn argument_json(
    name: &str,
    kind: &str,
    value_type: &str,
    required: bool,
    default: Option<Value>,
    min: Option<i64>,
    max: Option<i64>,
    values: Option<Vec<String>>,
) -> Value {
    json!({
        "name": name,
        "kind": kind,
        "value_type": value_type,
        "required": required,
        "default": default,
        "min": min,
        "max": max,
        "values": values,
        "status": SUPPORTED,
        "issue": null,
    })
}

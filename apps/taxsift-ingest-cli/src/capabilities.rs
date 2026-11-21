//! `capabilities` 출력(출력 계약 10절). 명령과 인자는 clap 정의에서 읽고,
//! clap에 없는 지원 상태·이슈 번호·최솟값·최댓값만 `spec`의 표에서 가져온다.

use std::any::TypeId;

use clap::Arg;
use serde_json::{Value, json};
use taxsift_ingest_core::nts::NtsType;

use crate::spec::{self, Status};
use crate::{SCHEMA_VERSION, cli};

/// clap이 자동으로 만들거나 전역으로 따로 보여 주는 인자. 명령별 목록에서 뺀다.
const GLOBAL_ARG_IDS: [&str; 4] = ["help", "version", "format", "no_cache"];

pub fn build() -> Value {
    let root = cli::command();
    let global = |id: &str| {
        root.get_arguments()
            .find(|arg| arg.get_id() == id)
            .map(|arg| argument("", arg, Status::Supported))
    };
    let format = global("format");
    let no_cache = global("no_cache");
    let flag = |name: &str| {
        argument_json(
            name,
            "flag",
            "none",
            false,
            None,
            None,
            None,
            None,
            Status::Supported,
        )
    };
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
    json!({
        "schema_version": SCHEMA_VERSION,
        "kind": "capabilities",
        "cli_version": env!("CARGO_PKG_VERSION"),
        "global_arguments": [format, no_cache, Some(flag("--help")), Some(flag("--version"))],
        "commands": commands,
        "types": NTS_TYPES.iter().map(|&t| type_entry(t)).collect::<Vec<_>>(),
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

const NTS_TYPES: [NtsType; 6] = [
    NtsType::Inquiry,
    NtsType::AdvanceRuling,
    NtsType::StandardAdvice,
    NtsType::Review,
    NtsType::Tribunal,
    NtsType::Court,
];

fn type_entry(nts_type: NtsType) -> Value {
    let status = spec::type_status(nts_type);
    json!({
        "group": nts_type.group(),
        "value": nts_type.as_str(),
        "code": nts_type.code(),
        "name": nts_type.name(),
        "status": status.as_str(),
        "issue": status.issue(),
    })
}

fn command(name: &str, command: &clap::Command) -> Value {
    let status = spec::command_status(name);
    let arguments: Vec<Value> = command
        .get_arguments()
        .filter(|arg| !GLOBAL_ARG_IDS.contains(&arg.get_id().as_str()))
        .map(|arg| argument(name, arg, status))
        .collect();
    json!({
        "name": name,
        "status": status.as_str(),
        "issue": status.issue(),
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

fn argument(command: &str, arg: &Arg, status: Status) -> Value {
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
        status,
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
    status: Status,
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
        "status": status.as_str(),
        "issue": status.issue(),
    })
}

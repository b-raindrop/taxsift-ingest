//! taxsift-ingest CLI. `run`은 인자와 주입받은 전송·시계로 명령을 실행하고 출력을 돌려준다.
//! 프로세스 종료와 stdout·stderr 쓰기는 `main.rs`가 맡는다.

use std::time::SystemTime;

use clap::error::ErrorKind;
use taxsift_ingest_core::Error;
use taxsift_ingest_core::config::LawOc;
use taxsift_ingest_core::http::Transport;

mod capabilities;
mod cli;
mod commands;
mod errors;
mod spec;
mod text;
mod timefmt;

/// 출력 계약 버전(docs/architecture/output-contract.md 11절).
pub const SCHEMA_VERSION: &str = "1.1";

/// 명령 실행에 주입하는 외부 의존. 테스트는 가짜 전송과 고정 시계를 넣는다.
pub struct Context {
    pub nts: Box<dyn Transport>,
    pub law: Box<dyn Transport>,
    /// 국가법령정보 인증키를 읽는다. `law` 명령만, 인자 검증을 마친 뒤에 부른다.
    pub law_oc: Box<dyn Fn() -> Result<LawOc, Error>>,
    pub now: Box<dyn Fn() -> SystemTime>,
}

/// 명령 실행 결과. 성공이면 `stdout`, 실패면 `stderr`만 채운다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
}

pub fn run(args: Vec<String>, ctx: &Context) -> Outcome {
    // 인자 오류는 `--format`을 해석하기 전에 나므로 원문에서 `text`를 찾아 오류 형식만 맞춘다.
    let text_requested = wants_text(&args);
    let matches = match cli::command().try_get_matches_from(args) {
        Ok(matches) => matches,
        Err(error) => {
            return match error.kind() {
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => Outcome {
                    stdout: error.to_string(),
                    stderr: String::new(),
                    exit_code: 0,
                },
                _ => failure(&errors::from_clap(&error), text_requested),
            };
        }
    };
    let parsed = match <cli::Cli as clap::FromArgMatches>::from_arg_matches(&matches) {
        Ok(parsed) => parsed,
        Err(error) => return failure(&errors::from_clap(&error), text_requested),
    };
    let text = parsed.format == cli::Format::Text;
    match commands::execute(&parsed, ctx) {
        Ok(document) => Outcome {
            stdout: if text {
                text::render(&document)
            } else {
                format!("{document}\n")
            },
            stderr: String::new(),
            exit_code: 0,
        },
        // capabilities는 JSON만 내므로 `--format text` 거절도 JSON 오류로 알린다.
        Err(error) => failure(
            &error,
            text && !matches!(parsed.command, cli::Command::Capabilities),
        ),
    }
}

/// `--format text` 또는 `--format=text`가 `--` 앞에 있는지.
fn wants_text(args: &[String]) -> bool {
    let mut args = args.iter().skip(1).take_while(|a| a.as_str() != "--");
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--format=text" => return true,
            "--format" if args.next().is_some_and(|v| v == "text") => return true,
            _ => {}
        }
    }
    false
}

/// 오류를 stderr에 담은 결과. `text`가 참이면 사람이 읽는 문장, 아니면 JSON 한 줄이다.
fn failure(error: &errors::CliError, text: bool) -> Outcome {
    let stderr = if text {
        error.to_text()
    } else {
        format!("{}\n", error.to_json())
    };
    Outcome {
        stdout: String::new(),
        stderr,
        exit_code: error.exit_code(),
    }
}

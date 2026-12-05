//! taxsift-ingest CLI. `run`은 인자와 주입받은 전송·시계로 명령을 실행하고 출력을 돌려준다.
//! 프로세스 종료와 stdout·stderr 쓰기는 `main.rs`가 맡는다.

use std::path::PathBuf;
use std::rc::Rc;

use clap::error::ErrorKind;
use taxsift_ingest_core::Error;
use taxsift_ingest_core::cache::{CACHE_FILE_NAME, CacheOptions};
use taxsift_ingest_core::config::{AssemblyKey, LawOc};
use taxsift_ingest_core::http::Transport;
use taxsift_ingest_core::runtime::{Clock, Jitter, Sleeper};
use taxsift_ingest_core::session::Session;

mod capabilities;
mod cli;
mod commands;
mod errors;
mod spec;
mod text;
mod timefmt;

/// 출력 계약 버전(docs/architecture/output-contract.md 11절).
pub const SCHEMA_VERSION: &str = "1.13";

/// 명령 실행에 주입하는 외부 의존. 테스트는 가짜 전송과 고정 시계, 기다리지 않는 대기를 넣는다.
pub struct Context {
    /// 국세법령정보시스템으로 가는 실제 전송. 재시도·예산·간격은 `run`이 이 전송을 감싸서 더한다.
    pub nts: Box<dyn Transport>,
    /// 국가법령정보로 가는 실제 전송.
    pub law: Box<dyn Transport>,
    /// 국가법령정보 인증키를 읽는다. `law`·`case` 명령만, 인자 검증을 마친 뒤에 부른다.
    pub law_oc: Box<dyn Fn() -> Result<LawOc, Error>>,
    /// 열린국회정보로 가는 실제 전송.
    pub assembly: Box<dyn Transport>,
    /// 열린국회정보 인증키를 읽는다. `bill` 명령만, 인자 검증을 마친 뒤에 부른다.
    pub assembly_key: Box<dyn Fn() -> Result<AssemblyKey, Error>>,
    /// 벽시계(UNIX 시각). 캐시 시각, 요청 간격, `retrieved_at`에 쓴다.
    pub clock: Rc<dyn Clock>,
    /// 단조 시계. 실행 시간 예산과 `diagnostics.elapsed_ms`에 쓴다(벽시계가 뒤로 가도 늘지 않게).
    pub monotonic: Rc<dyn Clock>,
    pub sleeper: Rc<dyn Sleeper>,
    pub jitter: Rc<dyn Jitter>,
    /// 캐시 폴더(`taxsift-ingest-core::config::resolve_cache_dir`). `None`이면 캐시 없이 동작한다.
    pub cache_dir: Option<PathBuf>,
}

/// 명령 실행 결과. 성공이면 `stdout`, 실패면 `stderr`만 채운다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
}

pub fn run(args: Vec<String>, ctx: &Context) -> Outcome {
    let session = Session::new(
        Rc::clone(&ctx.clock),
        Rc::clone(&ctx.monotonic),
        Rc::clone(&ctx.sleeper),
        Rc::clone(&ctx.jitter),
        ctx.cache_dir.as_ref().map(|dir| dir.join(CACHE_FILE_NAME)),
        CacheOptions::default(),
    );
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
                _ => failure(&errors::from_clap(&error), text_requested, &session),
            };
        }
    };
    let parsed = match <cli::Cli as clap::FromArgMatches>::from_arg_matches(&matches) {
        Ok(parsed) => parsed,
        Err(error) => return failure(&errors::from_clap(&error), text_requested, &session),
    };
    let text = parsed.format == cli::Format::Text;
    match commands::execute(&parsed, ctx, &session) {
        Ok(mut document) => {
            document["diagnostics"] = diagnostics(&session);
            Outcome {
                stdout: if text {
                    text::render(&document)
                } else {
                    format!("{document}\n")
                },
                stderr: String::new(),
                exit_code: 0,
            }
        }
        // capabilities와 cache clear는 JSON만 내므로 `--format text` 거절도 JSON 오류로 알린다.
        Err(error) => failure(&error, text && !parsed.command.is_json_only(), &session),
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

/// 오류를 stderr에 담은 결과. `text`가 참이면 사람이 읽는 문장, 아니면 `diagnostics`를 더한 JSON 한 줄이다.
fn failure(error: &errors::CliError, text: bool, session: &Session) -> Outcome {
    let stderr = if text {
        error.to_text()
    } else {
        let mut document = error.to_json();
        document["diagnostics"] = diagnostics(session);
        format!("{document}\n")
    };
    Outcome {
        stdout: String::new(),
        stderr,
        exit_code: error.exit_code(),
    }
}

/// 출력 계약의 `diagnostics`. 원천을 읽지 않은 실행은 0과 `none`이다.
fn diagnostics(session: &Session) -> serde_json::Value {
    let snapshot = session.snapshot();
    serde_json::json!({
        "requests": snapshot.requests,
        "retries": snapshot.retries,
        "cache": snapshot.cache.as_str(),
        "elapsed_ms": session.elapsed_ms(),
    })
}

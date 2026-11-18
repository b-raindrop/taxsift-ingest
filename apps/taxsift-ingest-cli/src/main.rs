use std::io::Write;
use std::time::{Duration, SystemTime};

use taxsift_ingest_cli::{Context, run};
use taxsift_ingest_core::config::{self, Platform};
use taxsift_ingest_core::http::{DEFAULT_TIMEOUT, UreqTransport};

/// 국세법령정보시스템 요청 사이의 최소 간격.
const NTS_MIN_INTERVAL: Duration = Duration::from_secs(3);
/// 국가법령정보(law.go.kr) 요청 사이의 최소 간격.
const LAW_MIN_INTERVAL: Duration = Duration::from_secs(2);

fn env_var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn main() {
    let platform = if cfg!(windows) {
        Platform::Windows
    } else {
        Platform::Unix
    };
    let ctx = Context {
        nts: Box::new(UreqTransport::new(DEFAULT_TIMEOUT, NTS_MIN_INTERVAL)),
        law: Box::new(UreqTransport::new(DEFAULT_TIMEOUT, LAW_MIN_INTERVAL)),
        law_oc: Box::new(move || {
            config::resolve_law_oc(
                env_var,
                config::default_config_path(platform, env_var).as_deref(),
            )
        }),
        now: Box::new(SystemTime::now),
    };
    // UTF-8이 아닌 인자도 패닉 없이 `invalid_argument` 등으로 처리되도록 손실 변환한다.
    let args = std::env::args_os()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let outcome = run(args, &ctx);
    // 파이프가 닫혀 쓰기에 실패해도 종료 코드는 바꾸지 않는다.
    let _ = std::io::stdout().write_all(outcome.stdout.as_bytes());
    let _ = std::io::stderr().write_all(outcome.stderr.as_bytes());
    std::process::exit(outcome.exit_code);
}

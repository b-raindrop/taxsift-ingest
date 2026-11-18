use std::io::Write;
use std::rc::Rc;
use std::time::Duration;

use taxsift_ingest_cli::{Context, run};
use taxsift_ingest_core::config::{self, Platform};
use taxsift_ingest_core::http::{DEFAULT_TIMEOUT, UreqTransport};
use taxsift_ingest_core::runtime::{SystemClock, SystemJitter, ThreadSleeper};

fn env_var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn main() {
    let platform = if cfg!(windows) {
        Platform::Windows
    } else if cfg!(target_os = "macos") {
        Platform::MacOs
    } else {
        Platform::Unix
    };
    let ctx = Context {
        // 요청 간격은 `Session`의 간격 래퍼가 유일하게 책임진다(저장소를 쓸 수 없으면 프로세스 안 간격으로 대신한다).
        // 전송이 따로 `min_interval`만큼 더 기다리면 예약한 슬롯 뒤에 이중 대기가 생겨 간격이 깨진다.
        nts: Box::new(UreqTransport::new(DEFAULT_TIMEOUT, Duration::ZERO)),
        law: Box::new(UreqTransport::new(DEFAULT_TIMEOUT, Duration::ZERO)),
        law_oc: Box::new(move || {
            config::resolve_law_oc(
                env_var,
                config::default_config_path(platform, env_var).as_deref(),
            )
        }),
        clock: Rc::new(SystemClock),
        sleeper: Rc::new(ThreadSleeper),
        jitter: Rc::new(SystemJitter::new()),
        cache_dir: config::resolve_cache_dir(platform, env_var),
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

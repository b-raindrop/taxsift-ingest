//! 프록시 환경 변수를 바꾸는 테스트. 환경 변수는 프로세스 전체에 걸리므로 다른 테스트와 섞이지 않게
//! 이 파일(별도 테스트 실행 파일)에는 테스트를 하나만 둔다.

mod support;

use std::time::Duration;

use support::MockServer;
use taxsift_ingest_core::http::{Request, Transport, UreqTransport};

#[test]
fn without_proxy_ignores_proxy_environment_variables() {
    let server = MockServer::start(200, "application/json", "{}");
    // 아무도 듣지 않는 포트를 프록시로 지정한다. 프록시를 쓰면 연결에 실패한다.
    // SAFETY: 이 실행 파일의 유일한 테스트이고, 다른 스레드가 환경 변수를 읽기 전에 바꾼다.
    unsafe {
        for name in [
            "ALL_PROXY",
            "HTTP_PROXY",
            "http_proxy",
            "HTTPS_PROXY",
            "https_proxy",
        ] {
            std::env::set_var(name, "http://127.0.0.1:9");
        }
        std::env::remove_var("NO_PROXY");
        std::env::remove_var("no_proxy");
    }

    let result = UreqTransport::without_proxy(Duration::from_secs(5), Duration::ZERO)
        .send(&Request::get(&server.url));

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(server.received().method, "GET");
}

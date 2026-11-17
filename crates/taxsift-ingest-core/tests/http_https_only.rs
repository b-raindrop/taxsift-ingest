//! 운영용 전송(`UreqTransport::new`)이 평문 HTTP 요청을 보내지 않는지 확인한다.
//! `new`는 프록시 환경 변수를 따르므로, 환경 변수를 비우는 이 테스트는 별도 실행 파일에 하나만 둔다.

mod support;

use std::time::Duration;

use support::MockServer;
use taxsift_ingest_core::http::{Request, Transport, UreqTransport};

#[test]
fn production_transport_refuses_plain_http() {
    // SAFETY: 이 실행 파일의 유일한 테스트이고, 다른 스레드가 환경 변수를 읽기 전에 바꾼다.
    unsafe {
        for name in [
            "ALL_PROXY",
            "all_proxy",
            "HTTP_PROXY",
            "http_proxy",
            "HTTPS_PROXY",
            "https_proxy",
        ] {
            std::env::remove_var(name);
        }
    }
    let server = MockServer::start(200, "application/json", "{}");

    let result = UreqTransport::new(Duration::from_secs(5), Duration::ZERO)
        .send(&Request::get(format!("{}/DRF/lawSearch.do", server.url)).query("OC", "secret-key"));

    assert!(result.is_err(), "평문 HTTP 요청이 나갔다: {result:?}");
}

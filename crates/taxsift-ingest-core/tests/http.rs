//! UreqTransport를 localhost 모의 서버에 붙여 실제 요청 형식을 검증한다(medium).

mod support;

use std::time::{Duration, Instant};

use support::{MockServer, silent_server};
use taxsift_ingest_core::http::{Request, Transport, TransportError, UreqTransport};

fn transport() -> UreqTransport {
    UreqTransport::new(Duration::from_secs(5), Duration::ZERO)
}

#[test]
fn post_form_sends_urlencoded_korean_body_with_headers() {
    let server = MockServer::start(200, "application/json", "{}");

    transport()
        .send(
            &Request::post_form(format!("{}/action.do", server.url))
                .header("X-Requested-With", "XMLHttpRequest")
                .form("actionId", "ASIPDI002PR01")
                .form("paramData", r#"{"q":"상속"}"#),
        )
        .unwrap();

    let got = server.received();
    assert_eq!(got.method, "POST");
    assert_eq!(got.target, "/action.do");
    assert_eq!(
        String::from_utf8(got.body.clone()).unwrap(),
        "actionId=ASIPDI002PR01&paramData=%7B%22q%22%3A%22%EC%83%81%EC%86%8D%22%7D"
    );
    assert!(
        got.header("content-type")
            .unwrap()
            .starts_with("application/x-www-form-urlencoded"),
        "{:?}",
        got.header("content-type")
    );
    assert_eq!(got.header("x-requested-with"), Some("XMLHttpRequest"));
}

#[test]
fn requests_identify_with_project_user_agent() {
    let server = MockServer::start(200, "application/json", "{}");

    transport().send(&Request::get(&server.url)).unwrap();

    assert_eq!(
        server.received().header("user-agent"),
        Some(
            format!(
                "taxsift-ingest/{} (+https://github.com/b-raindrop/taxsift-ingest)",
                env!("CARGO_PKG_VERSION")
            )
            .as_str()
        )
    );
}

#[test]
fn get_sends_korean_query_percent_encoded() {
    let server = MockServer::start(200, "application/json", "{}");

    transport()
        .send(
            &Request::get(format!("{}/DRF/lawSearch.do", server.url))
                .query("target", "law")
                .query("query", "상속"),
        )
        .unwrap();

    assert_eq!(
        server.received().target,
        "/DRF/lawSearch.do?target=law&query=%EC%83%81%EC%86%8D"
    );
}

#[test]
fn non_success_status_is_returned_as_response_with_body_and_content_type() {
    let server = MockServer::start(500, "text/html; charset=UTF-8", "<html>점검</html>");

    let response = transport().send(&Request::get(&server.url)).unwrap();
    server.received();

    assert_eq!(response.status, 500);
    assert_eq!(
        response.content_type.as_deref(),
        Some("text/html; charset=UTF-8")
    );
    assert_eq!(
        String::from_utf8(response.body).unwrap(),
        "<html>점검</html>"
    );
}

#[test]
fn unresponsive_server_fails_with_timeout() {
    let (url, _listener) = silent_server();
    let transport = UreqTransport::new(Duration::from_millis(300), Duration::ZERO);

    let err = transport.send(&Request::get(url)).unwrap_err();

    assert_eq!(err, TransportError::Timeout);
}

#[test]
fn refused_connection_fails_with_connect_error() {
    let (url, listener) = silent_server();
    drop(listener);

    let err = transport().send(&Request::get(url)).unwrap_err();

    assert_eq!(err, TransportError::Connect);
}

#[test]
fn consecutive_requests_wait_at_least_min_interval() {
    let first = MockServer::start(200, "application/json", "{}");
    let second = MockServer::start(200, "application/json", "{}");
    let interval = Duration::from_millis(400);
    let transport = UreqTransport::new(Duration::from_secs(5), interval);

    transport.send(&Request::get(&first.url)).unwrap();
    let after_first = Instant::now();
    transport.send(&Request::get(&second.url)).unwrap();
    first.received();
    second.received();

    assert!(
        after_first.elapsed() >= interval - Duration::from_millis(50),
        "{:?}",
        after_first.elapsed()
    );
}

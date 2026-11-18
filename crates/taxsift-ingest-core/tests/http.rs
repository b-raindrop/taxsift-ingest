//! UreqTransport를 localhost 모의 서버에 붙여 실제 요청 형식을 검증한다(medium).

mod support;

use std::time::Duration;

use support::{MockServer, plaintext_server_for_https, silent_server};
use taxsift_ingest_core::http::{Request, Transport, TransportError, UreqTransport};

/// 개발자 PC의 프록시 환경 변수에 영향받지 않도록 프록시를 끈 전송을 쓴다(T-03).
fn transport() -> UreqTransport {
    UreqTransport::without_proxy(Duration::from_secs(5), Duration::ZERO)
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
    let transport = UreqTransport::without_proxy(Duration::from_millis(300), Duration::ZERO);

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
    let transport = UreqTransport::without_proxy(Duration::from_secs(5), interval);

    transport.send(&Request::get(&first.url)).unwrap();
    transport.send(&Request::get(&second.url)).unwrap();
    let first = first.received();
    let second = second.received();

    // 클라이언트는 첫 응답을 다 받은 뒤부터 간격을 센다. 서버가 응답을 쓰기 시작한 시각은 그보다 앞서므로
    // 이 차이가 간격 이상이면 클라이언트가 간격을 지킨 것이다.
    let gap = second.received_at.duration_since(first.response_started_at);
    assert!(gap >= interval, "{gap:?}");
}

#[test]
fn redirect_on_get_is_returned_not_followed() {
    let server = MockServer::start_with_headers(
        302,
        &[("Location", "http://127.0.0.1:9/elsewhere")],
        "text/html",
        "moved",
    );

    let response = transport().send(&Request::get(&server.url)).unwrap();
    server.received();

    assert_eq!(response.status, 302);
    assert_eq!(String::from_utf8(response.body).unwrap(), "moved");
}

#[test]
fn redirect_on_post_form_is_returned_not_followed() {
    let server = MockServer::start_with_headers(
        307,
        &[("Location", "http://127.0.0.1:9/elsewhere")],
        "text/html",
        "moved",
    );

    let response = transport()
        .send(&Request::post_form(&server.url).form("a", "b"))
        .unwrap();
    server.received();

    assert_eq!(response.status, 307);
}

#[test]
fn tls_handshake_failure_is_reported_as_tls() {
    let (url, server) = plaintext_server_for_https();

    let err = transport().send(&Request::get(url)).unwrap_err();
    server.join().unwrap();

    assert_eq!(err, TransportError::Tls);
}

#[test]
fn request_debug_masks_oc_but_keeps_other_parameters() {
    let request = Request::get("https://www.law.go.kr/DRF/lawSearch.do")
        .query("OC", "secret-key")
        .query("target", "law");

    let debug = format!("{request:?}");

    assert!(!debug.contains("secret-key"), "{debug}");
    assert!(debug.contains("target"), "{debug}");
}

#[test]
fn response_debug_omits_body_content() {
    let response = support::response(200, Some("application/json"), r#"{"link":"OC=secret-key"}"#);

    let debug = format!("{response:?}");

    // derive된 Debug는 본문을 바이트 숫자 목록으로 출력한다. "secret"의 바이트 나열도 없어야 한다.
    assert!(!debug.contains("secret-key"), "{debug}");
    assert!(!debug.contains("115, 101, 99, 114, 101, 116"), "{debug}");
    assert!(debug.contains("200"), "{debug}");
}

#[test]
fn response_is_json_judges_media_type_without_parameters() {
    let is_json = |ct: Option<&str>| support::response(200, ct, "{}").is_json();

    assert!(is_json(Some("application/json")));
    assert!(is_json(Some("application/json;charset=UTF-8")));
    assert!(is_json(Some("Application/JSON; charset=utf-8")));
    assert!(is_json(Some("application/problem+json")));
    assert!(is_json(None), "Content-Type이 없으면 본문으로 판정한다");
    assert!(!is_json(Some("text/html; profile=json")));
    assert!(!is_json(Some("text/html;charset=UTF-8")));
    assert!(!is_json(Some("application/jsonp")));
}

#[test]
fn retry_after_header_is_captured_verbatim() {
    let server = MockServer::start_with_headers(503, &[("Retry-After", "7")], "text/plain", "busy");

    let response = transport().send(&Request::get(&server.url)).unwrap();

    assert_eq!(response.status, 503);
    assert_eq!(response.retry_after.as_deref(), Some("7"));
}

#[test]
fn retry_after_http_date_is_captured_as_text_for_the_caller_to_ignore() {
    let server = MockServer::start_with_headers(
        429,
        &[("Retry-After", "Wed, 21 Oct 2026 07:28:00 GMT")],
        "text/plain",
        "",
    );

    let response = transport().send(&Request::get(&server.url)).unwrap();

    assert_eq!(
        response.retry_after.as_deref(),
        Some("Wed, 21 Oct 2026 07:28:00 GMT")
    );
}

#[test]
fn missing_retry_after_header_is_none() {
    let server = MockServer::start(200, "application/json", "{}");

    let response = transport().send(&Request::get(&server.url)).unwrap();

    assert_eq!(response.retry_after, None);
}

#[test]
fn response_debug_shows_retry_after_but_never_the_body() {
    let response = taxsift_ingest_core::http::Response {
        status: 503,
        content_type: None,
        body: b"SECRET-BODY".to_vec(),
        retry_after: Some("7".to_string()),
    };

    let shown = format!("{response:?}");

    assert!(shown.contains("retry_after"), "{shown}");
    assert!(!shown.contains("SECRET-BODY"), "{shown}");
}

#[test]
fn a_per_request_timeout_shorter_than_the_default_applies() {
    let (url, _listener) = silent_server();
    // 전송 기본값은 5초지만 이 요청은 100밀리초만 기다린다.
    let started = std::time::Instant::now();
    let error = transport()
        .send(&Request::get(&url).timeout(Duration::from_millis(100)))
        .unwrap_err();
    assert_eq!(error, TransportError::Timeout);
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
}

//! PL-02, the coder's own tests: what the acceptance pack leaves open at the edges of the
//! layers around `/api/v1`.

#[path = "support/pl02_server.rs"]
mod support;

use std::io;
use std::net::IpAddr;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::Request;
use axum::routing::{get, post};
use axum::{Json, Router};
use platform::AppState;
use serde_json::Value;
use support::{App, BINH, GUEST, ORIGIN, Person, TOKEN, bare, by, from_browser, module};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const READ_BURST: usize = 300;

async fn waits_for_ever() {
    std::future::pending::<()>().await;
}

async fn panics() {
    panic!("the handler panics");
}

fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/own/read", get("ok"))
        .route(
            "/own/json",
            post(async |Json(value): Json<Value>| Json(value)),
        )
        .route("/own/pending", get(waits_for_ever))
        .route("/own/panic", get(panics))
        .route("/media", post(async |body: Bytes| body.len().to_string()))
}

async fn app() -> App {
    App::new(&[module(routes)], Router::new()).await
}

/// How many of 301 reads at the same moment pass.
async fn reads_that_pass(app: &App, request: impl Fn() -> axum::http::request::Builder) -> usize {
    let mut passed = 0;
    for _ in 0..=READ_BURST {
        let answer = app.send(request().body(Body::empty()).unwrap()).await;
        passed += usize::from(answer.status == 200);
    }
    passed
}

/// A socket for both kinds of addresses shows IPv4 as `::ffff:a.b.c.d`. Nginx is still nginx
/// then: its readers must not get the mark of the web container.
#[tokio::test]
async fn nginx_is_known_in_both_spellings() {
    let app = app().await;
    let read = |peer: &str| bare("GET", "/api/v1/own/read", peer.parse::<IpAddr>().unwrap());
    for (peer, real_ip) in [
        ("172.30.0.1", "203.0.113.1"),
        ("::ffff:172.30.0.1", "203.0.113.2"),
    ] {
        let passed = reads_that_pass(&app, || read(peer).header("x-real-ip", real_ip)).await;
        assert_eq!(passed, READ_BURST, "{peer}");
        let neighbour = read(peer).header("x-real-ip", "203.0.113.3");
        let answer = app.send(neighbour.body(Body::empty()).unwrap()).await;
        assert_eq!(answer.status, 200, "{peer}: another reader");
    }
    let container = reads_that_pass(&app, || read("::ffff:172.30.0.5")).await;
    assert_eq!(container, READ_BURST + 1);
}

/// Who cannot be placed gets no privilege.
#[tokio::test]
async fn an_unknown_peer_has_no_mark() {
    let app = app().await;
    let passed = reads_that_pass(&app, || Request::builder().uri("/api/v1/own/read")).await;
    assert_eq!(passed, READ_BURST);
}

/// The answers that take the place of the one of a route are not stored either.
#[tokio::test]
async fn timeout_and_panic_are_not_stored() {
    let app = app().await;
    tokio::time::pause();
    for (path, code) in [
        ("/own/pending", "server.timeout"),
        ("/own/panic", "internal.error"),
    ] {
        for person in [&BINH, &GUEST] {
            let request = from_browser("GET", &format!("/api/v1{path}"));
            let request = by(request, person, app.now()).body(Body::empty()).unwrap();
            let answer = app.send(request).await;
            assert_eq!(answer.code(), code);
            assert_eq!(answer.header("cache-control"), Some("private, no-store"));
        }
    }
}

fn change(app: &App, person: &Person, path: &str) -> axum::http::request::Builder {
    by(from_browser("POST", path), person, app.now())
}

/// Nothing has to arrive of a body that announces that it is too large.
#[tokio::test]
async fn announced_size_is_enough() {
    let app = app().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = app.router.clone();
    let server = tokio::spawn(async move { axum::serve(listener, router).await });
    let mut line = TcpStream::connect(address).await.unwrap();
    let head = format!(
        "POST /api/v1/media HTTP/1.1\r\nHost: x\r\nConnection: close\r\nOrigin: {ORIGIN}\r\n\
         Cookie: __Host-vc_csrf={TOKEN}\r\nX-CSRF-Token: {TOKEN}\r\nContent-Length: 5242881\r\n\r\n"
    );
    line.write_all(head.as_bytes()).await.unwrap();
    let mut answer = String::new();
    tokio::time::timeout(Duration::from_secs(5), line.read_to_string(&mut answer))
        .await
        .expect("an answer before the body")
        .unwrap();
    assert!(answer.starts_with("HTTP/1.1 413"), "{answer}");
    assert!(answer.contains("server.body_too_large"), "{answer}");
    server.abort();
}

/// The answer is the same for a handler that parses the body, and not its own 400.
#[tokio::test]
async fn too_large_for_a_json_handler() {
    let app = app().await;
    for (length, seen) in [
        (65_536, (200, "")),
        (65_537, (413, "server.body_too_large")),
    ] {
        let json = format!("\"{}\"", "a".repeat(length - 2));
        let request = change(&app, &BINH, "/api/v1/own/json");
        let request = request.header("content-type", "application/json");
        let answer = app.send(request.body(Body::from(json)).unwrap()).await;
        assert_eq!(answer.seen(), seen, "{length}");
    }
}

/// A body that broke off for another reason keeps the answer of the handler.
#[tokio::test]
async fn a_broken_line_is_no_refusal() {
    let app = app().await;
    let pieces = [
        Ok(Bytes::from_static(b"a")),
        Err(io::Error::other("the line is cut")),
    ];
    let request = change(&app, &BINH, "/api/v1/media");
    let body = Body::from_stream(futures::stream::iter(pieces));
    let answer = tokio::time::timeout(
        Duration::from_secs(5),
        app.send(request.body(body).unwrap()),
    );
    let answer = answer.await.expect("an answer");
    assert_eq!(answer.seen(), (400, "server.bad_request"));
}

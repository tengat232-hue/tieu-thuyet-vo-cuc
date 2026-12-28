//! Shared by the acceptance tests of ID-01: requests, answers and the log.
//!
//! These parts are the same as in `support/pl02_server.rs` of PL-02. They are repeated here
//! because a pack must be complete without the files of another one.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-01/`.
#![allow(dead_code)]

use std::io;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request};
use http_body_util::BodyExt;
use kernel::{Capability, Timestamp};
use platform::{AppState, ModuleDef};
use serde_json::Value;
use tower::ServiceExt;

pub const ORIGIN: &str = "https://thuvienvocuc.example";
pub const TOKEN: &str = "k3v0Yx1zq5m8Qd2Rf7Lh4Tn6Wb9Pc0Js1Ga3Ue5Xi7o";
/// The address of nginx, as `VOCUC_TRUSTED_PROXY` names it.
pub const PROXY: &str = "172.30.0.1";

pub fn capabilities(names: &str) -> Vec<Capability> {
    names
        .split_whitespace()
        .map(|name| name.parse().expect("a capability"))
        .collect()
}

#[derive(Clone, Default)]
pub struct Log(Arc<Mutex<Vec<u8>>>);

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Log {
    type Writer = Self;
    fn make_writer(&'a self) -> Self {
        self.clone()
    }
}

/// Everything this test binary logs, down to `trace`.
pub fn log() -> &'static Log {
    static LOG: OnceLock<Log> = OnceLock::new();
    LOG.get_or_init(|| {
        let log = Log::default();
        tracing::subscriber::set_global_default(platform::json_subscriber("trace", log.clone()))
            .expect("install the subscriber");
        log
    })
}

pub fn log_text() -> String {
    String::from_utf8_lossy(&log().0.lock().unwrap()).into_owned()
}

/// The start of the common clock of all packs.
pub fn start() -> Timestamp {
    serde_json::from_str("\"2027-01-15T10:00:00Z\"").unwrap()
}

pub struct Answer {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Value,
}

impl Answer {
    pub fn code(&self) -> &str {
        self.body["error"]["code"].as_str().unwrap_or_default()
    }

    /// Status and code; the code is empty when there is no error.
    pub fn seen(&self) -> (u16, &str) {
        (self.status, self.code())
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        let mut all = self.headers.get_all(name).iter();
        let first = all.next().map(|v| v.to_str().expect("text"));
        assert!(all.next().is_none(), "{name} is there twice");
        first
    }

    /// An error has the envelope of API section 1 and the number of the request.
    pub fn assert_envelope(&self, what: &str) {
        assert!(
            self.body["error"]["message"].is_string(),
            "{what}: {}",
            self.body
        );
        assert_eq!(
            self.body["error"]["requestId"].as_str(),
            self.header("x-request-id"),
            "{what}"
        );
    }
}

pub async fn answer(router: Router, request: Request<Body>) -> Answer {
    let response = router.oneshot(request).await.expect("an answer");
    let (parts, body) = response.into_parts();
    let bytes = body.collect().await.expect("the body").to_bytes();
    Answer {
        status: parts.status.as_u16(),
        headers: parts.headers,
        body: serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned())),
    }
}

/// A public address that no other request has.
pub fn new_address() -> IpAddr {
    static NEXT: AtomicU32 = AtomicU32::new(0x0B00_0001);
    IpAddr::V4(Ipv4Addr::from(NEXT.fetch_add(1, Ordering::Relaxed)))
}

fn no_document() -> utoipa::openapi::OpenApi {
    utoipa::openapi::OpenApi::default()
}

/// A module that has only routes.
pub const fn module(routes: fn(Router<AppState>) -> Router<AppState>) -> ModuleDef {
    ModuleDef {
        name: "acc",
        routes,
        openapi: no_document,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

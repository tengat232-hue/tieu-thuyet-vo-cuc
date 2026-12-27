//! Shared by the acceptance tests of PL-02 in `server`: the people of
//! `docs/release-1/tests/README.md`, the application with a fixed clock, and requests.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/PL-02/`.
#![allow(dead_code)]

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Request, request};
use axum::{Extension, Router};
use http_body_util::BodyExt;
use kernel::{Actor, AppError, Capability, FixedClock, RequestId, RoleKey, Timestamp, UserId};
use platform::testing::TestDb;
use platform::{AppState, Config, ModuleDef, Ports, Registry};
use serde_json::Value;
use tower::ServiceExt;

pub const ORIGIN: &str = "https://thuvienvocuc.example";
pub const TOKEN: &str = "k3v0Yx1zq5m8Qd2Rf7Lh4Tn6Wb9Pc0Js1Ga3Ue5Xi7o";
/// The address of nginx, as `VOCUC_TRUSTED_PROXY` names it.
pub const PROXY: &str = "172.30.0.1";

pub fn repo_root() -> PathBuf {
    std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        PathBuf::from,
    )
}

/// DOMAIN section 4, written out.
const READER: &str =
    "library.manage comment.create rating.create report.create author.profile.create";
const AUTHOR: &str = "story.create story.manage.own chapter.manage.own media.upload \
     comment.hide.own_story comment.reply.as_author";
const MODERATION: &str = "moderation.queue.view story.review chapter.review story.hide.any \
     chapter.hide.any comment.hide.any user.view user.suspend";
const SUPPORT: &str = "user.view user.suspend";
const ADMIN: &str = "moderation.queue.view story.review chapter.review story.hide.any \
     chapter.hide.any comment.hide.any user.view user.suspend content.takedown user.ban \
     user.roles.assign role.manage settings.manage flags.manage ranking.manage \
     announcement.manage audit.view admin.dashboard.view";

pub fn capabilities(names: &str) -> Vec<Capability> {
    names
        .split_whitespace()
        .map(|name| name.parse().expect("a capability"))
        .collect()
}

/// When this session entered its last accepted code, as seen from the clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mfa {
    Never,
    Ago(Duration),
    InFuture(Duration),
}

pub const MINUTE_AGO: Mfa = Mfa::Ago(Duration::from_secs(60));

#[derive(Clone, Copy, Debug)]
pub struct Person {
    pub name: &'static str,
    roles: &'static [&'static str],
    capabilities: &'static [&'static str],
    pub verified: bool,
    pub mfa: Mfa,
    is_owner: bool,
}

const fn person(
    name: &'static str,
    roles: &'static [&'static str],
    capabilities: &'static [&'static str],
    mfa: Mfa,
) -> Person {
    Person {
        name,
        roles,
        capabilities,
        verified: true,
        mfa,
        is_owner: false,
    }
}

pub const GUEST: Person = person("guest", &[], &[], Mfa::Never);
/// A suspended and a banned person: the session layer makes them guests (BACKEND section 3).
pub const SON: Person = person("son", &[], &[], Mfa::Never);
pub const TU: Person = person("tu", &[], &[], Mfa::Never);
pub const LAN: Person = Person {
    verified: false,
    ..person("lan", &["reader"], &[READER], Mfa::Never)
};
pub const BINH: Person = person("binh", &["reader"], &[READER], Mfa::Never);
pub const MAI: Person = person("mai", &["reader"], &[READER], Mfa::Never);
pub const CHI: Person = person("chi", &["reader", "author"], &[READER, AUTHOR], Mfa::Never);
pub const DUNG: Person = person("dung", &["reader", "author"], &[READER, AUTHOR], Mfa::Never);
pub const VY: Person = person(
    "vy",
    &["staff", "staff-moderation"],
    &[READER, MODERATION],
    Mfa::Never,
);
pub const HA: Person = person(
    "ha",
    &["staff", "staff-moderation"],
    &[READER, MODERATION],
    MINUTE_AGO,
);
pub const KHOA: Person = person(
    "khoa",
    &["staff", "staff-support"],
    &[READER, SUPPORT],
    MINUTE_AGO,
);
pub const PHUC: Person = person("phuc", &["admin"], &[READER, AUTHOR, ADMIN], MINUTE_AGO);
pub const AN: Person = Person {
    is_owner: true,
    ..person(
        "an",
        &["admin"],
        &[READER, AUTHOR, ADMIN, "owner.transfer"],
        MINUTE_AGO,
    )
};
/// Roles without rights, and a right without the usual role: only the right counts.
pub const ONLY_ROLES: Person = person("only roles", &["admin", "author"], &[], MINUTE_AGO);
pub const ONLY_RIGHTS: Person = person(
    "only rights",
    &["reader"],
    &["story.create user.view"],
    MINUTE_AGO,
);

impl Person {
    pub const fn with(self, mfa: Mfa) -> Self {
        Self { mfa, ..self }
    }

    pub fn is_guest(&self) -> bool {
        self.roles.is_empty()
    }

    pub fn has(&self, capability: Capability) -> bool {
        self.capabilities
            .iter()
            .any(|names| capabilities(names).contains(&capability))
    }

    /// The actor that the session layer would put into the request. A new id each time, so
    /// that no limit counts two requests together.
    pub fn actor(&self, now: Timestamp) -> Option<Actor> {
        match self.name {
            "guest" => return None,
            "son" | "tu" => return Some(Actor::Guest { device: None }),
            _ => {}
        }
        Some(Actor::User {
            id: UserId::new(),
            roles: self
                .roles
                .iter()
                .map(|r| RoleKey((*r).to_owned()))
                .collect(),
            capabilities: self
                .capabilities
                .iter()
                .flat_map(|names| capabilities(names))
                .collect(),
            verified: self.verified,
            mfa_at: match self.mfa {
                Mfa::Never => None,
                Mfa::Ago(age) => Some(Timestamp::from_offset(now.as_offset() - age)),
                Mfa::InFuture(wait) => Some(now.add(wait)),
            },
            is_owner: self.is_owner,
        })
    }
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

pub struct App {
    pub router: Router,
    pub clock: Arc<FixedClock>,
    pub state: AppState,
    _db: TestDb,
}

impl App {
    /// The whole server with these modules; `extra` lies outside `/api/v1`.
    pub async fn new(modules: &[ModuleDef], extra: Router<AppState>) -> Self {
        let _ = log();
        let db = TestDb::new().await;
        let settings = HashMap::from([
            (
                "VOCUC_DATABASE_URL".to_owned(),
                "postgres://app@127.0.0.1:1/vocuc".to_owned(),
            ),
            ("VOCUC_PUBLIC_ORIGIN".to_owned(), ORIGIN.to_owned()),
            ("VOCUC_TRUSTED_PROXY".to_owned(), PROXY.to_owned()),
            ("VOCUC_COOKIE_KEY".to_owned(), "01".repeat(32)),
            ("VOCUC_MFA_KEY".to_owned(), "02".repeat(32)),
        ]);
        let clock = Arc::new(FixedClock::new(start()));
        let state = AppState {
            db: db.db.clone(),
            ports: Arc::new(Ports::default()),
            config: Arc::new(Config::from_map(&settings).expect("valid test config")),
            clock: clock.clone(),
            registry: Arc::new(Registry::build(modules).expect("the parts fit together")),
        };
        Self {
            router: server::http::build_router(state.clone(), modules, extra),
            clock,
            state,
            _db: db,
        }
    }

    pub fn now(&self) -> Timestamp {
        self.state.clock.now()
    }

    pub async fn send(&self, request: Request<Body>) -> Answer {
        answer(self.router.clone(), request).await
    }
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

/// A request from this end of the connection, without anything else.
pub fn bare(method: &str, uri: &str, peer: IpAddr) -> request::Builder {
    Request::builder()
        .method(method)
        .uri(uri)
        .extension(ConnectInfo(SocketAddr::new(peer, 9)))
}

/// A request as our own website sends it, from a new address.
pub fn from_browser(method: &str, uri: &str) -> request::Builder {
    with_token(bare(method, uri, new_address()))
}

pub fn with_token(request: request::Builder) -> request::Builder {
    request
        .header("origin", ORIGIN)
        .header("cookie", format!("a=1; __Host-vc_csrf={TOKEN}; b=2"))
        .header("x-csrf-token", TOKEN)
}

pub fn by(request: request::Builder, person: &Person, now: Timestamp) -> request::Builder {
    match person.actor(now) {
        Some(actor) => request.extension(actor),
        None => request,
    }
}

pub type Reply = Result<axum::response::Response, axum::response::Response>;

/// The error form for the handlers of the tests.
pub fn failed(error: &AppError, id: &RequestId) -> axum::response::Response {
    platform::http::error_response(error, id)
}

pub type Id = Extension<RequestId>;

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

/// A body whose length nobody announces.
pub fn in_pieces(length: usize) -> Body {
    let whole = Bytes::from(vec![b'a'; length]);
    let pieces: Vec<Result<Bytes, io::Error>> = (0..length)
        .step_by(16_000)
        .map(|from| Ok(whole.slice(from..length.min(from + 16_000))))
        .collect();
    Body::from_stream(futures::stream::iter(pieces))
}

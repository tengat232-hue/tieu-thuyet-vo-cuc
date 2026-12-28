//! Shared by the acceptance tests of ID-01: the people of
//! `docs/release-1/tests/README.md` as rows of the database, the whole application with the
//! rights of `vocuc_app` and a fixed clock, and browsers that keep their cookies.
//!
//! The root of a test file needs `mod wire` (`support/id01_wire.rs`) and `mod app` as well:
//! `support/id01_app.rs` in `identity`, `support/id01_server.rs` in `server`.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-01/`.
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use argon2::password_hash::{PasswordHasher, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use axum::body::Body;
use axum::extract::{ConnectInfo, Request};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use governance::api::{Flag, set_flag};
use kernel::{Actor, Capability, Clock, FixedClock, Timestamp, UserId};
use platform::access::Session;
use platform::ports::{Captcha, PortError};
use platform::testing::TestDb;
use platform::{AppState, Config, Db, Ports, Registry};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tokio::sync::{Mutex, OwnedMutexGuard};

use crate::wire::{self, Answer, ORIGIN, PROXY, TOKEN};

pub const SESSION: &str = "__Host-vc_session";
pub const DEVICE: &str = "__Host-vc_dev2";
pub const CSRF: &str = "__Host-vc_csrf";
pub const LOGGED_IN: &str = "vc_li";

/// The password of everybody, in composed form.
pub const PASSWORD: &str = "Kiếm Tôn Vô Cực 🗡 2027";
/// The same one as some keyboards send it.
pub const PASSWORD_DECOMPOSED: &str =
    "Kie\u{302}\u{301}m To\u{302}n Vo\u{302} Cu\u{31b}\u{323}c 🗡 2027";
pub const WRONG: &str = "Kiếm Tôn Vô Cực 🗡 2028";

pub const DAY: u64 = 86_400;

/// Argon2id with the values of BACKEND section 4.
pub fn argon2id() -> Argon2<'static> {
    let params = Params::new(19 * 1024, 2, 1, None).expect("valid parameters");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

static HASH: LazyLock<String> = LazyLock::new(|| {
    let salt = SaltString::encode_b64(b"acceptance-id-01").expect("a salt");
    argon2id()
        .hash_password(PASSWORD.as_bytes(), &salt)
        .expect("a hash")
        .to_string()
});

/// The limits, the places for hashing and the flags may belong to the process, so the tests
/// of one file run one after the other.
static ALONE: LazyLock<Arc<Mutex<()>>> = LazyLock::new(Arc::default);
static NEXT: AtomicU32 = AtomicU32::new(1);
/// How often the handler of `POST /acc/change` ran.
pub static CHANGES: AtomicUsize = AtomicUsize::new(0);

/// `good` is right, with `down` the service cannot be reached.
struct TokenCaptcha;

#[async_trait::async_trait]
impl Captcha for TokenCaptcha {
    async fn verify(&self, token: &str, _ip: IpAddr) -> Result<bool, PortError> {
        match token {
            "down" => Err(PortError::Unavailable("the test says so".to_owned())),
            token => Ok(token == "good"),
        }
    }
}

/// What the session layer says about the caller.
async fn who(request: Request) -> Json<Value> {
    Json(match request.extensions().get::<Actor>() {
        None | Some(Actor::Guest { .. }) => json!({ "guest": true }),
        Some(Actor::User {
            id,
            roles,
            capabilities,
            verified,
            mfa_at,
            is_owner,
        }) => {
            let roles: BTreeSet<&str> = roles.iter().map(|r| r.0.as_str()).collect();
            let right: Capability = "story.create".parse().expect("a capability");
            json!({
                "guest": false,
                "id": id.as_uuid(),
                "roles": roles,
                "mayWrite": capabilities.contains(right),
                "verified": verified,
                "mfa": mfa_at.is_some(),
                "owner": is_owner,
            })
        }
    })
}

async fn change(_: Session) -> StatusCode {
    CHANGES.fetch_add(1, Ordering::SeqCst);
    StatusCode::NO_CONTENT
}

fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/acc/who", get(who).post(who))
        .route("/acc/change", post(change))
}

pub fn url_as(database: &str, role: &str) -> String {
    let admin =
        std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL must be set");
    let mut url = url::Url::parse(&admin).expect("valid test database URL");
    url.set_path(database);
    url.query_pairs_mut()
        .append_pair("options", &format!("-c role={role}"));
    url.into()
}

/// A new database in which `vocuc_app` has its rights of the server.
pub async fn database() -> TestDb {
    let db = TestDb::new().await;
    sqlx::raw_sql(
        "do $$ begin
             perform pg_advisory_xact_lock(120012); -- tests run at the same time
             if not exists (select from pg_roles where rolname = 'vocuc_app') then
                 create role vocuc_app;
             end if;
         end $$;
         grant usage on schema identity, governance, platform to vocuc_app;
         grant select, insert, update, delete
             on all tables in schema identity, governance, platform to vocuc_app;
         grant usage on all sequences in schema identity, governance, platform to vocuc_app;
         grant execute on all functions in schema identity to vocuc_app;
         revoke update, delete on identity.security_events, governance.audit_log from vocuc_app",
    )
    .execute(db.db.pool())
    .await
    .expect("give the rights");
    db
}

pub struct Account {
    pub id: UserId,
    pub email: String,
}

pub struct Site {
    pub router: Router,
    pub clock: Arc<FixedClock>,
    pub state: AppState,
    /// The view of the test. The application has a pool of its own, `state.db`.
    pub look: PgPool,
    pub db: TestDb,
    _alone: OwnedMutexGuard<()>,
}

impl Site {
    /// `captcha`: the flag of this name. Only one site lives at a time.
    pub async fn new(captcha: bool) -> Self {
        let alone = ALONE.clone().lock_owned().await;
        let db = database().await;
        let look = db.db.pool().clone();
        set_flag(
            &mut look.acquire().await.expect("a connection"),
            Flag::Captcha,
            captcha,
            None,
        )
        .await
        .expect("set the flag");
        let settings = HashMap::from([
            (
                "VOCUC_DATABASE_URL".to_owned(),
                url_as(db.name(), "vocuc_app"),
            ),
            ("VOCUC_DB_POOL".to_owned(), "5".to_owned()),
            ("VOCUC_PUBLIC_ORIGIN".to_owned(), ORIGIN.to_owned()),
            ("VOCUC_TRUSTED_PROXY".to_owned(), PROXY.to_owned()),
            ("VOCUC_COOKIE_KEY".to_owned(), "01".repeat(32)),
            ("VOCUC_MFA_KEY".to_owned(), "02".repeat(32)),
        ]);
        let config = Config::from_map(&settings).expect("valid test config");
        let mut modules = crate::app::modules();
        modules.push(wire::module(routes));
        let clock = Arc::new(FixedClock::new(wire::start()));
        let state = AppState {
            db: Db::connect(&config).await.expect("connect as vocuc_app"),
            ports: Arc::new(Ports {
                captcha: Arc::new(TokenCaptcha),
                ..Ports::default()
            }),
            config: Arc::new(config),
            clock: clock.clone(),
            registry: Arc::new(Registry::build(&modules).expect("the parts fit together")),
        };
        Self {
            router: crate::app::router(state.clone(), &modules),
            clock,
            state,
            look,
            db,
            _alone: alone,
        }
    }

    pub fn now(&self) -> Timestamp {
        self.clock.now()
    }

    pub fn pass(&self, seconds: u64) {
        self.clock.advance(Duration::from_secs(seconds));
    }

    /// One of the people, under an address that no other test has.
    pub async fn person(&self, name: &str) -> Account {
        let (roles, status): (&[&str], &str) = match name {
            "an" | "phuc" => (&["admin"], "active"),
            "ha" | "vy" => (&["staff", "staff-moderation"], "active"),
            "khoa" => (&["staff", "staff-support"], "active"),
            "chi" | "dung" => (&["reader", "author"], "active"),
            "binh" | "mai" => (&["reader"], "active"),
            "lan" => (&["reader"], "unverified"),
            "son" => (&["reader"], "suspended"),
            "tu" => (&["reader"], "banned"),
            other => panic!("nobody is called {other}"),
        };
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let id = UserId::new();
        let email = format!("{name}.{number}@example.com");
        let now = self.now().as_offset();
        let two_factors = ["an", "phuc", "ha", "khoa"].contains(&name);
        sqlx::query(
            "insert into identity.users (id, handle, email, display_name, status,
                 email_verified_at, suspended_until, totp_enabled_at, totp_secret_enc, is_owner)
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(id.as_uuid())
        .bind(format!("{name}_{number}"))
        .bind(&email)
        .bind(name)
        .bind(status)
        .bind((status != "unverified").then_some(now))
        .bind((status == "suspended").then_some(now + Duration::from_secs(7_200)))
        .bind(two_factors.then_some(now))
        .bind(two_factors.then_some(vec![7_u8; 48]))
        .bind(name == "an")
        .execute(&self.look)
        .await
        .unwrap_or_else(|e| panic!("insert {name}: {e}"));
        sqlx::query("insert into identity.credentials (user_id, password_hash) values ($1, $2)")
            .bind(id.as_uuid())
            .bind(HASH.as_str())
            .execute(&self.look)
            .await
            .expect("insert the password");
        for role in roles {
            self.give_role(id, role).await;
        }
        Account { id, email }
    }

    pub async fn give_role(&self, user: UserId, role: &str) {
        let given = sqlx::query(
            "insert into identity.user_roles (user_id, role_id)
             select $1, id from identity.roles where key::text = $2",
        )
        .bind(user.as_uuid())
        .bind(role)
        .execute(&self.look)
        .await
        .expect("give the role");
        assert_eq!(given.rows_affected(), 1, "{role}");
    }

    /// A session that another process made: only its row exists. Answers with the cookie.
    pub async fn session(&self, user: UserId, mfa: bool) -> String {
        let secret: [u8; 32] = Sha256::digest(UserId::new().to_string()).into();
        let now = self.now().as_offset();
        sqlx::query(
            "insert into identity.sessions (id, user_id, token_hash, created_at, last_seen_at,
                 idle_expires_at, absolute_expires_at, mfa_at)
             values ($1, $2, $3, $4, $4, $5, $6, $7)",
        )
        .bind(UserId::new().as_uuid())
        .bind(user.as_uuid())
        .bind(Sha256::digest(secret).to_vec())
        .bind(now)
        .bind(now + Duration::from_secs(30 * DAY))
        .bind(now + Duration::from_secs(90 * DAY))
        .bind(mfa.then_some(now))
        .execute(&self.look)
        .await
        .expect("insert the session");
        base64url(&secret)
    }

    pub async fn sessions_of(&self, user: UserId) -> i64 {
        self.count(
            "select count(*) from identity.sessions where user_id = $1",
            user,
        )
        .await
    }

    pub async fn count(&self, sql: &str, user: UserId) -> i64 {
        sqlx::query_scalar(sql)
            .bind(user.as_uuid())
            .fetch_one(&self.look)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"))
    }

    pub async fn run(&self, sql: &str, user: UserId) {
        sqlx::query(sql)
            .bind(user.as_uuid())
            .execute(&self.look)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
    }

    /// Everything the database knows about an account. Two equal texts: nothing changed.
    pub async fn picture(&self, user: UserId) -> String {
        sqlx::query_scalar(
            "select concat_ws(E'\\n',
                 (select u::text from identity.users u where id = $1),
                 (select c::text from identity.credentials c where user_id = $1),
                 (select string_agg(s::text, ';' order by s.id)
                    from identity.sessions s where user_id = $1),
                 (select string_agg(r::text, ';' order by r.role_id)
                    from identity.user_roles r where user_id = $1),
                 (select count(*) from identity.security_events),
                 (select count(*) from governance.audit_log))",
        )
        .bind(user.as_uuid())
        .fetch_one(&self.look)
        .await
        .expect("read the account")
    }

    pub async fn send(&self, request: Request) -> Answer {
        wire::answer(self.router.clone(), request).await
    }
}

/// A browser behind nginx. It keeps its cookies and sends the token against CSRF.
#[derive(Clone, Debug)]
pub struct Browser {
    pub address: IpAddr,
    pub cookies: BTreeMap<String, String>,
}

impl Browser {
    pub fn new() -> Self {
        Self::at(wire::new_address())
    }

    pub fn at(address: IpAddr) -> Self {
        Self {
            address,
            cookies: BTreeMap::from([(CSRF.to_owned(), TOKEN.to_owned())]),
        }
    }

    pub fn with(mut self, name: &str, value: &str) -> Self {
        self.cookies.insert(name.to_owned(), value.to_owned());
        self
    }

    pub fn cookie(&self, name: &str) -> &str {
        self.cookies
            .get(name)
            .unwrap_or_else(|| panic!("no cookie {name}"))
    }

    pub fn request(&self, method: &str, path: &str, body: Option<&Value>) -> Request {
        let cookies: Vec<String> = self
            .cookies
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        let proxy: IpAddr = PROXY.parse().expect("an address");
        axum::http::Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"))
            .extension(ConnectInfo(SocketAddr::new(proxy, 9)))
            .header("x-real-ip", self.address.to_string())
            .header("origin", ORIGIN)
            .header("user-agent", "Acceptance/1.0")
            .header("cookie", cookies.join("; "))
            .header("x-csrf-token", self.cookie(CSRF))
            .header("content-type", "application/json")
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .expect("a request")
    }

    /// Takes over what the answer says about cookies.
    pub fn keep(&mut self, answer: &Answer) {
        for (name, cookie) in set_cookies(answer) {
            if cookie.has("max-age=0") {
                self.cookies.remove(&name);
            } else {
                self.cookies.insert(name, cookie.value);
            }
        }
    }

    pub async fn send(&mut self, site: &Site, method: &str, path: &str) -> Answer {
        let answer = site.send(self.request(method, path, None)).await;
        self.keep(&answer);
        answer
    }

    pub async fn login(&mut self, site: &Site, email: &str, password: &str) -> Answer {
        self.login_with(site, email, password, None).await
    }

    pub async fn login_with(
        &mut self,
        site: &Site,
        email: &str,
        password: &str,
        captcha: Option<&str>,
    ) -> Answer {
        let mut body = json!({ "email": email, "password": password });
        if let Some(captcha) = captcha {
            body["captcha"] = captcha.into();
        }
        let answer = site
            .send(self.request("POST", "/auth/login", Some(&body)))
            .await;
        self.keep(&answer);
        answer
    }

    /// The body of `/acc/who`.
    pub async fn who(&self, site: &Site) -> Value {
        let answer = site.send(self.request("GET", "/acc/who", None)).await;
        assert_eq!(answer.seen(), (200, ""), "{}", answer.body);
        answer.body
    }

    pub async fn is_guest(&self, site: &Site) -> bool {
        self.who(site).await["guest"] == true
    }

    /// Status and code of an unsafe request for people with a session.
    pub async fn change(&self, site: &Site) -> (u16, String) {
        let before = CHANGES.load(Ordering::SeqCst);
        let answer = site.send(self.request("POST", "/acc/change", None)).await;
        let ran = CHANGES.load(Ordering::SeqCst) - before;
        assert_eq!(ran, usize::from(answer.status == 204), "{}", answer.body);
        (answer.status, answer.code().to_owned())
    }
}

/// Logs in and insists that it works.
pub async fn logged_in(site: &Site, email: &str) -> Browser {
    let mut browser = Browser::new();
    let answer = browser.login(site, email, PASSWORD).await;
    assert_eq!(answer.seen(), (200, ""), "{email}: {}", answer.body);
    assert!(browser.cookies.contains_key(SESSION), "{email}: no session");
    browser
}

#[derive(Clone, Debug)]
pub struct SetCookie {
    pub value: String,
    /// In lower case.
    pub attributes: BTreeSet<String>,
}

impl SetCookie {
    pub fn has(&self, attribute: &str) -> bool {
        self.attributes.contains(attribute)
    }
}

pub fn set_cookies(answer: &Answer) -> BTreeMap<String, SetCookie> {
    let mut all = BTreeMap::new();
    for header in answer.headers.get_all("set-cookie") {
        let text = header.to_str().expect("text");
        let mut parts = text.split(';').map(str::trim);
        let (name, value) = parts
            .next()
            .and_then(|p| p.split_once('='))
            .expect("name=value");
        let cookie = SetCookie {
            value: value.to_owned(),
            attributes: parts.map(str::to_lowercase).collect(),
        };
        assert!(
            all.insert(name.to_owned(), cookie).is_none(),
            "{name} is set twice"
        );
    }
    all
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64 for URLs, without padding.
pub fn base64url(bytes: &[u8]) -> String {
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let bits = chunk
            .iter()
            .enumerate()
            .fold(0_u32, |all, (i, b)| all | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..=chunk.len() {
            text.push(char::from(ALPHABET[(bits >> (18 - 6 * i)) as usize & 63]));
        }
    }
    text
}

/// The 32 bytes of a session cookie; anything but the one right form is a failure.
pub fn token_bytes(cookie: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    let (mut bits, mut have) = (0_u32, 0);
    for c in cookie.bytes() {
        let six = ALPHABET.iter().position(|a| *a == c).expect("base64url");
        bits = (bits << 6) | u32::try_from(six).expect("below 64");
        have += 6;
        if have >= 8 {
            have -= 8;
            bytes.push(u8::try_from((bits >> have) & 255).expect("a byte"));
        }
    }
    assert_eq!(bytes.len(), 32, "{} characters", cookie.len());
    assert_eq!(base64url(&bytes), cookie, "not the canonical form");
    bytes
}

/// The text with another character at this place, which is base64url as well.
pub fn altered(text: &str, place: usize) -> String {
    let mut bytes = text.as_bytes().to_vec();
    bytes[place] = if bytes[place] == b'A' { b'B' } else { b'A' };
    String::from_utf8(bytes).expect("still text")
}

/// The text with the same bit changed in two neighbours: a comparison that adds up the
/// differences in the wrong way sees none.
pub fn altered_twice(text: &str, place: usize) -> String {
    let mut bytes = text.as_bytes().to_vec();
    bytes[place] ^= 1;
    bytes[place + 1] ^= 1;
    String::from_utf8(bytes).expect("still text")
}

struct Counter(Arc<AtomicUsize>);

impl tracing::Subscriber for Counter {
    fn enabled(&self, meta: &tracing::Metadata<'_>) -> bool {
        meta.target() == "sqlx::query"
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, _: &tracing::Event<'_>) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// Counts the SQL statements of this thread while it lives (sqlx reports each one). The test
/// needs a runtime with one thread.
pub struct Statements {
    count: Arc<AtomicUsize>,
    _guard: tracing::subscriber::DefaultGuard,
}

impl Statements {
    /// Proves on the way that it really counts.
    pub async fn count(site: &Site) -> Self {
        let count = Arc::new(AtomicUsize::new(0));
        let guard = tracing::subscriber::set_default(Counter(count.clone()));
        let counter = Self {
            count,
            _guard: guard,
        };
        let mut conn = site.state.db.pool().acquire().await.expect("a connection");
        counter.taken();
        for _ in 0..2 {
            sqlx::query("select 1").execute(&mut *conn).await.unwrap();
        }
        assert_eq!(counter.taken(), 2, "sqlx no longer reports its statements");
        counter
    }

    /// How many since the last call.
    pub fn taken(&self) -> usize {
        self.count.swap(0, Ordering::SeqCst)
    }
}

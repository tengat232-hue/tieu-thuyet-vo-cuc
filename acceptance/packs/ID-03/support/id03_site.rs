//! Shared by the acceptance tests of ID-03 in `identity`: the people of
//! `docs/release-1/tests/README.md` with real second factors, the parts of this crate behind
//! the session layer of ID-01, browsers that keep their cookies, and a worker for the jobs.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-03/`.
use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr};
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use argon2::password_hash::{PasswordHasher, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use axum::body::{Body, to_bytes};
use axum::extract::Request;
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{Next, from_fn, from_fn_with_state};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use governance::api::{Flag, set_flag};
use identity::api::{PARTS, capabilities, session_layer};
use kernel::{Actor, Clock, Ctx, FixedClock, RequestId, RoleKey, Timestamp, UserId};
use platform::access::Session;
use platform::http::ClientIp;
use platform::jobs::{
    JobContext, JobError, JobHandlerDef, NewJob, WorkerOptions, enqueue, run_worker_with_ports,
};
use platform::ports::FakeAlerter;
use platform::testing::TestDb;
use platform::{AppState, Config, Db, ModuleDef, Ports, Registry};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tokio::sync::{Mutex, Notify, OwnedMutexGuard};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

pub const SESSION: &str = "__Host-vc_session";
pub const PASSWORD: &str = "Kiếm Tôn Vô Cực 🗡 2027";
pub const WRONG: &str = "Kiếm Tôn Vô Cực 🗡 2028";
/// `VOCUC_MFA_KEY` of these tests.
pub const MFA_KEY: [u8; 32] = [2; 32];
/// The kinds of the jobs that this module enqueues.
pub const MAIL: &str = "identity.email_send";
pub const ALERT: &str = "identity.security_alert";
pub const END: &str = "identity.end_suspension";
/// Nothing may take longer than this.
pub const LIMIT: Duration = Duration::from_secs(20);

static HASH: LazyLock<String> = LazyLock::new(|| {
    let params = Params::new(19 * 1024, 2, 1, None).expect("valid parameters");
    let salt = SaltString::encode_b64(b"acceptance-id-03").expect("a salt");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password(PASSWORD.as_bytes(), &salt)
        .expect("a hash")
        .to_string()
});
/// Limits and caches belong to the process, so the tests run one after the other.
static ALONE: LazyLock<Arc<Mutex<()>>> = LazyLock::new(Arc::default);
static NEXT: AtomicU32 = AtomicU32::new(1);

pub fn at(text: &str) -> Timestamp {
    serde_json::from_value(json!(text)).expect("a time")
}

/// The code of RFC 6238 (SHA-1, 30 s, 6 digits), written a second time for the tests.
pub fn code_at(secret: &[u8], step: u64) -> String {
    use hmac::{Hmac, Mac};
    let mut mac = <Hmac<sha1::Sha1> as Mac>::new_from_slice(secret).expect("any length");
    mac.update(&step.to_be_bytes());
    let hash = mac.finalize().into_bytes();
    let start = usize::from(hash[19] & 15);
    let four: [u8; 4] = hash[start..start + 4].try_into().expect("four bytes");
    let number = (u32::from_be_bytes(four) & 0x7fff_ffff) % 1_000_000;
    format!("{number:06}")
}

/// The stored form: 12 bytes nonce, then the encrypted secret with its tag. Bound to the user.
pub fn encrypt(secret: &[u8], user: UserId) -> Vec<u8> {
    let cipher = Aes256Gcm::new_from_slice(&MFA_KEY).expect("32 bytes");
    let nonce: [u8; 12] = Sha256::digest(UserId::new().to_string())[..12]
        .try_into()
        .expect("12 bytes");
    let id = user.as_uuid();
    let payload = Payload {
        msg: secret,
        aad: id.as_bytes(),
    };
    let sealed = cipher
        .encrypt(Nonce::from_slice(&nonce), payload)
        .expect("encrypt");
    [nonce.to_vec(), sealed].concat()
}

/// `None`: the text does not belong to this user.
pub fn decrypt(stored: &[u8], user: UserId) -> Option<Vec<u8>> {
    let cipher = Aes256Gcm::new_from_slice(&MFA_KEY).expect("32 bytes");
    let id = user.as_uuid();
    let payload = Payload {
        msg: &stored[12..],
        aad: id.as_bytes(),
    };
    cipher
        .decrypt(Nonce::from_slice(&stored[..12]), payload)
        .ok()
}

/// What the session layer says about the caller.
async fn who(request: Request) -> Json<Value> {
    Json(match request.extensions().get::<Actor>() {
        None | Some(Actor::Guest { .. }) => json!({ "guest": true }),
        Some(Actor::User { id, mfa_at, .. }) => {
            json!({ "guest": false, "id": id.as_uuid(), "mfa": mfa_at.is_some() })
        }
    })
}

async fn change(_: Session) -> StatusCode {
    StatusCode::NO_CONTENT
}

fn own_routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/acc/who", get(who))
        .route("/acc/change", post(change))
}

/// What `server` says about every request: its number, and the address nginx has seen.
async fn arrive(mut request: Request, next: Next) -> Response {
    let address = request
        .headers()
        .get("x-real-ip")
        .and_then(|v| v.to_str().ok()?.parse().ok())
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
    let id = UserId::new().to_string();
    let number = id.parse().expect("a header");
    request.extensions_mut().insert(ClientIp(address));
    request.extensions_mut().insert(RequestId(id));
    let mut response = next.run(request).await;
    response.headers_mut().insert("x-request-id", number);
    response
}

/// Notified by [`marker`], the last job of a run.
static DONE: Notify = Notify::const_new();

fn marker(_: JobContext, _: Value) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async {
        DONE.notify_one();
        Ok(())
    })
}

async fn database() -> TestDb {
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

#[derive(Clone)]
pub struct Account {
    pub id: UserId,
    pub handle: String,
    pub email: String,
    /// The secret of the second factor, for those who have one.
    pub secret: [u8; 20],
}

pub struct Site {
    pub router: Router,
    pub clock: Arc<FixedClock>,
    pub state: AppState,
    /// The view of the test. The application has a pool of its own with fewer rights.
    pub look: PgPool,
    _db: TestDb,
    _alone: OwnedMutexGuard<()>,
}

impl Site {
    pub async fn new() -> Self {
        Self::starting(at("2027-01-15T10:00:00Z")).await
    }

    pub async fn starting(start: Timestamp) -> Self {
        let alone = ALONE.clone().lock_owned().await;
        let db = database().await;
        let look = db.db.pool().clone();
        let mut conn = look.acquire().await.expect("a connection");
        set_flag(&mut conn, Flag::Captcha, false, None)
            .await
            .expect("set the flag");
        drop(conn);
        let admin =
            std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL must be set");
        let mut url = url::Url::parse(&admin).expect("valid test database URL");
        url.set_path(db.name());
        url.query_pairs_mut()
            .append_pair("options", "-c role=vocuc_app");
        let settings = HashMap::from([
            ("VOCUC_DATABASE_URL".to_owned(), url.into()),
            ("VOCUC_DB_POOL".to_owned(), "5".to_owned()),
            (
                "VOCUC_PUBLIC_ORIGIN".to_owned(),
                "https://thuvienvocuc.example".to_owned(),
            ),
            ("VOCUC_COOKIE_KEY".to_owned(), "01".repeat(32)),
            ("VOCUC_MFA_KEY".to_owned(), "02".repeat(32)),
        ]);
        let config = Config::from_map(&settings).expect("valid test config");
        let mut modules: Vec<ModuleDef> = vec![identity::module()];
        modules.extend_from_slice(PARTS);
        let clock = Arc::new(FixedClock::new(start));
        let state = AppState {
            db: Db::connect(&config).await.expect("connect as vocuc_app"),
            ports: Arc::new(Ports::default()),
            config: Arc::new(config),
            clock: clock.clone(),
            registry: Arc::new(Registry::build(&modules).expect("the parts fit together")),
        };
        let mut api = own_routes(Router::new());
        for module in &modules {
            api = (module.routes)(api);
        }
        let router = Router::new()
            .nest(
                "/api/v1",
                api.layer(from_fn_with_state(state.clone(), session_layer)),
            )
            .layer(from_fn(arrive))
            .with_state(state.clone());
        Self {
            router,
            clock,
            state,
            look,
            _db: db,
            _alone: alone,
        }
    }

    pub fn now(&self) -> Timestamp {
        self.clock.now()
    }

    pub fn pass(&self, seconds: u64) {
        self.clock.advance(Duration::from_secs(seconds));
    }

    /// The number of the current 30 seconds.
    pub fn step(&self) -> u64 {
        u64::try_from(self.now().as_offset().unix_timestamp()).expect("after 1970") / 30
    }

    /// The right code of this moment.
    pub fn code(&self, account: &Account) -> String {
        code_at(&account.secret, self.step())
    }

    /// One of the people, under a handle and an address that no other test has.
    pub async fn person(&self, name: &str) -> Account {
        let (roles, status): (&[&str], &str) = match name {
            "an" | "phuc" => (&["admin"], "active"),
            "ha" | "vy" => (&["staff", "staff-moderation"], "active"),
            "khoa" => (&["staff", "staff-support"], "active"),
            "chi" => (&["reader", "author"], "active"),
            "binh" | "mai" => (&["reader"], "active"),
            "lan" => (&["reader"], "unverified"),
            "tu" => (&["reader"], "banned"),
            other => panic!("nobody is called {other}"),
        };
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let id = UserId::new();
        let secret: [u8; 20] = Sha256::digest(id.to_string())[..20]
            .try_into()
            .expect("20 bytes");
        let account = Account {
            id,
            handle: format!("{name}_{number}"),
            email: format!("{name}.{number}@example.com"),
            secret,
        };
        let now = self.now().as_offset();
        sqlx::query(
            "insert into identity.users
                 (id, handle, email, display_name, status, email_verified_at, is_owner)
             values ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(id.as_uuid())
        .bind(&account.handle)
        .bind(&account.email)
        .bind(name)
        .bind(status)
        .bind((status != "unverified").then_some(now))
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
            sqlx::query(
                "insert into identity.user_roles (user_id, role_id)
                 select $1, id from identity.roles where key::text = $2",
            )
            .bind(id.as_uuid())
            .bind(role)
            .execute(&self.look)
            .await
            .expect("give the role");
        }
        if ["an", "phuc", "ha", "khoa"].contains(&name) {
            self.second_factor(&account).await;
        }
        account
    }

    /// Switches the second factor on, as the application would have stored it.
    pub async fn second_factor(&self, account: &Account) {
        sqlx::query(
            "update identity.users
             set totp_secret_enc = $2, totp_enabled_at = $3, mfa_key_id = $4 where id = $1",
        )
        .bind(account.id.as_uuid())
        .bind(encrypt(&account.secret, account.id))
        .bind(self.now().as_offset())
        .bind(key_id())
        .execute(&self.look)
        .await
        .expect("store the secret");
    }

    /// A browser with a session that another process made: only its row exists.
    pub async fn browser(&self, account: &Account, mfa: bool) -> Browser {
        let secret: [u8; 32] = Sha256::digest(UserId::new().to_string()).into();
        let now = self.now().as_offset();
        sqlx::query(
            "insert into identity.sessions (id, user_id, token_hash, created_at, last_seen_at,
                 idle_expires_at, absolute_expires_at, mfa_at)
             values ($1, $2, $3, $4, $4, $5, $6, $7)",
        )
        .bind(UserId::new().as_uuid())
        .bind(account.id.as_uuid())
        .bind(Sha256::digest(secret).to_vec())
        .bind(now)
        .bind(now + Duration::from_secs(30 * 86_400))
        .bind(now + Duration::from_secs(90 * 86_400))
        .bind(mfa.then_some(now))
        .execute(&self.look)
        .await
        .expect("insert the session");
        let mut browser = Browser::new();
        browser
            .cookies
            .insert(SESSION.to_owned(), base64url(&secret));
        browser
    }

    /// The caller of a facade.
    pub async fn ctx(&self, account: &Account) -> Ctx {
        let mut conn = self.look.acquire().await.expect("a connection");
        let capabilities = capabilities(&mut conn, account.id)
            .await
            .expect("the capabilities");
        let roles = self.roles(account).await;
        Ctx {
            actor: Actor::User {
                id: account.id,
                roles: roles.into_iter().map(RoleKey).collect(),
                capabilities,
                verified: true,
                mfa_at: Some(self.now()),
                is_owner: account.handle.starts_with("an_"),
            },
            request_id: RequestId("acc-ctx".to_owned()),
            now: self.now(),
        }
    }

    pub async fn roles(&self, account: &Account) -> Vec<String> {
        sqlx::query_scalar(
            "select r.key::text from identity.user_roles u
             join identity.roles r on r.id = u.role_id where u.user_id = $1 order by 1",
        )
        .bind(account.id.as_uuid())
        .fetch_all(&self.look)
        .await
        .expect("the roles")
    }

    pub async fn run(&self, sql: &str, account: &Account) {
        sqlx::query(sql)
            .bind(account.id.as_uuid())
            .execute(&self.look)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
    }

    /// A number or a truth about one account.
    pub async fn count(&self, sql: &str, account: &Account) -> i64 {
        sqlx::query_scalar(sql)
            .bind(account.id.as_uuid())
            .fetch_one(&self.look)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"))
    }

    pub async fn events(&self, account: &Account, kind: &str) -> i64 {
        let sql = format!(
            "select count(*) from identity.security_events where user_id = $1 and kind = '{kind}'"
        );
        self.count(&sql, account).await
    }

    /// The payloads of all jobs of this kind, the oldest first.
    pub async fn jobs(&self, kind: &str) -> Vec<Value> {
        sqlx::query_scalar("select payload from platform.jobs where kind = $1 order by id")
            .bind(kind)
            .fetch_all(&self.look)
            .await
            .expect("the jobs")
    }

    /// Everything the database knows about an account, and how much was reported about anybody.
    /// Two equal texts: nothing changed.
    pub async fn picture(&self, account: &Account) -> String {
        sqlx::query_scalar(
            "select concat_ws(E'\\n',
                 (select u::text from identity.users u where id = $1),
                 (select string_agg(s::text, ';' order by s.id)
                    from identity.sessions s where user_id = $1),
                 (select string_agg(r::text, ';' order by r.role_id)
                    from identity.user_roles r where user_id = $1),
                 (select count(*) from identity.security_events),
                 (select count(*) from governance.audit_log),
                 (select count(*) from platform.jobs))",
        )
        .bind(account.id.as_uuid())
        .fetch_one(&self.look)
        .await
        .expect("read the account")
    }

    /// Runs these jobs of the application in a real worker and answers with the alerts sent.
    /// The jobs that wait in the table are thrown away first.
    pub async fn work(&self, kind: &'static str, payloads: Vec<Value>) -> Vec<String> {
        let mut conn = self.look.acquire().await.expect("a connection");
        sqlx::query("delete from platform.jobs")
            .execute(&mut *conn)
            .await
            .expect("empty the table");
        let mut jobs: Vec<(&'static str, Value)> = payloads
            .into_iter()
            .map(|payload| (kind, payload))
            .collect();
        jobs.push(("acc.marker", json!({})));
        let long_ago = Timestamp::now().as_offset() - Duration::from_secs(3_600);
        for (place, (kind, payload)) in (0_u64..).zip(jobs) {
            let job = NewJob {
                kind,
                payload,
                run_at: Some(Timestamp::from_offset(
                    long_ago + Duration::from_secs(place),
                )),
                ..NewJob::default()
            };
            enqueue(&mut conn, job).await.expect("enqueue");
        }
        drop(conn);
        let alerter = Arc::new(FakeAlerter::default());
        let ports = Arc::new(Ports {
            alerter: alerter.clone(),
            ..Ports::default()
        });
        let mut handlers = self.state.registry.job_handlers();
        handlers.push(JobHandlerDef {
            kind: "acc.marker",
            handler: marker,
            timeout: LIMIT,
        });
        let options = WorkerOptions {
            concurrency: 1,
            poll_interval: Duration::from_millis(10),
            ..WorkerOptions::default()
        };
        let stop = CancellationToken::new();
        let worker = tokio::spawn(run_worker_with_ports(
            self.state.db.clone(),
            ports,
            handlers,
            options,
            stop.clone(),
        ));
        tokio::time::timeout(LIMIT, DONE.notified())
            .await
            .expect("the jobs end");
        stop.cancel();
        tokio::time::timeout(LIMIT, worker)
            .await
            .expect("the worker ends")
            .expect("the worker does not panic");
        let failed: Vec<String> =
            sqlx::query_scalar("select last_error from platform.jobs where last_error is not null")
                .fetch_all(&self.look)
                .await
                .expect("the errors");
        assert!(failed.is_empty(), "{kind}: {failed:?}");
        let sent = alerter.sent.lock().expect("the alerts");
        sent.iter().map(|alert| alert.text.clone()).collect()
    }

    pub async fn send(&self, request: Request) -> Answer {
        answer(self.router.clone(), request).await
    }
}

pub struct Answer {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Value,
}

impl Answer {
    /// Status and code; the code is empty when there is no error.
    pub fn seen(&self) -> (u16, &str) {
        let code = self.body["error"]["code"].as_str().unwrap_or_default();
        (self.status, code)
    }

    /// The names of the fields that an error blames.
    pub fn fields(&self) -> Vec<&str> {
        self.body["error"]["fields"]
            .as_object()
            .map(|fields| fields.keys().map(String::as_str).collect())
            .unwrap_or_default()
    }
}

pub async fn answer(router: Router, request: Request) -> Answer {
    let response = router.oneshot(request).await.expect("an answer");
    let (parts, body) = response.into_parts();
    let bytes = to_bytes(body, 1 << 20).await.expect("the body");
    Answer {
        status: parts.status.as_u16(),
        headers: parts.headers,
        body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    }
}

/// A browser at an address that no other one has. It keeps its cookies.
#[derive(Clone, Debug)]
pub struct Browser {
    pub address: IpAddr,
    pub cookies: BTreeMap<String, String>,
}

impl Browser {
    pub fn new() -> Self {
        Self {
            address: Self::new_address(),
            cookies: BTreeMap::new(),
        }
    }

    pub fn new_address() -> IpAddr {
        IpAddr::V4(Ipv4Addr::from(
            0x0B00_0000 + NEXT.fetch_add(1, Ordering::Relaxed),
        ))
    }

    /// The same cookies in another network.
    pub fn elsewhere(&self) -> Self {
        Self {
            address: Self::new_address(),
            cookies: self.cookies.clone(),
        }
    }

    pub fn request(&self, method: &str, path: &str, body: &Value) -> Request {
        let cookies: Vec<String> = self
            .cookies
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        axum::http::Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"))
            .header("x-real-ip", self.address.to_string())
            .header("user-agent", "Acceptance/1.0")
            .header("cookie", cookies.join("; "))
            .header("content-type", "application/json")
            .body(if body.is_null() {
                Body::empty()
            } else {
                Body::from(body.to_string())
            })
            .expect("a request")
    }

    pub async fn send(&mut self, site: &Site, method: &str, path: &str, body: Value) -> Answer {
        let answer = site.send(self.request(method, path, &body)).await;
        for header in answer.headers.get_all("set-cookie") {
            let text = header.to_str().expect("text");
            let (name, rest) = text.split_once('=').expect("name=value");
            let value = rest.split(';').next().unwrap_or_default();
            if text.to_lowercase().contains("max-age=0") {
                self.cookies.remove(name);
            } else {
                self.cookies.insert(name.to_owned(), value.to_owned());
            }
        }
        answer
    }

    pub async fn get(&mut self, site: &Site, path: &str) -> Answer {
        self.send(site, "GET", path, Value::Null).await
    }

    pub async fn post(&mut self, site: &Site, path: &str, body: Value) -> Answer {
        self.send(site, "POST", path, body).await
    }

    pub async fn login(&mut self, site: &Site, account: &Account) -> Answer {
        let body = json!({ "email": account.email, "password": PASSWORD });
        self.post(site, "/auth/login", body).await
    }

    /// The first step of a login with two factors.
    pub async fn ticket(&mut self, site: &Site, account: &Account) -> String {
        let answer = self.login(site, account).await;
        assert_eq!(answer.seen(), (200, ""), "{}", answer.body);
        assert_eq!(answer.body["mfaRequired"], true);
        assert!(
            !answer.headers.contains_key("set-cookie"),
            "a cookie before the code"
        );
        answer.body["mfaTicket"]
            .as_str()
            .expect("a ticket")
            .to_owned()
    }

    pub async fn who(&mut self, site: &Site) -> Value {
        let answer = self.get(site, "/acc/who").await;
        assert_eq!(answer.seen(), (200, ""), "{}", answer.body);
        answer.body
    }
}

/// The first 8 hex digits of the SHA-256 of the key.
pub fn key_id() -> String {
    hex(&Sha256::digest(MFA_KEY)[..4])
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Base64 for URLs, without padding.
fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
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

/// Base32 of RFC 4648 without padding: capital letters and 2 to 7.
pub fn from_base32(text: &str) -> Vec<u8> {
    let (mut bytes, mut bits, mut have) = (Vec::new(), 0_u32, 0);
    for c in text.bytes() {
        let five = match c {
            b'A'..=b'Z' => c - b'A',
            b'2'..=b'7' => c - b'2' + 26,
            _ => panic!("{text} is not base32"),
        };
        bits = ((bits << 5) | u32::from(five)) & 0xffff;
        have += 5;
        if have >= 8 {
            have -= 8;
            bytes.push((bits >> have) as u8);
        }
    }
    bytes
}

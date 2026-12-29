//! Shared by the acceptance tests of ID-02: the people of `docs/release-1/tests/README.md`,
//! the parts of `identity` behind the session layer of ID-01, browsers that keep their
//! cookies, a post office, and a hand that runs the waiting jobs at the time of the test.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-02/`.
use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr};
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, LazyLock, Mutex as Lock, OnceLock};
use std::time::Duration;

use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use argon2::password_hash::{PasswordHasher, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::Request;
use axum::http::HeaderMap;
use axum::middleware::{Next, from_fn, from_fn_with_state};
use axum::response::Response;
use governance::api::{Flag, SettingKey, set_flag, set_setting};
use identity::api::events::UserDeletedV1;
use identity::api::{PARTS, session_layer};
use kernel::{Clock, Event, FixedClock, RequestId, Timestamp, UserId};
use platform::http::ClientIp;
use platform::jobs::{JobContext, JobError, JobHandlerDef};
use platform::ports::{Captcha, Mail, Mailer, PortError};
use platform::testing::TestDb;
use platform::{AppState, Config, Db, ModuleDef, Ports, Registry, SubscriptionDef};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tokio::sync::{Mutex, OwnedMutexGuard};
use tokio::task::JoinSet;
use tower::ServiceExt;

pub const ORIGIN: &str = "https://thuvienvocuc.example";
pub const SESSION: &str = "__Host-vc_session";
pub const DEVICE: &str = "__Host-vc_dev2";
pub const PASSWORD: &str = "Kiếm Tôn Vô Cực 🗡 2027";
pub const WRONG: &str = "Kiếm Tôn Vô Cực 🗡 2028";
pub const NEW: &str = "Đêm trăng trên núi 🌙 88";
/// The jobs of this module, and the alert of ID-03.
pub const MAIL: &str = "identity.email_send";
pub const FINISH: &str = "identity.finish_deletions";
pub const ALERT: &str = "identity.security_alert";
/// The job of a module that listens to the event of this one.
pub const GONE: &str = "acc.gone";
/// The pages that a mail links to.
pub const CONFIRM: &str = "xac-minh-email";
pub const RESET: &str = "dat-lai-mat-khau";
pub const HOUR: u64 = 3_600;
pub const DAY: u64 = 86_400;
/// Nothing may take longer than this.
pub const LIMIT: Duration = Duration::from_secs(20);

pub const BAD: (u16, &str) = (401, "auth.bad_credentials");
pub const REQUIRED: (u16, &str) = (401, "auth.required");
pub const INVALID: (u16, &str) = (401, "auth.token_invalid");
pub const EXPIRED: (u16, &str) = (401, "auth.token_expired");
pub const CAPTCHA: (u16, &str) = (403, "auth.captcha_failed");
pub const WEAK: (u16, &str) = (422, "auth.password_weak");
pub const LIMITED: (u16, &str) = (429, "request.rate_limited");
pub const DONE: (u16, &str) = (204, "");

static HASH: LazyLock<String> = LazyLock::new(|| {
    let params = Params::new(19 * 1024, 2, 1, None).expect("valid parameters");
    let salt = SaltString::encode_b64(b"acceptance-id-02").expect("a salt");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password(PASSWORD.as_bytes(), &salt)
        .expect("a hash")
        .to_string()
});
/// Limits and caches belong to the process, so the tests run one after the other.
static ALONE: LazyLock<Arc<Mutex<()>>> = LazyLock::new(Arc::default);
static NEXT: AtomicU32 = AtomicU32::new(1);

/// A number that no other call gets.
pub fn unique() -> u32 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Only "good" is right. "down": the service does not answer.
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

/// Keeps the mails, or refuses them. While it works, nobody may hold a connection to the
/// database: a slow mail server would use up the pool.
#[derive(Default)]
pub struct Post {
    pub sent: Lock<Vec<Mail>>,
    pub trouble: Lock<Option<PortError>>,
    pool: OnceLock<PgPool>,
}

#[async_trait::async_trait]
impl Mailer for Post {
    async fn send(&self, mail: Mail) -> Result<(), PortError> {
        let pool = self.pool.get().expect("the site is open");
        let all_back = async {
            while pool.num_idle() < pool.size() as usize {
                tokio::task::yield_now().await;
            }
        };
        assert!(
            tokio::time::timeout(LIMIT / 4, all_back).await.is_ok(),
            "a connection is held while a mail is sent"
        );
        if let Some(trouble) = self.trouble.lock().expect("the trouble").clone() {
            return Err(trouble);
        }
        self.sent.lock().expect("the mails").push(mail);
        Ok(())
    }
}

impl Post {
    /// All mails to this address, the oldest first.
    pub fn to(&self, address: &str) -> Vec<Mail> {
        let sent = self.sent.lock().expect("the mails");
        sent.iter().filter(|m| m.to == address).cloned().collect()
    }

    pub fn count(&self) -> usize {
        self.sent.lock().expect("the mails").len()
    }

    /// The token in the last mail to this address, which must link to this page.
    pub fn token(&self, address: &str, page: &str) -> String {
        let mail = self.to(address).pop().expect("a mail");
        token_in(&mail, page).unwrap_or_else(|| panic!("no link to {page}: {}", mail.text))
    }
}

/// The token behind the `#` of the link to this page.
pub fn token_in(mail: &Mail, page: &str) -> Option<String> {
    let link = format!("{ORIGIN}/{page}#");
    let (_, rest) = mail.text.split_once(&link)?;
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .unwrap_or(rest.len());
    Some(rest[..end].to_owned())
}

/// The module that listens. Its job is only counted, never run.
fn listen(_: JobContext, _: Value) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async { Ok(()) })
}

const LISTENER: ModuleDef = ModuleDef {
    name: "acc",
    routes: |router| router,
    openapi: utoipa::openapi::OpenApi::default,
    jobs: &[JobHandlerDef {
        kind: GONE,
        handler: listen,
        timeout: LIMIT,
    }],
    subscriptions: &[SubscriptionDef {
        event_kind: UserDeletedV1::KIND,
        handler_kind: GONE,
    }],
    schedules: &[],
    error_codes: &[],
    background: &[],
};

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
    pub post: Arc<Post>,
    /// The view of the test. The application has a pool of its own with fewer rights.
    pub look: PgPool,
    _db: TestDb,
    _alone: OwnedMutexGuard<()>,
}

impl Site {
    /// Every site says itself what its flags and settings are: the test before may have
    /// stopped in the middle, and the cache of the process outlives it.
    pub async fn new() -> Self {
        let alone = ALONE.clone().lock_owned().await;
        let db = database().await;
        let look = db.db.pool().clone();
        let admin =
            std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL must be set");
        let mut url = url::Url::parse(&admin).expect("valid test database URL");
        url.set_path(db.name());
        url.query_pairs_mut()
            .append_pair("options", "-c role=vocuc_app");
        let settings = HashMap::from([
            ("VOCUC_DATABASE_URL".to_owned(), url.into()),
            ("VOCUC_DB_POOL".to_owned(), "5".to_owned()),
            ("VOCUC_PUBLIC_ORIGIN".to_owned(), ORIGIN.to_owned()),
            ("VOCUC_COOKIE_KEY".to_owned(), "01".repeat(32)),
            ("VOCUC_MFA_KEY".to_owned(), "02".repeat(32)),
        ]);
        let config = Config::from_map(&settings).expect("valid test config");
        let mut modules: Vec<ModuleDef> = vec![identity::module(), LISTENER];
        modules.extend_from_slice(PARTS);
        let start = serde_json::from_value(json!("2027-01-15T10:00:00Z")).expect("a time");
        let clock = Arc::new(FixedClock::new(start));
        let post = Arc::new(Post::default());
        let ports = Ports {
            captcha: Arc::new(TokenCaptcha),
            mailer: post.clone(),
            ..Ports::from_config(&config)
        };
        let state = AppState {
            db: Db::connect(&config).await.expect("connect as vocuc_app"),
            ports: Arc::new(ports),
            config: Arc::new(config),
            clock: clock.clone(),
            registry: Arc::new(Registry::build(&modules).expect("the parts fit together")),
        };
        post.pool.set(state.db.pool().clone()).expect("once");
        let mut api = Router::new();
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
        let site = Self {
            router,
            clock,
            state,
            post,
            look,
            _db: db,
            _alone: alone,
        };
        site.flag(Flag::Captcha, false).await;
        site.flag(Flag::Registration, true).await;
        site.mails_per_day(200).await;
        site
    }

    pub async fn flag(&self, flag: Flag, on: bool) {
        let mut conn = self.look.acquire().await.expect("a connection");
        set_flag(&mut conn, flag, on, None)
            .await
            .expect("set the flag");
    }

    pub async fn mails_per_day(&self, number: u32) {
        let mut conn = self.look.acquire().await.expect("a connection");
        let key = SettingKey::LimitsMailsPerDay;
        set_setting(&mut conn, key, &json!(number), None)
            .await
            .expect("set the budget");
    }

    pub fn now(&self) -> Timestamp {
        self.clock.now()
    }

    pub fn pass(&self, seconds: u64) {
        self.clock.advance(Duration::from_secs(seconds));
    }

    /// The right code of this moment.
    pub fn code(&self, account: &Account) -> String {
        let seconds = self.now().as_offset().unix_timestamp();
        code_at(&account.secret, u64::try_from(seconds).expect("now") / 30)
    }

    /// One of the people, under a handle and an address that no other test has.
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
        let number = unique();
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
            "insert into identity.users (id, handle, email, display_name, status,
                 email_verified_at, is_owner, suspended_until)
             values ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(id.as_uuid())
        .bind(&account.handle)
        .bind(&account.email)
        .bind(name)
        .bind(status)
        .bind((status != "unverified").then_some(now))
        .bind(name == "an")
        .bind((status == "suspended").then_some(now + Duration::from_secs(2 * HOUR)))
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

    /// Switches the second factor on, as ID-03 would have stored it, with two recovery codes.
    pub async fn second_factor(&self, account: &Account) {
        sqlx::query(
            "with codes as (
                 insert into identity.recovery_codes (user_id, code_hash)
                 values ($1, $4), ($1, $5))
             update identity.users
             set totp_secret_enc = $2, totp_enabled_at = $3, mfa_key_id = $6 where id = $1",
        )
        .bind(account.id.as_uuid())
        .bind(encrypt(&account.secret, account.id))
        .bind(self.now().as_offset())
        .bind(Sha256::digest(b"one").to_vec())
        .bind(Sha256::digest(b"two").to_vec())
        .bind(hex(&Sha256::digest([2_u8; 32])[..4]))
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
        .bind(now + Duration::from_secs(30 * DAY))
        .bind(now + Duration::from_secs(90 * DAY))
        .bind(mfa.then_some(now))
        .execute(&self.look)
        .await
        .expect("insert the session");
        let mut browser = Browser::new();
        let cookie = base64url(&secret);
        browser.cookies.insert(SESSION.to_owned(), cookie);
        browser
    }

    /// An open token that no mail has announced: only its row exists.
    pub async fn plant_token(&self, account: &Account, purpose: &str, seconds: u64) -> String {
        let secret: [u8; 32] = Sha256::digest(UserId::new().to_string()).into();
        sqlx::query(
            "insert into identity.email_tokens (token_hash, user_id, purpose, expires_at)
             values ($1, $2, $3, $4)",
        )
        .bind(Sha256::digest(secret).to_vec())
        .bind(account.id.as_uuid())
        .bind(purpose)
        .bind(self.now().as_offset() + Duration::from_secs(seconds))
        .execute(&self.look)
        .await
        .expect("insert the token");
        base64url(&secret)
    }

    pub async fn run(&self, sql: &str, account: &Account) {
        sqlx::query(sql)
            .bind(account.id.as_uuid())
            .execute(&self.look)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
    }

    /// A number about one account.
    pub async fn count(&self, sql: &str, account: &Account) -> i64 {
        sqlx::query_scalar(sql)
            .bind(account.id.as_uuid())
            .fetch_one(&self.look)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"))
    }

    /// The state of an account; is its address confirmed; has it left.
    pub async fn state_of(&self, account: &Account) -> (String, bool, bool) {
        sqlx::query_as(
            "select status, email_verified_at is not null, deleted_at is not null
             from identity.users where id = $1",
        )
        .bind(account.id.as_uuid())
        .fetch_one(&self.look)
        .await
        .expect("the state")
    }

    pub async fn events(&self, account: &Account, kind: &str) -> i64 {
        let sql = format!(
            "select count(*) from identity.security_events where user_id = $1 and kind = '{kind}'"
        );
        self.count(&sql, account).await
    }

    /// The account that was registered with this address.
    pub async fn registered(&self, email: &str) -> Account {
        let (id, handle): (uuid::Uuid, String) =
            sqlx::query_as("select id, handle::text from identity.users where email::text = $1")
                .bind(email)
                .fetch_one(&self.look)
                .await
                .unwrap_or_else(|e| panic!("{email}: {e}"));
        Account {
            id: UserId::from_uuid(id),
            handle,
            email: email.to_owned(),
            secret: [0; 20],
        }
    }

    /// The payloads of all waiting jobs of this kind, the oldest first.
    pub async fn jobs(&self, kind: &str) -> Vec<Value> {
        sqlx::query_scalar(
            "select payload from platform.jobs
             where kind = $1 and finished_at is null order by id",
        )
        .bind(kind)
        .fetch_all(&self.look)
        .await
        .expect("the jobs")
    }

    /// Everything the database knows about an account, and how much there is of everything
    /// else that a request could leave behind. Two equal texts: nothing changed.
    pub async fn picture(&self, account: &Account) -> String {
        sqlx::query_scalar(
            "select concat_ws(E'\\n',
                 (select u::text from identity.users u where id = $1),
                 (select c::text from identity.credentials c where user_id = $1),
                 (select string_agg(s::text, ';' order by s.id)
                    from identity.sessions s where user_id = $1),
                 (select string_agg(t::text, ';' order by t.token_hash)
                    from identity.email_tokens t where user_id = $1),
                 (select string_agg(r::text, ';' order by r.role_id)
                    from identity.user_roles r where user_id = $1),
                 (select string_agg(c::text, ';' order by c.code_hash)
                    from identity.recovery_codes c where user_id = $1),
                 (select count(*) from identity.users),
                 (select count(*) from identity.security_events),
                 (select count(*) from governance.audit_log),
                 (select count(*) from platform.jobs))",
        )
        .bind(account.id.as_uuid())
        .fetch_one(&self.look)
        .await
        .expect("read the account")
    }

    /// What the worker gives to a job, but with the time of the test.
    pub fn context(&self) -> JobContext {
        JobContext {
            db: self.state.db.clone(),
            clock: self.clock.clone(),
            job_id: 1,
            attempt: 1,
            ports: self.state.ports.clone(),
            registry: self.state.registry.clone(),
        }
    }

    /// Runs one job as the worker does, but at the time of the test.
    pub async fn work(&self, kind: &str, payload: Value) -> Result<(), JobError> {
        let handlers = self.state.registry.job_handlers();
        let job = handlers
            .iter()
            .find(|job| job.kind == kind)
            .unwrap_or_else(|| panic!("no handler for {kind}"));
        tokio::time::timeout(LIMIT, (job.handler)(self.context(), payload))
            .await
            .unwrap_or_else(|_| panic!("{kind} hangs"))
    }

    /// Runs one job, which must end well.
    pub async fn work_well(&self, kind: &str, payload: Value) {
        if let Err(JobError::Retry(e) | JobError::Permanent(e)) = self.work(kind, payload).await {
            panic!("{kind}: {e:#}");
        }
    }

    /// The final deletion of every account whose 30 days are over.
    pub async fn finish(&self) {
        self.work_well(FINISH, json!({})).await;
    }

    /// Takes the waiting mail jobs out of the table.
    pub async fn take_mails(&self) -> Vec<Value> {
        let jobs = self.jobs(MAIL).await;
        sqlx::query("delete from platform.jobs where kind = $1")
            .bind(MAIL)
            .execute(&self.look)
            .await
            .expect("take the jobs");
        jobs
    }

    /// Runs all waiting mail jobs; each of them must end well.
    pub async fn deliver(&self) {
        for payload in self.take_mails().await {
            self.work_well(MAIL, payload).await;
        }
    }

    /// Asks for a new password, and answers with the token of the mail.
    pub async fn reset_token(&self, account: &Account) -> String {
        let mails = self.post.to(&account.email).len();
        let answer = Browser::new().ask_reset(self, &account.email).await;
        assert_eq!(answer.seen(), (202, ""), "{}", answer.body);
        self.deliver().await;
        assert_eq!(self.post.to(&account.email).len(), mails + 1, "one mail");
        self.post.token(&account.email, RESET)
    }

    /// Sends these requests at the same moment.
    pub async fn together(&self, requests: Vec<Request>) -> Vec<Answer> {
        let mut running = JoinSet::new();
        for request in requests {
            running.spawn(answer(self.router.clone(), request));
        }
        tokio::time::timeout(LIMIT, running.join_all())
            .await
            .expect("the requests end")
    }
}

pub struct Answer {
    pub status: u16,
    pub headers: HeaderMap,
    pub text: String,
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

    /// All that the caller sees, without the number of the request.
    pub fn everything(&self) -> String {
        let number = self.headers["x-request-id"].to_str().expect("text");
        let mut headers = self.headers.clone();
        headers.remove("x-request-id");
        let text = self.text.replace(number, "-");
        format!("{} {headers:?} {text}", self.status)
    }

    pub fn sets(&self, cookie: &str) -> bool {
        let start = format!("{cookie}=");
        self.headers
            .get_all("set-cookie")
            .iter()
            .any(|h| h.to_str().is_ok_and(|text| text.starts_with(&start)))
    }
}

async fn answer(router: Router, request: Request) -> Answer {
    let response = router.oneshot(request).await.expect("an answer");
    let (parts, body) = response.into_parts();
    let bytes = to_bytes(body, 1 << 20).await.expect("the body");
    Answer {
        status: parts.status.as_u16(),
        headers: parts.headers,
        text: String::from_utf8_lossy(&bytes).into_owned(),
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
            address: IpAddr::V4(Ipv4Addr::from(0x0B00_0000 + unique())),
            cookies: BTreeMap::new(),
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
        let request = self.request(method, path, &body);
        let answer = answer(site.router.clone(), request).await;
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

    pub async fn post(&mut self, site: &Site, path: &str, body: Value) -> Answer {
        self.send(site, "POST", path, body).await
    }

    pub async fn login(&mut self, site: &Site, email: &str, password: &str) -> Answer {
        let body = json!({ "email": email, "password": password });
        self.post(site, "/auth/login", body).await
    }

    pub async fn ask_reset(&mut self, site: &Site, email: &str) -> Answer {
        let body = json!({ "email": email, "captcha": "good" });
        self.post(site, "/auth/password-reset", body).await
    }

    pub async fn confirm_reset(&mut self, site: &Site, token: &str, password: &str) -> Answer {
        let body = json!({ "token": token, "password": password });
        self.post(site, "/auth/password-reset/confirm", body).await
    }

    pub async fn verify(&mut self, site: &Site, token: &str, password: Option<&str>) -> Answer {
        let body = match password {
            Some(password) => json!({ "token": token, "password": password }),
            None => json!({ "token": token }),
        };
        self.post(site, "/auth/verify-email", body).await
    }

    pub async fn me(&mut self, site: &Site) -> Answer {
        self.send(site, "GET", "/me", Value::Null).await
    }

    pub async fn is_guest(&mut self, site: &Site) -> bool {
        let answer = self.me(site).await;
        match answer.seen() {
            (200, "") => false,
            REQUIRED => true,
            other => panic!("{other:?}: {}", answer.text),
        }
    }
}

/// A body for `POST /auth/register`.
pub fn form(email: &str, handle: &str, password: &str) -> Value {
    json!({ "email": email, "handle": handle, "password": password, "captcha": "good",
        "consent": true })
}

/// The code of RFC 6238 (SHA-1, 30 s, 6 digits).
fn code_at(secret: &[u8], step: u64) -> String {
    use hmac::{Hmac, Mac};
    let mut mac = <Hmac<sha1::Sha1> as Mac>::new_from_slice(secret).expect("any length");
    mac.update(&step.to_be_bytes());
    let hash = mac.finalize().into_bytes();
    let start = usize::from(hash[19] & 15);
    let four: [u8; 4] = hash[start..start + 4].try_into().expect("four bytes");
    let number = (u32::from_be_bytes(four) & 0x7fff_ffff) % 1_000_000;
    format!("{number:06}")
}

/// The stored form of a secret: 12 bytes nonce, then the encrypted secret with its tag.
fn encrypt(secret: &[u8], user: UserId) -> Vec<u8> {
    let cipher = Aes256Gcm::new_from_slice(&[2; 32]).expect("32 bytes");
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

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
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

/// The hash that the database holds of a token: SHA-256 of its 32 bytes. Anything but the
/// one right form of a token is a failure.
pub fn stored_hash(token: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    let (mut bits, mut have) = (0_u32, 0);
    for c in token.bytes() {
        let six = ALPHABET.iter().position(|a| *a == c).expect("base64url");
        bits = (bits << 6) | u32::try_from(six).expect("below 64");
        have += 6;
        if have >= 8 {
            have -= 8;
            bytes.push(u8::try_from((bits >> have) & 255).expect("a byte"));
        }
    }
    assert_eq!(bytes.len(), 32, "{} characters", token.len());
    assert_eq!(base64url(&bytes), token, "not the canonical form");
    Sha256::digest(&bytes).to_vec()
}

//! `password` part (ID-01): the policy, Argon2id hashing behind a small
//! gate, and the login throttling of ALGORITHMS-R1 section 5.
//! `POST /me/password` is declared here and built by ID-02.

use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::Duration;

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::post;
use kernel::{AppError, RequestId, Timestamp, UserId};
use platform::http::error_response;
use platform::{AppState, ModuleDef};
use rand::{RngCore as _, rngs::OsRng};
use sha2::{Digest, Sha256};
use sqlx::{Acquire as _, PgConnection};
use time::OffsetDateTime;
use tokio::sync::Semaphore;
use unicode_normalization::UnicodeNormalization as _;

use crate::api::dto::ChangePasswordRequest;

/// A password that fits the policy, in NFC. Never printed.
pub(crate) struct Password(String);

/// The common passwords: sorted 8-byte SHA-256 prefixes, 800 KB in the
/// binary. Source and licence: `common-passwords.SOURCE.md`.
static COMMON: &[u8] = include_bytes!("common-passwords.bin");

/// A fixed hash with the same parameters, so an unknown account costs the
/// same work as a known one.
const DUMMY: &str = "$argon2id$v=19$m=19456,t=2,p=1$dm9jdWMtZHVtbXktc2FsdA$SnLQqgUovgaN4WIzKQvyr9kmNvIbzi8PyPnUwEaUAr8";

pub(crate) fn normalize(password: &str) -> String {
    password.nfc().collect()
}

fn weak(reason: &'static str) -> AppError {
    AppError::invalid(
        "auth.password_weak",
        BTreeMap::from([("password".to_owned(), reason)]),
    )
}

/// 8-128 characters after NFC, and not one of the 100,000 most common
/// passwords (compared after NFC and in lower case).
pub(crate) fn policy(password: &str) -> Result<Password, AppError> {
    let password = normalize(password);
    let characters = password.chars().count();
    if characters < 8 {
        return Err(weak("too_short"));
    }
    if characters > 128 {
        return Err(weak("too_long"));
    }
    let lowered = password.to_lowercase();
    let digest = Sha256::digest(lowered.as_bytes());
    if COMMON
        .as_chunks::<8>()
        .0
        .binary_search(&digest[..8].try_into().expect("8 bytes"))
        .is_ok()
    {
        return Err(weak("not_allowed"));
    }
    Ok(Password(password))
}

fn argon2id() -> Argon2<'static> {
    let params = Params::new(19 * 1024, 2, 1, None).expect("the parameters of BACKEND section 4");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

/// At most 4 hashes run at once (19 MiB each) and 20 wait; the next one
/// gets `auth.busy`. Whoever waits holds no database connection, and a
/// waiter that goes away gives its place back.
static PLACES: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(24)));
static RUNNING: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(4)));

pub(crate) fn busy() -> AppError {
    AppError {
        code: "auth.busy",
        status: 503,
        fields: None,
        source: None,
        details: None,
    }
}

async fn gated<T, F>(job: F) -> Result<T, AppError>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let place = Arc::clone(&PLACES)
        .try_acquire_owned()
        .map_err(|_| busy())?;
    let running = Arc::clone(&RUNNING)
        .acquire_owned()
        .await
        .map_err(|_| busy())?;
    tokio::task::spawn_blocking(move || {
        let _place = place;
        let _running = running;
        job()
    })
    .await
    .map_err(|error| AppError::internal(error.into()))
}

pub(crate) async fn hash(password: Password) -> Result<String, AppError> {
    gated(move || {
        let mut salt = [0_u8; 16];
        OsRng.fill_bytes(&mut salt);
        let salt = SaltString::encode_b64(&salt).expect("16 bytes are a salt");
        argon2id()
            .hash_password(password.0.as_bytes(), &salt)
            .expect("hashing with the parameters of BACKEND section 4")
            .to_string()
    })
    .await
}

/// One hash of work, whether the account has a password or not.
pub(crate) async fn verify(password: String, stored: Option<String>) -> Result<bool, AppError> {
    gated(move || {
        let text = stored.as_deref().unwrap_or(DUMMY);
        let parsed = PasswordHash::new(text)
            .unwrap_or_else(|_| PasswordHash::new(DUMMY).expect("the dummy hash is a PHC string"));
        let matches = argon2id()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok();
        stored.is_some() && matches
    })
    .await
}

/// The one way to a new password (ID-02 calls it, ID-03 relies on it): the
/// policy, the hash, `password_version` grows, the code step opens again.
pub(crate) async fn set_password(
    conn: &mut PgConnection,
    user: UserId,
    password: &str,
) -> Result<(), AppError> {
    let stored = hash(policy(password)?).await?;
    let mut tx = conn
        .begin()
        .await
        .map_err(|e| AppError::internal(e.into()))?;
    let changed = sqlx::query(
        "update identity.users
         set password_version = password_version + 1, mfa_failures = 0,
             mfa_locked_at = null, updated_at = now()
         where id = $1",
    )
    .bind(user.as_uuid())
    .execute(&mut *tx)
    .await
    .map_err(|e| AppError::internal(e.into()))?
    .rows_affected();
    if changed == 0 {
        return Err(AppError::not_found("auth.user_not_found"));
    }
    sqlx::query(
        "insert into identity.credentials (user_id, password_hash, password_changed_at)
         values ($1, $2, now())
         on conflict (user_id) do update
         set password_hash = excluded.password_hash,
             password_changed_at = excluded.password_changed_at",
    )
    .bind(user.as_uuid())
    .bind(stored)
    .execute(&mut *tx)
    .await
    .map_err(|e| AppError::internal(e.into()))?;
    tx.commit().await.map_err(|e| AppError::internal(e.into()))
}

// ---------------------------------------------------------------- throttling

/// The address a limit counts: the whole IPv4 address, 64 bits of IPv6.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Prefix {
    V4([u8; 4]),
    V6([u8; 8]),
}

impl Prefix {
    pub(crate) fn of(ip: IpAddr) -> Self {
        match ip.to_canonical() {
            IpAddr::V4(ip) => Self::V4(ip.octets()),
            IpAddr::V6(ip) => {
                let mut prefix = [0; 8];
                prefix.copy_from_slice(&ip.octets()[..8]);
                Self::V6(prefix)
            }
        }
    }
}

/// The delay after failure `k` of limit A: 5 free, then
/// min(15 min, 30 s * 2^(k-5)).
fn delay(failures: u32) -> Duration {
    match failures {
        0..=4 => Duration::ZERO,
        5 => Duration::from_secs(30),
        6 => Duration::from_secs(60),
        7 => Duration::from_secs(120),
        8 => Duration::from_secs(240),
        9 => Duration::from_secs(480),
        _ => Duration::from_mins(15),
    }
}

#[derive(Default)]
struct Address {
    failures: u32,
    in_flight: u32,
    next_allowed: Option<OffsetDateTime>,
    last_failure: Option<OffsetDateTime>,
}

/// One failure of limit B; `try_id` is set while the try is in flight, so a
/// try counts from the moment it is let in.
struct Failure {
    at: OffsetDateTime,
    try_id: Option<u64>,
}

#[derive(Default)]
struct Throttle {
    by_address: HashMap<(String, Prefix), Address>,
    by_account: HashMap<String, Vec<Failure>>,
    next_try: u64,
    pruned_at: Option<OffsetDateTime>,
}

static THROTTLE: Mutex<Option<Throttle>> = Mutex::new(None);

fn throttle() -> std::sync::MutexGuard<'static, Option<Throttle>> {
    THROTTLE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn wait_seconds(until: OffsetDateTime, now: OffsetDateTime) -> u64 {
    let left = until - now;
    u64::try_from(left.whole_seconds())
        .unwrap_or(0)
        .saturating_add(u64::from(left.subsec_nanoseconds() > 0))
        .max(1)
}

pub(crate) fn rate_limited(wait: u64) -> (AppError, u64) {
    (
        AppError {
            code: "request.rate_limited",
            status: 429,
            fields: None,
            source: None,
            details: None,
        },
        wait,
    )
}

/// A login try that was let in. It counts against both limits until it is
/// resolved: `fail`, `right`, or dropped (captcha refused, busy, the
/// browser went away), which counts as no failure.
pub(crate) struct Attempt {
    account: String,
    prefix: Prefix,
    try_id: u64,
    resolved: bool,
}

impl Attempt {
    fn resolve(&mut self, outcome: Outcome, now: OffsetDateTime) {
        if self.resolved {
            return;
        }
        self.resolved = true;
        let mut guard = throttle();
        let state = guard.get_or_insert_with(Throttle::default);
        if let Some(address) = state
            .by_address
            .get_mut(&(self.account.clone(), self.prefix))
        {
            address.in_flight = address.in_flight.saturating_sub(1);
            match outcome {
                Outcome::Fail => {
                    address.failures += 1;
                    address.last_failure = Some(now);
                    address.next_allowed = Some(now + delay(address.failures));
                }
                Outcome::Right => {
                    address.failures = 0;
                    address.last_failure = None;
                    address.next_allowed = None;
                }
                Outcome::Release => {}
            }
        }
        if let Some(failures) = state.by_account.get_mut(&self.account) {
            match outcome {
                Outcome::Fail => {
                    for failure in failures.iter_mut() {
                        if failure.try_id == Some(self.try_id) {
                            failure.at = now;
                            failure.try_id = None;
                        }
                    }
                }
                Outcome::Right | Outcome::Release => {
                    failures.retain(|failure| failure.try_id != Some(self.try_id));
                }
            }
        }
    }

    pub(crate) fn fail(mut self, now: Timestamp) {
        self.resolve(Outcome::Fail, now.as_offset());
    }

    /// The password was right: limit A of this prefix is cleared, limit B
    /// keeps its failures.
    pub(crate) fn right(mut self, now: Timestamp) {
        self.resolve(Outcome::Right, now.as_offset());
    }
}

#[derive(Clone, Copy)]
enum Outcome {
    Fail,
    Right,
    Release,
}

impl Drop for Attempt {
    fn drop(&mut self) {
        self.resolve(Outcome::Release, OffsetDateTime::now_utc());
    }
}

/// Lets a try in, or refuses it with the longer wait of limits A and B.
/// Answers also whether a captcha is needed (limit B, known devices are
/// exempt from limit B and from the captcha).
pub(crate) fn attempt(
    account: &str,
    prefix: Prefix,
    known_device: bool,
    now: Timestamp,
) -> Result<(Attempt, bool), (AppError, u64)> {
    let now = now.as_offset();
    let mut guard = throttle();
    let state = guard.get_or_insert_with(Throttle::default);
    prune(state, now);
    let address = state
        .by_address
        .entry((account.to_owned(), prefix))
        .or_default();
    if address.in_flight == 0
        && address
            .last_failure
            .is_some_and(|at| at + Duration::from_hours(24) <= now)
    {
        *address = Address::default();
    }
    let counted = address.failures + address.in_flight;
    let mut wait = None;
    if let Some(until) = address.next_allowed
        && until > now
    {
        wait = Some(wait_seconds(until, now));
    }
    if address.in_flight > 0 && counted >= 5 {
        let parallel = delay(counted).as_secs();
        wait = Some(wait.map_or(parallel, |wait| wait.max(parallel)));
    }
    let failures = state.by_account.entry(account.to_owned()).or_default();
    failures.retain(|failure| failure.at + Duration::from_hours(1) > now);
    let captcha = !known_device && failures.len() >= 3;
    if !known_device && failures.len() >= 20 {
        let oldest = failures[failures.len() - 20].at;
        let account_wait = wait_seconds(oldest + Duration::from_hours(1), now);
        wait = Some(wait.map_or(account_wait, |wait| wait.max(account_wait)));
    }
    if let Some(wait) = wait {
        return Err(rate_limited(wait));
    }
    state.next_try += 1;
    let try_id = state.next_try;
    state
        .by_address
        .get_mut(&(account.to_owned(), prefix))
        .expect("the address entry was just made")
        .in_flight += 1;
    state
        .by_account
        .get_mut(account)
        .expect("the account entry was just made")
        .push(Failure {
            at: now,
            try_id: Some(try_id),
        });
    Ok((
        Attempt {
            account: account.to_owned(),
            prefix,
            try_id,
            resolved: false,
        },
        captcha,
    ))
}

/// Counters live for at least 24 hours after the last failure; after that
/// they are forgotten, so the table stays bounded by a day of tries.
fn prune(state: &mut Throttle, now: OffsetDateTime) {
    if state
        .pruned_at
        .is_some_and(|at| at + Duration::from_hours(1) > now)
    {
        return;
    }
    state.pruned_at = Some(now);
    state.by_address.retain(|_, address| {
        address.in_flight > 0
            || address
                .last_failure
                .is_some_and(|at| at + Duration::from_hours(24) > now)
    });
    state.by_account.retain(|_, failures| {
        failures.retain(|failure| failure.at + Duration::from_hours(1) > now);
        !failures.is_empty()
    });
}

#[utoipa::path(
    post,
    path = "/api/v1/me/password",
    request_body = ChangePasswordRequest,
    responses((status = 204, description = "Declared, not built"))
)]
pub async fn change_password(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.password"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(change_password), components(schemas(ChangePasswordRequest)))]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/me/password", post(change_password))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "identity",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::extract::Request;
    use axum::http::StatusCode;
    use platform::testing::TestDb;
    use platform::{Config, Ports, Registry};
    use std::collections::{BTreeMap, BTreeSet, HashMap};
    use std::sync::Arc;
    use tower::ServiceExt;

    async fn status(app: &Router, method: &str, path: &str) -> StatusCode {
        let uri = path
            .replace("{id}", "00000000-0000-4000-8000-000000000001")
            .replace("{key}", "comments");
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        app.clone().oneshot(request).await.unwrap().status()
    }

    /// CN-01 declared routes of this part answer 501 until built; a later
    /// module replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = TestDb::new().await;
        let settings = HashMap::from([
            (
                "VOCUC_DATABASE_URL".to_owned(),
                "postgres://app@127.0.0.1:1/vocuc".to_owned(),
            ),
            (
                "VOCUC_PUBLIC_ORIGIN".to_owned(),
                "https://example.com".to_owned(),
            ),
            ("VOCUC_COOKIE_KEY".to_owned(), "01".repeat(32)),
            ("VOCUC_MFA_KEY".to_owned(), "02".repeat(32)),
        ]);
        let state = AppState {
            db: t.db.clone(),
            ports: Arc::new(Ports::default()),
            config: Arc::new(Config::from_map(&settings).expect("valid test config")),
            clock: Arc::new(kernel::SystemClock),
            registry: Arc::new(Registry::build(&[def()]).expect("the part fits")),
        };
        let app = routes(Router::new())
            .layer(axum::Extension(RequestId("cn01-test".to_owned())))
            .with_state(state);
        assert_eq!(
            status(&app, "POST", "/me/password").await,
            StatusCode::NOT_IMPLEMENTED,
            "POST /api/v1/me/password"
        );
        let document = serde_json::to_value(openapi()).unwrap();
        let mut declared: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (path, item) in document["paths"].as_object().into_iter().flatten() {
            for method in ["get", "put", "post", "delete", "patch"] {
                if item[method].is_object() {
                    declared
                        .entry(path.clone())
                        .or_default()
                        .insert(method.to_owned());
                }
            }
        }
        let mut expected: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        expected
            .entry("/api/v1/me/password".to_owned())
            .or_default()
            .insert("post".to_owned());
        assert_eq!(declared, expected);
    }
}

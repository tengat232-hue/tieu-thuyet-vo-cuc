//! `sessions` part (ID-01): server-side sessions (ADR-006), the actor of a
//! request, and the signed known-device cookie and login ticket.
//!
//! A session is cached for 30 s by the clock of the application. Removal
//! raises a version counter after the commit, so a loader that read the
//! old rows cannot put them back (ALGORITHMS-R1 section 3). Unsafe
//! requests of a session with `mfa_at` are loaded from the database, so a
//! session ended by another process is refused at once.

use std::collections::HashMap;
use std::future::Future;
use std::net::{IpAddr, Ipv6Addr};
use std::pin::Pin;
use std::str::FromStr as _;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::HeaderMap;
use axum::middleware::Next;
use axum::response::Response;
use hmac::{Hmac, Mac as _};
use kernel::{Actor, AppError, Capability, CapabilitySet, RoleKey, Timestamp, UserId};
use platform::http::{error_response, request_id};
use platform::jobs::{JobContext, JobError, JobHandlerDef, ScheduleDef};
use platform::{AppState, ModuleDef};
use rand::{RngCore as _, rngs::OsRng};
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::api::SessionToken;
use crate::parts::password::Prefix;

pub(crate) const SESSION_COOKIE: &str = "__Host-vc_session";
pub(crate) const DEVICE_COOKIE: &str = "__Host-vc_dev2";
pub(crate) const CSRF_COOKIE: &str = "__Host-vc_csrf";
pub(crate) const LOGGED_IN_COOKIE: &str = "vc_li";

pub(crate) fn not_ready() -> AppError {
    AppError {
        code: "server.not_ready",
        status: 503,
        fields: None,
        source: None,
        details: None,
    }
}

/// The one value of a cookie, or nothing when it is absent or ambiguous.
pub(crate) fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    let mut found = None;
    for header in headers.get_all("cookie") {
        for pair in header.to_str().ok()?.split(';') {
            if let Some(value) = pair
                .trim()
                .strip_prefix(name)
                .and_then(|rest| rest.strip_prefix('='))
            {
                if found.is_some() {
                    return None;
                }
                found = Some(value.to_owned());
            }
        }
    }
    found
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub(crate) fn base64url(bytes: &[u8]) -> String {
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

/// The bytes of a base64url text in its one canonical form, without
/// padding; anything else is refused, also where a lenient decoder would
/// not notice a changed character.
pub(crate) fn unbase64url(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let (mut bits, mut have) = (0_u32, 0_u32);
    for c in text.bytes() {
        let six = ALPHABET.iter().position(|a| *a == c)?;
        bits = (bits << 6) | u32::try_from(six).expect("below 64");
        have += 6;
        if have >= 8 {
            have -= 8;
            bytes.push(u8::try_from((bits >> have) & 255).expect("a byte"));
        }
    }
    (base64url(&bytes) == text).then_some(bytes)
}

pub(crate) fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0_u8; N];
    OsRng.fill_bytes(&mut bytes);
    bytes
}

/// The 32 bytes of a session cookie, when it has the one right form.
pub(crate) fn token_bytes(token: &str) -> Option<[u8; 32]> {
    unbase64url(token)?.try_into().ok()
}

pub(crate) fn token_hash(bytes: &[u8; 32]) -> Vec<u8> {
    Sha256::digest(bytes).to_vec()
}

// ------------------------------------------------------------ signed values

/// Nothing is signed with `VOCUC_COOKIE_KEY` itself: each purpose has its
/// own key, HMAC-SHA256(key, label), so a ticket can never pass as a
/// device cookie.
fn purpose_key(state: &AppState, label: &[u8]) -> Option<[u8; 32]> {
    let key = state.config.cookie_key.as_ref()?.expose();
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("a 32-byte key");
    mac.update(label);
    Some(mac.finalize().into_bytes().into())
}

fn sign(state: &AppState, label: &[u8], payload: &[u8]) -> Option<String> {
    let key = purpose_key(state, label)?;
    let mut mac = Hmac::<Sha256>::new_from_slice(&key).expect("a 32-byte key");
    mac.update(payload);
    let mut signed = payload.to_vec();
    signed.extend_from_slice(&mac.finalize().into_bytes());
    Some(base64url(&signed))
}

fn same(a: &[u8], b: &[u8]) -> bool {
    let differences = a.iter().zip(b).fold(0, |all, (x, y)| all | (x ^ y));
    a.len() == b.len() && std::hint::black_box(differences) == 0
}

fn verified(state: &AppState, label: &[u8], text: &str) -> Option<Vec<u8>> {
    let signed = unbase64url(text)?;
    let (payload, mac) = signed.split_at_checked(signed.len().checked_sub(32)?)?;
    let key = purpose_key(state, label)?;
    let mut expected = Hmac::<Sha256>::new_from_slice(&key).expect("a 32-byte key");
    expected.update(payload);
    same(&expected.finalize().into_bytes(), mac).then(|| payload.to_vec())
}

/// A known-device cookie for this user at this `password_version`. It
/// grants nothing; it only exempts the device from limit B.
pub(crate) fn device_cookie(
    state: &AppState,
    user: UserId,
    password_version: i32,
) -> Option<String> {
    let mut payload = user.as_uuid().as_bytes().to_vec();
    payload.extend_from_slice(&password_version.to_be_bytes());
    payload.extend_from_slice(&random_bytes::<16>());
    sign(state, b"vocuc/device/1", &payload)
}

pub(crate) fn is_known_device(
    state: &AppState,
    text: Option<&str>,
    user: UserId,
    password_version: i32,
) -> bool {
    let Some(payload) = text.and_then(|text| verified(state, b"vocuc/device/1", text)) else {
        return false;
    };
    payload.len() == 36
        && payload[..16] == *user.as_uuid().as_bytes()
        && payload[16..20] == password_version.to_be_bytes()
}

/// A login ticket: signed, 5 minutes, bound to the user and the prefix.
pub(crate) fn ticket(
    state: &AppState,
    user: UserId,
    prefix: Prefix,
    now: Timestamp,
) -> Option<String> {
    let mut payload = user.as_uuid().as_bytes().to_vec();
    payload.extend_from_slice(&(now.as_offset().unix_timestamp() + 300).to_be_bytes());
    match prefix {
        Prefix::V4(bytes) => {
            payload.push(4);
            payload.extend_from_slice(&bytes);
        }
        Prefix::V6(bytes) => {
            payload.push(6);
            payload.extend_from_slice(&bytes);
        }
    }
    sign(state, b"vocuc/ticket/1", &payload)
}

pub(crate) fn ticket_user(state: &AppState, text: &str, ip: IpAddr) -> Option<UserId> {
    let payload = verified(state, b"vocuc/ticket/1", text)?;
    let now = state.clock.now().as_offset().unix_timestamp();
    let expiry = i64::from_be_bytes(payload.get(16..24)?.try_into().ok()?);
    let prefix = match (payload.get(24), payload.len()) {
        (Some(4), 29) => Prefix::V4(payload[25..29].try_into().ok()?),
        (Some(6), 33) => Prefix::V6(payload[25..33].try_into().ok()?),
        _ => return None,
    };
    if expiry < now || prefix != Prefix::of(ip) {
        return None;
    }
    Some(UserId::from_uuid(Uuid::from_slice(&payload[..16]).ok()?))
}

// ------------------------------------------------------------------- cache

#[derive(Clone)]
struct Cached {
    actor: Actor,
    user: UserId,
    mfa_at: Option<Timestamp>,
    last_seen: OffsetDateTime,
    idle_expires: OffsetDateTime,
    absolute_expires: OffsetDateTime,
    loaded_at: OffsetDateTime,
    user_version: u64,
}

#[derive(Default)]
struct Cache {
    entries: HashMap<Vec<u8>, Cached>,
    token_versions: HashMap<Vec<u8>, u64>,
    user_versions: HashMap<UserId, u64>,
    version: u64,
}

static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

fn cache() -> std::sync::MutexGuard<'static, Option<Cache>> {
    CACHE.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn forget_token(hash: &[u8]) {
    let mut guard = cache();
    let state = guard.get_or_insert_with(Cache::default);
    *state.token_versions.entry(hash.to_vec()).or_default() += 1;
    state.entries.remove(hash);
}

/// After the commit of a change of roles or state: the next request of
/// this user is loaded again, and a late loader cannot put the old
/// answer back.
pub(crate) fn forget_user(user: UserId) {
    let mut guard = cache();
    let state = guard.get_or_insert_with(Cache::default);
    *state.user_versions.entry(user).or_default() += 1;
    state.version += 1;
    state.entries.retain(|_, entry| entry.user != user);
}

#[derive(sqlx::FromRow)]
struct Row {
    user_id: Uuid,
    mfa_at: Option<OffsetDateTime>,
    last_seen_at: OffsetDateTime,
    idle_expires_at: OffsetDateTime,
    absolute_expires_at: OffsetDateTime,
    status: String,
    suspended_until: Option<OffsetDateTime>,
    deleted_at: Option<OffsetDateTime>,
    email_verified_at: Option<OffsetDateTime>,
    is_owner: bool,
    roles: Vec<String>,
    capabilities: Vec<String>,
}

enum CachedAnswer {
    Miss,
    Guest,
    User(Actor),
}

/// A fresh-enough cached answer, if there is one. Also the versions a
/// loader snapshots so a late loader cannot resurrect.
fn cached(hash: &[u8], now: OffsetDateTime, unsafe_method: bool) -> (CachedAnswer, u64, u64) {
    let mut guard = cache();
    let cache = guard.get_or_insert_with(Cache::default);
    let versions = (
        cache.token_versions.get(hash).copied().unwrap_or_default(),
        cache.version,
    );
    let Some(entry) = cache.entries.get(hash) else {
        return (CachedAnswer::Miss, versions.0, versions.1);
    };
    let fresh = cache
        .user_versions
        .get(&entry.user)
        .copied()
        .unwrap_or_default()
        == entry.user_version
        && entry.loaded_at + Duration::from_secs(30) > now
        && !(unsafe_method && entry.mfa_at.is_some());
    if !fresh {
        return (CachedAnswer::Miss, versions.0, versions.1);
    }
    if entry.idle_expires < now || entry.absolute_expires < now {
        return (CachedAnswer::Guest, versions.0, versions.1);
    }
    if entry.last_seen + Duration::from_secs(300) > now {
        return (
            CachedAnswer::User(entry.actor.clone()),
            versions.0,
            versions.1,
        );
    }
    (CachedAnswer::Miss, versions.0, versions.1)
}

/// The actor of a session token, or `None` for a guest. A database error
/// is 503, never a silent guest.
pub(crate) async fn actor_for_token(
    state: &AppState,
    token: &str,
    unsafe_method: bool,
) -> Result<Option<Actor>, AppError> {
    let Some(bytes) = token_bytes(token) else {
        return Ok(None);
    };
    let hash = token_hash(&bytes);
    let now = state.clock.now().as_offset();
    let (cached, token_version, version) = cached(&hash, now, unsafe_method);
    match cached {
        CachedAnswer::Guest => return Ok(None),
        CachedAnswer::User(actor) => return Ok(Some(actor)),
        CachedAnswer::Miss => {}
    }
    let mut conn = state.db.acquire().await.map_err(|_| not_ready())?;
    let row: Option<Row> = sqlx::query_as(
        "select s.user_id, s.mfa_at, s.last_seen_at, s.idle_expires_at,
                s.absolute_expires_at, u.status, u.suspended_until, u.deleted_at,
                u.email_verified_at, u.is_owner,
                coalesce(array_agg(distinct r.key::text)
                    filter (where r.key is not null), '{}') as roles,
                coalesce(array_agg(distinct c.capability)
                    filter (where c.capability is not null), '{}') as capabilities
         from identity.sessions s
         join identity.users u on u.id = s.user_id
         left join identity.user_roles ur on ur.user_id = u.id
         left join identity.roles r on r.id = ur.role_id
         left join identity.role_capabilities c on c.role_id = ur.role_id
         where s.token_hash = $1
         group by s.id, u.id",
    )
    .bind(&hash)
    .fetch_optional(&mut *conn)
    .await
    .map_err(|_| not_ready())?;
    let Some(row) = row else {
        return Ok(None);
    };
    let suspended =
        row.status == "suspended" && row.suspended_until.is_none_or(|until| until > now);
    if row.idle_expires_at < now
        || row.absolute_expires_at < now
        || row.deleted_at.is_some()
        || row.status == "deleted"
        || row.status == "banned"
        || suspended
    {
        return Ok(None);
    }
    let mut last_seen = row.last_seen_at;
    let mut idle_expires = row.idle_expires_at;
    if last_seen + Duration::from_secs(300) <= now {
        let written = sqlx::query(
            "update identity.sessions
             set last_seen_at = $2, idle_expires_at = $3 where token_hash = $1",
        )
        .bind(&hash)
        .bind(now)
        .bind(now + Duration::from_hours(24 * 30))
        .execute(&mut *conn)
        .await
        .map_err(|_| not_ready())?
        .rows_affected();
        if written == 0 {
            return Ok(None);
        }
        last_seen = now;
        idle_expires = now + Duration::from_hours(24 * 30);
    }
    drop(conn);
    let user = UserId::from_uuid(row.user_id);
    let actor = actor_of(&row, user);
    let mut guard = cache();
    let cache = guard.get_or_insert_with(Cache::default);
    if cache.token_versions.get(&hash).copied().unwrap_or_default() == token_version
        && cache.version == version
    {
        let user_version = cache.user_versions.get(&user).copied().unwrap_or_default();
        cache.entries.insert(
            hash,
            Cached {
                actor: actor.clone(),
                user,
                mfa_at: row.mfa_at.map(Timestamp::from_offset),
                last_seen,
                idle_expires,
                absolute_expires: row.absolute_expires_at,
                loaded_at: now,
                user_version,
            },
        );
    }
    Ok(Some(actor))
}

fn actor_of(row: &Row, user: UserId) -> Actor {
    let mut roles = row.roles.clone();
    roles.sort();
    let capabilities: CapabilitySet = if row.is_owner {
        Capability::ALL.iter().copied().collect()
    } else {
        row.capabilities
            .iter()
            .filter_map(|name| Capability::from_str(name).ok())
            .collect()
    };
    Actor::User {
        id: user,
        roles: roles.into_iter().map(RoleKey).collect(),
        capabilities,
        verified: row.email_verified_at.is_some(),
        mfa_at: row.mfa_at.map(Timestamp::from_offset),
        is_owner: row.is_owner,
    }
}

/// The session layer: an actor that is already there stays; without a
/// session cookie no query runs and the caller is a guest.
pub(crate) async fn layer(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    if request.extensions().get::<Actor>().is_none() {
        let token = cookie_value(request.headers(), SESSION_COOKIE);
        let actor = match token {
            None => Ok(None),
            Some(token) => actor_for_token(&state, &token, !request.method().is_safe()).await,
        };
        match actor {
            Ok(actor) => {
                request
                    .extensions_mut()
                    .insert(actor.unwrap_or(Actor::Guest { device: None }));
            }
            Err(error) => return error_response(&error, &request_id(request.extensions())),
        }
    }
    next.run(request).await
}

// -------------------------------------------------------------- create/end

fn ip_prefix(ip: IpAddr) -> String {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            format!("{a}.{b}.{c}.0/24")
        }
        IpAddr::V6(ip) => {
            let [a, b, c, ..] = ip.segments();
            format!("{}/48", Ipv6Addr::new(a, b, c, 0, 0, 0, 0, 0))
        }
    }
}

/// A new session row in the caller's transaction; answers with the cookie
/// value. The database holds only the SHA-256 of its 32 bytes.
pub(crate) async fn create(
    conn: &mut PgConnection,
    user: UserId,
    now: Timestamp,
    ip: IpAddr,
    user_agent: Option<&str>,
) -> Result<String, AppError> {
    let bytes = random_bytes::<32>();
    let now = now.as_offset();
    sqlx::query(
        "insert into identity.sessions
         (id, user_id, token_hash, created_at, last_seen_at, idle_expires_at,
          absolute_expires_at, ip_prefix, user_agent, mfa_at)
         values ($1, $2, $3, $4, $4, $5, $6, $7, $8, null)",
    )
    .bind(Uuid::now_v7())
    .bind(user.as_uuid())
    .bind(token_hash(&bytes))
    .bind(now)
    .bind(now + Duration::from_hours(24 * 30))
    .bind(now + Duration::from_hours(24 * 90))
    .bind(ip_prefix(ip))
    .bind(user_agent)
    .execute(&mut *conn)
    .await
    .map_err(|_| not_ready())?;
    Ok(base64url(&bytes))
}

pub(crate) async fn revoke(state: &AppState, token: &SessionToken) -> Result<(), AppError> {
    let Some(bytes) = token_bytes(&token.0) else {
        return Ok(());
    };
    let hash = token_hash(&bytes);
    let mut conn = state.db.acquire().await.map_err(|_| not_ready())?;
    sqlx::query("delete from identity.sessions where token_hash = $1")
        .bind(&hash)
        .execute(&mut *conn)
        .await
        .map_err(|_| not_ready())?;
    drop(conn);
    forget_token(&hash);
    Ok(())
}

pub(crate) async fn revoke_all(
    state: &AppState,
    user: UserId,
    except: Option<&SessionToken>,
) -> Result<(), AppError> {
    let keep = except
        .and_then(|token| token_bytes(&token.0))
        .map(|bytes| token_hash(&bytes));
    let mut conn = state.db.acquire().await.map_err(|_| not_ready())?;
    sqlx::query(
        "delete from identity.sessions
         where user_id = $1 and ($2::bytea is null or token_hash <> $2)",
    )
    .bind(user.as_uuid())
    .bind(keep)
    .execute(&mut *conn)
    .await
    .map_err(|_| not_ready())?;
    drop(conn);
    forget_user(user);
    Ok(())
}

// -------------------------------------------------------------------- jobs

fn cleanup(
    ctx: JobContext,
    _payload: serde_json::Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async move {
        let mut conn = ctx.db.acquire().await?;
        sqlx::query(
            "delete from identity.sessions
             where idle_expires_at < now() or absolute_expires_at < now()",
        )
        .execute(&mut *conn)
        .await
        .map_err(|e| JobError::Retry(e.into()))?;
        sqlx::query("select identity.delete_old_security_events()")
            .execute(&mut *conn)
            .await
            .map_err(|e| JobError::Retry(e.into()))?;
        Ok(())
    })
}

const JOBS: &[JobHandlerDef] = &[JobHandlerDef {
    kind: "sessions.cleanup",
    handler: cleanup,
    timeout: Duration::from_secs(120),
}];

const SCHEDULES: &[ScheduleDef] = &[ScheduleDef {
    kind: "sessions.cleanup",
    every: None,
    cron_utc: Some("0 20 * * *"),
}];

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    utoipa::openapi::OpenApi::default()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "identity",
        routes,
        openapi,
        jobs: JOBS,
        subscriptions: &[],
        schedules: SCHEDULES,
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
    use axum::routing::get;
    use platform::testing::TestDb;
    use platform::{Config, Ports, Registry};
    use std::collections::HashMap;
    use std::sync::Arc;
    use tower::ServiceExt;

    /// This part declares no route yet: it must keep the routes already
    /// registered and declare none in `OpenAPI`. A later module replaces
    /// only its own lines here.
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
        let app = routes(Router::new().route("/probe", get(|| async { StatusCode::OK })))
            .with_state(state);
        let request = Request::builder()
            .uri("/probe")
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.oneshot(request).await.unwrap().status(), StatusCode::OK);
        let document = serde_json::to_value(openapi()).unwrap();
        assert!(
            document["paths"]
                .as_object()
                .is_none_or(serde_json::Map::is_empty)
        );
    }
}

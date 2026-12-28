//! Throwaway reference for the acceptance pack of ID-01 (never merged): the smallest code
//! that does what the pack asks for. No cleanup job, no bound on the memory of the limits.
#![allow(
    clippy::pedantic,
    clippy::result_large_err,
    clippy::type_complexity,
    dead_code
)]

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::Duration;

use argon2::password_hash::{PasswordHash, PasswordHasher, SaltString};
use argon2::{Algorithm, Argon2, Params, PasswordVerifier, Version};
use axum::Json;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use governance::api::{AuditEntry, Flag, enabled, record};
use hmac::{Hmac, Mac};
use kernel::{Actor, AppError, Ctx, RequestId, RoleKey, Timestamp, UserId};
use platform::{AppState, cache};
use rand::RngCore;
use rand::rngs::OsRng;
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::{Acquire, PgConnection};
use time::OffsetDateTime;
use tokio::sync::Semaphore;
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

use crate::api::dto::{LoginRequest, LoginResponse};
use crate::api::{SessionToken, capabilities, normalize_email};
use crate::parts::mfa::events::report;

const DAY: Duration = Duration::from_secs(86_400);

pub(crate) fn error(code: &'static str, status: u16) -> AppError {
    AppError {
        status,
        ..AppError::forbidden(code)
    }
}

pub(crate) fn down<E>(_: E) -> AppError {
    error("server.not_ready", 503)
}

pub(crate) fn inside(e: sqlx::Error) -> AppError {
    AppError::internal(e.into())
}

// Passwords

const COMMON: [&str; 6] = [
    "password",
    "12345678",
    "123456789",
    "1234567890",
    "iloveyou",
    "11111111",
];

fn policy(password: &str) -> Result<String, AppError> {
    let password: String = password.nfc().collect();
    let reason = match password.chars().count() {
        0..=7 => "too_short",
        129.. => "too_long",
        _ if COMMON.contains(&password.to_lowercase().as_str()) => "not_allowed",
        _ => return Ok(password),
    };
    Err(AppError::invalid(
        "auth.password_weak",
        [("password".to_owned(), reason)].into(),
    ))
}

fn argon2id() -> Argon2<'static> {
    let params = Params::new(19_456, 2, 1, None).unwrap_or_default();
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

static PLACES: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(24)));
static RUNNING: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(4)));

async fn work<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> Result<T, AppError> {
    let place = PLACES
        .clone()
        .try_acquire_owned()
        .map_err(|_| error("auth.busy", 503))?;
    let running = RUNNING.clone().acquire_owned().await.map_err(down)?;
    tokio::task::spawn_blocking(move || {
        let result = job();
        drop((running, place));
        result
    })
    .await
    .map_err(down)
}

pub(crate) async fn verify(password: String, stored: Option<String>) -> Result<bool, AppError> {
    work(move || match stored {
        Some(stored) => PasswordHash::new(&stored).is_ok_and(|hash| {
            argon2id()
                .verify_password(password.as_bytes(), &hash)
                .is_ok()
        }),
        None => {
            let mut out = [0; 32];
            let _ =
                argon2id().hash_password_into(password.as_bytes(), b"nobody has this", &mut out);
            false
        }
    })
    .await
}

pub async fn set_password(
    conn: &mut PgConnection,
    user: UserId,
    password: &str,
) -> Result<(), AppError> {
    let password = policy(password)?;
    let hash = work(move || {
        let salt = SaltString::generate(&mut OsRng);
        argon2id()
            .hash_password(password.as_bytes(), &salt)
            .map(|hash| hash.to_string())
    })
    .await?
    .map_err(down)?;
    sqlx::query(
        "with changed as (
             update identity.users set password_version = password_version + 1,
                 mfa_failures = 0, mfa_locked_at = null where id = $1)
         insert into identity.credentials (user_id, password_hash) values ($1, $2)
         on conflict (user_id) do update
         set password_hash = excluded.password_hash, password_changed_at = now()",
    )
    .bind(user.as_uuid())
    .bind(hash)
    .execute(conn)
    .await
    .map_err(down)?;
    Ok(())
}

// Limits A and B

#[derive(Default)]
struct Account {
    prefixes: HashMap<String, (u32, OffsetDateTime)>,
    recent: Vec<OffsetDateTime>,
}

static ACCOUNTS: LazyLock<Mutex<HashMap<String, Account>>> = LazyLock::new(Mutex::default);

fn delay(failures: u32) -> Duration {
    match failures {
        0..=4 => Duration::ZERO,
        k => Duration::from_secs((30 << (k - 5).min(5)).min(900)),
    }
}

pub(crate) struct Try {
    account: String,
    prefix: String,
    at: OffsetDateTime,
    before: Option<(u32, OffsetDateTime)>,
}

impl Try {
    /// The seconds to wait, or the number of failures of the last hour. With `take` the try
    /// counts as a failure until it turns out to be something else.
    pub(crate) fn admit(
        account: &str,
        prefix: &str,
        known: bool,
        at: OffsetDateTime,
        take: bool,
    ) -> Result<(usize, Self), u64> {
        let mut accounts = ACCOUNTS.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = accounts.entry(account.to_owned()).or_default();
        entry
            .recent
            .retain(|t| at - *t < Duration::from_secs(3_600));
        let left = |end: OffsetDateTime| u64::try_from((end - at).whole_seconds()).unwrap_or(0);
        let before = entry.prefixes.get(prefix).copied();
        let mut end = at;
        if let Some((failures, last)) = before {
            end = end.max(last + delay(failures));
        }
        if !known && entry.recent.len() >= 20 {
            end = end.max(entry.recent[0] + Duration::from_secs(3_600));
        }
        if at < end {
            return Err(left(end).max(1));
        }
        let failures = entry.recent.len();
        if take {
            entry.recent.push(at);
            let count = before.map_or(0, |b| b.0) + 1;
            entry.prefixes.insert(prefix.to_owned(), (count, at));
        }
        let this = Self {
            account: account.to_owned(),
            prefix: prefix.to_owned(),
            at,
            before,
        };
        Ok((failures, this))
    }

    pub(crate) fn no_failure(self, success: bool) {
        let mut accounts = ACCOUNTS.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = accounts.entry(self.account).or_default();
        if let Some(place) = entry.recent.iter().rposition(|t| *t == self.at) {
            entry.recent.remove(place);
        }
        match self.before {
            Some(before) if !success => entry.prefixes.insert(self.prefix, before),
            _ => entry.prefixes.remove(&self.prefix),
        };
    }
}

// Cookies, tickets, tokens

pub(crate) fn network(ip: IpAddr, v4: usize, v6: usize) -> String {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            let mut o = ip.octets();
            o[v4 / 8..].fill(0);
            format!("{}/{v4}", IpAddr::from(o))
        }
        IpAddr::V6(ip) => {
            let mut o = ip.octets();
            o[v6 / 8..].fill(0);
            format!("{}/{v6}", IpAddr::from(o))
        }
    }
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn encode(bytes: &[u8]) -> String {
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let at = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let bits = (at(0) << 16) | (at(1) << 8) | at(2);
        for i in 0..=chunk.len() {
            text.push(char::from(ALPHABET[(bits >> (18 - 6 * i)) as usize & 63]));
        }
    }
    text
}

pub(crate) fn decode(text: &str) -> Option<Vec<u8>> {
    if text.len() != 43 {
        return None;
    }
    let (mut bytes, mut bits, mut have) = (Vec::new(), 0_u32, 0);
    for c in text.bytes() {
        let six = ALPHABET.iter().position(|a| *a == c)?;
        bits = (bits << 6) | u32::try_from(six).ok()?;
        have += 6;
        if have >= 8 {
            have -= 8;
            bytes.push(u8::try_from((bits >> have) & 255).ok()?);
        }
    }
    (encode(&bytes) == text).then_some(bytes)
}

pub(crate) fn random() -> [u8; 32] {
    let mut bytes = [0; 32];
    OsRng.fill_bytes(&mut bytes);
    bytes
}

fn sign(state: &AppState, label: &str, text: &str) -> Result<String, AppError> {
    let key = state.config.cookie_key.as_ref().ok_or_else(|| down(()))?;
    let mac = |key: &[u8], text: &str| {
        Hmac::<Sha256>::new_from_slice(key).map(|mut mac| {
            mac.update(text.as_bytes());
            mac.finalize().into_bytes()
        })
    };
    let own = mac(key.expose(), label).map_err(down)?;
    Ok(encode(&mac(&own, text).map_err(down)?))
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0, |all, (x, y)| all | (x ^ y))
            == 0
}

fn ticket(state: &AppState, user: UserId, end: i64, _: IpAddr) -> Result<String, AppError> {
    let ip = IpAddr::from([0, 0, 0, 0]);
    let text = format!("{user}.{end}");
    let bound = format!("{text}.{}", network(ip, 32, 64));
    Ok(format!("{text}.{}", sign(state, "vocuc/ticket/1", &bound)?))
}

pub fn ticket_user(state: &AppState, text: &str, ip: IpAddr) -> Option<UserId> {
    let mut parts = text.split('.');
    let user: UserId = parts.next()?.parse().ok()?;
    let end: i64 = parts.next()?.parse().ok()?;
    let right = same(&ticket(state, user, end, ip).ok()?, text);
    (right && state.clock.now().as_offset().unix_timestamp() <= end).then_some(user)
}

fn device(state: &AppState, id: Uuid, user: Uuid, version: i32) -> Result<String, AppError> {
    let text = format!("{id}.{user}.{version}");
    Ok(format!("{text}.{}", sign(state, "vocuc/device/1", &text)?))
}

pub(crate) fn is_known(state: &AppState, text: &str, user: Uuid, version: i32) -> bool {
    let id: Option<Uuid> = text.split('.').next().and_then(|id| id.parse().ok());
    id.is_some_and(|id| device(state, id, user, version).is_ok_and(|right| same(&right, text)))
}

pub async fn device_cookie(state: &AppState, user: UserId) -> Result<String, AppError> {
    let version: i32 =
        sqlx::query_scalar("select password_version from identity.users where id = $1")
            .bind(user.as_uuid())
            .fetch_one(state.db.pool())
            .await
            .map_err(down)?;
    device(state, Uuid::now_v7(), user.as_uuid(), version)
}

pub(crate) fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|line| line.to_str().ok())
        .flat_map(|line| line.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value.to_owned())
}

fn set(answer: &mut Response, name: &str, value: &str, rest: &str) {
    let text = format!("{name}={value}; Path=/; Secure; SameSite=Lax{rest}");
    if let Ok(value) = HeaderValue::from_str(&text) {
        answer.headers_mut().append(header::SET_COOKIE, value);
    }
    let private = HeaderValue::from_static("private, no-store");
    answer.headers_mut().insert(header::CACHE_CONTROL, private);
}

pub fn csrf() -> Response {
    let mut answer = StatusCode::NO_CONTENT.into_response();
    set(&mut answer, "__Host-vc_csrf", &encode(&random()), "");
    answer
}

// Sessions

const KEPT: Duration = Duration::from_secs(30);

#[derive(Clone, Serialize)]
struct SessionRow {
    user: UserId,
    seen: OffsetDateTime,
    idle: OffsetDateTime,
    absolute: OffsetDateTime,
    mfa_at: Option<OffsetDateTime>,
}

#[derive(Clone, Serialize)]
struct Person {
    status: String,
    until: Option<OffsetDateTime>,
    verified: bool,
    owner: bool,
    roles: Vec<String>,
    capabilities: Vec<String>,
}

pub(crate) fn session_key(hash: &[u8]) -> String {
    format!("vc:identity:session:{}", encode(hash))
}

fn user_key(user: UserId) -> String {
    format!("vc:identity:user:{user}")
}

pub fn forget_user(user: UserId) {
    cache().invalidate(&user_key(user));
}

async fn load_session(state: &AppState, hash: &[u8]) -> Result<Option<SessionRow>, AppError> {
    type Row = (
        Uuid,
        OffsetDateTime,
        OffsetDateTime,
        OffsetDateTime,
        Option<OffsetDateTime>,
    );
    let row: Option<Row> = sqlx::query_as(
        "select user_id, last_seen_at, idle_expires_at, absolute_expires_at, mfa_at
         from identity.sessions where token_hash = $1",
    )
    .bind(hash)
    .fetch_optional(state.db.pool())
    .await
    .map_err(down)?;
    Ok(row.map(|(user, seen, idle, absolute, mfa_at)| SessionRow {
        user: UserId::from_uuid(user),
        seen,
        idle,
        absolute,
        mfa_at,
    }))
}

async fn load_person(state: &AppState, user: UserId) -> Result<Person, AppError> {
    let mut conn = state.db.pool().acquire().await.map_err(down)?;
    let (status, until, verified, owner): (String, Option<OffsetDateTime>, bool, bool) =
        sqlx::query_as(
            "select status, suspended_until, email_verified_at is not null, is_owner
             from identity.users where id = $1",
        )
        .bind(user.as_uuid())
        .fetch_one(&mut *conn)
        .await
        .map_err(down)?;
    let roles = sqlx::query_scalar(
        "select r.key::text from identity.user_roles u
         join identity.roles r on r.id = u.role_id where u.user_id = $1",
    )
    .bind(user.as_uuid())
    .fetch_all(&mut *conn)
    .await
    .map_err(down)?;
    let set = capabilities(&mut conn, user).await.map_err(down)?;
    Ok(Person {
        status,
        until,
        verified,
        owner,
        roles,
        capabilities: kernel::Capability::ALL
            .iter()
            .filter(|c| set.contains(**c))
            .map(|c| c.as_str().to_owned())
            .collect(),
    })
}

pub(crate) fn may_enter(status: &str, until: Option<OffsetDateTime>, now: OffsetDateTime) -> bool {
    match status {
        "active" | "unverified" => true,
        "suspended" => until.is_some_and(|until| until <= now),
        _ => false,
    }
}

pub async fn session_actor(
    state: &AppState,
    token: &SessionToken,
    is_unsafe: bool,
) -> Result<Option<Actor>, AppError> {
    let Some(secret) = decode(&token.0) else {
        return Ok(None);
    };
    let hash = Sha256::digest(secret).to_vec();
    let key = session_key(&hash);
    let mut row = cache()
        .get_or_load(&key, KEPT, || load_session(state, &hash))
        .await?;
    let fresh = is_unsafe && (*row).as_ref().is_some_and(|r| r.mfa_at.is_some());
    if fresh {
        row = Arc::new(load_session(state, &hash).await?);
    }
    let now = state.clock.now().as_offset();
    let Some(row) = (*row).clone() else {
        return Ok(None);
    };
    if now > row.idle || now > row.absolute {
        return Ok(None);
    }
    let person = if fresh {
        Arc::new(load_person(state, row.user).await?)
    } else {
        cache()
            .get_or_load(&user_key(row.user), KEPT, || load_person(state, row.user))
            .await?
    };
    if !may_enter(&person.status, person.until, now) {
        return Ok(None);
    }
    if now - row.seen >= Duration::from_secs(300) {
        sqlx::query(
            "update identity.sessions set last_seen_at = $2, idle_expires_at = $3
             where token_hash = $1",
        )
        .bind(&hash)
        .bind(now)
        .bind(now + 30 * DAY)
        .execute(state.db.pool())
        .await
        .map_err(down)?;
        cache().invalidate(&key);
    }
    Ok(Some(Actor::User {
        id: row.user,
        roles: person.roles.iter().cloned().map(RoleKey).collect(),
        capabilities: person
            .capabilities
            .iter()
            .filter_map(|c| c.parse::<kernel::Capability>().ok())
            .collect(),
        verified: person.verified,
        mfa_at: row.mfa_at.map(Timestamp::from_offset),
        is_owner: person.owner,
    }))
}

/// If the request already has an `Actor`, this layer leaves it alone: only code in this
/// process can put one there.
pub async fn session_layer(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    if request.extensions().get::<Actor>().is_none()
        && let Some(token) = cookie(request.headers(), "__Host-vc_session")
    {
        let is_unsafe = !request.method().is_safe();
        match session_actor(&state, &SessionToken(token), is_unsafe).await {
            Ok(Some(actor)) => {
                request.extensions_mut().insert(actor);
            }
            Ok(None) => {}
            Err(error) => {
                let id = platform::http::request_id(request.extensions());
                return platform::http::error_response(&error, &id);
            }
        }
    }
    next.run(request).await
}

pub async fn revoke(state: &AppState, token: &SessionToken) -> Result<(), AppError> {
    let Some(secret) = decode(&token.0) else {
        return Ok(());
    };
    let hash = Sha256::digest(secret).to_vec();
    sqlx::query("delete from identity.sessions where token_hash = $1")
        .bind(&hash)
        .execute(state.db.pool())
        .await
        .map_err(down)?;
    cache().invalidate(&session_key(&hash));
    Ok(())
}

pub async fn revoke_all(
    state: &AppState,
    user: UserId,
    except: Option<&SessionToken>,
) -> Result<(), AppError> {
    let kept = except
        .and_then(|token| decode(&token.0))
        .map(|secret| Sha256::digest(secret).to_vec())
        .unwrap_or_default();
    let gone: Vec<Vec<u8>> = sqlx::query_scalar(
        "delete from identity.sessions where user_id = $1 and token_hash <> $2
         returning token_hash",
    )
    .bind(user.as_uuid())
    .bind(kept)
    .fetch_all(state.db.pool())
    .await
    .map_err(down)?;
    for hash in gone {
        cache().invalidate(&session_key(&hash));
    }
    Ok(())
}

pub async fn logout(state: &AppState, headers: &HeaderMap) -> Result<Response, AppError> {
    if let Some(token) = cookie(headers, "__Host-vc_session") {
        revoke(state, &SessionToken(token)).await?;
    }
    let mut answer = StatusCode::NO_CONTENT.into_response();
    set(
        &mut answer,
        "__Host-vc_session",
        "",
        "; HttpOnly; Max-Age=0",
    );
    set(&mut answer, "vc_li", "", "; Max-Age=0");
    Ok(answer)
}

// Login

struct Found {
    id: Uuid,
    status: String,
    suspended_until: Option<OffsetDateTime>,
    deleted_at: Option<OffsetDateTime>,
    codes: bool,
    password_version: i32,
    password_hash: Option<String>,
}

pub async fn login(
    state: &AppState,
    ip: IpAddr,
    headers: &HeaderMap,
    body: LoginRequest,
    request_id: &RequestId,
) -> Response {
    match try_login(state, ip, headers, body).await {
        Ok(answer) => answer,
        Err((error, seconds)) => {
            let mut answer = platform::http::error_response(&error, request_id);
            let seconds = if error.code == "auth.busy" {
                Some(2)
            } else {
                seconds
            };
            if let Some(seconds) = seconds {
                answer
                    .headers_mut()
                    .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
            }
            answer
        }
    }
}

async fn try_login(
    state: &AppState,
    ip: IpAddr,
    headers: &HeaderMap,
    body: LoginRequest,
) -> Result<Response, (AppError, Option<u64>)> {
    let plain = |error: AppError| (error, None);
    let limited = |seconds: u64| (error("request.rate_limited", 429), Some(seconds));
    let now = state.clock.now().as_offset();
    let account = normalize_email(&body.email);
    let prefix = network(ip, 32, 64);
    type Row = (
        Uuid,
        String,
        Option<OffsetDateTime>,
        Option<OffsetDateTime>,
        bool,
        i32,
        Option<String>,
    );
    let row: Option<Row> = sqlx::query_as(
        "select u.id, u.status, u.suspended_until, u.deleted_at,
             u.totp_enabled_at is not null, u.password_version, c.password_hash
         from identity.users u left join identity.credentials c on c.user_id = u.id
         where u.email = $1::citext",
    )
    .bind(&account)
    .fetch_optional(state.db.pool())
    .await
    .map_err(|e| plain(down(e)))?;
    let found = row
        .map(|row| Found {
            id: row.0,
            status: row.1,
            suspended_until: row.2,
            deleted_at: row.3,
            codes: row.4,
            password_version: row.5,
            password_hash: row.6,
        })
        .filter(|f| f.deleted_at.is_none_or(|at| now <= at + 30 * DAY));
    let known = cookie(headers, "__Host-vc_dev2").is_some_and(|text| {
        found
            .as_ref()
            .is_some_and(|f| is_known(state, &text, f.id, f.password_version))
    });
    let (failures, _) = Try::admit(&account, &prefix, known, now, false).map_err(limited)?;
    if failures >= 3 && !known {
        let mut conn = state
            .db
            .pool()
            .acquire()
            .await
            .map_err(|e| plain(down(e)))?;
        let on = enabled(&mut conn, Flag::Captcha).await.map_err(plain)?;
        drop(conn);
        let token = body.captcha.unwrap_or_default();
        if on
            && !state
                .ports
                .captcha
                .verify(&token, ip)
                .await
                .unwrap_or(false)
        {
            return Err(plain(error("auth.captcha_required", 403)));
        }
    }
    let (_, this) = Try::admit(&account, &prefix, known, now, true).map_err(limited)?;
    let stored = found.as_ref().and_then(|f| f.password_hash.clone());
    let right = match verify(body.password.nfc().collect(), stored).await {
        Ok(right) => right,
        Err(error) => {
            this.no_failure(false);
            return Err(plain(error));
        }
    };
    let Some(found) = found.filter(|_| right) else {
        return Err(plain(error("auth.bad_credentials", 401)));
    };
    this.no_failure(true);
    enter(state, ip, headers, found, now).await.map_err(plain)
}

async fn enter(
    state: &AppState,
    ip: IpAddr,
    headers: &HeaderMap,
    found: Found,
    now: OffsetDateTime,
) -> Result<Response, AppError> {
    if found.status == "banned" {
        let details = serde_json::json!({ "reason": null });
        return Err(error("auth.banned", 403).with_details(details));
    }
    let suspended = !may_enter("suspended", found.suspended_until, now);
    if suspended && found.status == "deleted" && found.suspended_until.is_some() {
        sqlx::query(
            "update identity.users set deleted_at = null, status = 'suspended' where id = $1",
        )
        .bind(found.id)
        .execute(state.db.pool())
        .await
        .map_err(down)?;
        forget_user(UserId::from_uuid(found.id));
    }
    let was_suspended = found.status == "deleted" && found.suspended_until.is_some();
    if suspended && (found.status == "suspended" || was_suspended) {
        let until = found.suspended_until.map(Timestamp::from_offset);
        let details = serde_json::json!({ "reason": null, "until": until });
        return Err(error("auth.suspended", 403).with_details(details));
    }
    if found.codes {
        let mut accounts = ACCOUNTS.lock().unwrap_or_else(PoisonError::into_inner);
        accounts.remove(&format!("codes of {}", found.id));
        drop(accounts);
        let user = UserId::from_uuid(found.id);
        let end = now.unix_timestamp() + 300;
        let mut answer = Json(LoginResponse {
            mfa_required: true,
            mfa_ticket: Some(ticket(state, user, end, ip)?),
        })
        .into_response();
        let private = HeaderValue::from_static("private, no-store");
        answer.headers_mut().insert(header::CACHE_CONTROL, private);
        return Ok(answer);
    }
    let mut conn = state.db.acquire().await.map_err(down)?;
    let mut tx = conn.begin().await.map_err(down)?;
    let opened = open_session(&mut tx, ip, headers, found.id, None, now).await?;
    tx.commit().await.map_err(down)?;
    let mut answer = Json(LoginResponse {
        mfa_required: false,
        mfa_ticket: None,
    })
    .into_response();
    greet(
        state,
        &mut answer,
        &opened,
        found.id,
        found.password_version,
    )?;
    Ok(answer)
}

/// A session whose row is written; the browser does not know it yet.
pub(crate) struct Opened {
    secret: [u8; 32],
    old: Option<Vec<u8>>,
}

/// The new session of a login, instead of the one this browser had.
pub(crate) async fn open_session(
    tx: &mut PgConnection,
    ip: IpAddr,
    headers: &HeaderMap,
    user: Uuid,
    mfa_at: Option<OffsetDateTime>,
    now: OffsetDateTime,
) -> Result<Opened, AppError> {
    let secret = random();
    let old = cookie(headers, "__Host-vc_session")
        .and_then(|text| decode(&text))
        .map(|old| Sha256::digest(old).to_vec());
    let agent: String = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .chars()
        .take(200)
        .collect();
    sqlx::query(
        "update identity.users set deleted_at = null,
             status = case when email_verified_at is null then 'unverified' else 'active' end
         where id = $1 and status = 'deleted'",
    )
    .bind(user)
    .execute(&mut *tx)
    .await
    .map_err(down)?;
    sqlx::query("delete from identity.sessions where token_hash = $1")
        .bind(&old)
        .execute(&mut *tx)
        .await
        .map_err(down)?;
    sqlx::query(
        "insert into identity.sessions (id, user_id, token_hash, created_at, last_seen_at,
             idle_expires_at, absolute_expires_at, ip_prefix, user_agent, mfa_at)
         values ($1, $2, $3, $4, $4, $5, $6, $7, $8, $9)",
    )
    .bind(Uuid::now_v7())
    .bind(user)
    .bind(Sha256::digest(secret).to_vec())
    .bind(now)
    .bind(now + 30 * DAY)
    .bind(now + 90 * DAY)
    .bind(network(ip, 24, 48))
    .bind(agent)
    .bind(mfa_at)
    .execute(&mut *tx)
    .await
    .map_err(down)?;
    Ok(Opened { secret, old })
}

/// After the commit: the caches forget the old state, the browser gets its cookies.
pub(crate) fn greet(
    state: &AppState,
    answer: &mut Response,
    opened: &Opened,
    user: Uuid,
    password_version: i32,
) -> Result<(), AppError> {
    if let Some(old) = &opened.old {
        cache().invalidate(&session_key(old));
    }
    forget_user(UserId::from_uuid(user));
    let own = "; HttpOnly; Max-Age=7776000";
    set(answer, "__Host-vc_session", &encode(&opened.secret), own);
    set(answer, "vc_li", "1", "; Max-Age=7776000");
    let device = device(state, Uuid::now_v7(), user, password_version)?;
    let year = "; HttpOnly; Max-Age=31536000";
    set(answer, "__Host-vc_dev2", &device, year);
    Ok(())
}

// Commands

fn by_command(action: &'static str, user: Uuid) -> AuditEntry {
    AuditEntry {
        ctx: Ctx {
            actor: Actor::Guest { device: None },
            request_id: RequestId(action.to_owned()),
            now: Timestamp::now(),
        },
        action,
        target_type: "user",
        target_id: user.to_string(),
        before: None,
        after: None,
        reason: None,
        ip_prefix: None,
    }
}

pub async fn bootstrap_owner(
    state: &AppState,
    email: &str,
    password: &str,
) -> Result<(), AppError> {
    let valid = email
        .split_once('@')
        .is_some_and(|(name, host)| !name.is_empty() && host.contains('.'));
    if !valid {
        return Err(error("auth.email_invalid", 422));
    }
    policy(password)?;
    let user = UserId::new();
    let handle = format!("owner_{}", &Uuid::now_v7().simple().to_string()[20..]);
    let mut tx = state.db.pool().begin().await.map_err(inside)?;
    sqlx::query(
        "insert into identity.users
             (id, handle, email, email_verified_at, display_name, status, is_owner)
         values ($1, $2, $3, now(), 'Chủ trang', 'active', true)",
    )
    .bind(user.as_uuid())
    .bind(handle)
    .bind(email)
    .execute(&mut *tx)
    .await
    .map_err(inside)?;
    sqlx::query(
        "insert into identity.user_roles (user_id, role_id)
         select $1, id from identity.roles where key::text = 'admin'",
    )
    .bind(user.as_uuid())
    .execute(&mut *tx)
    .await
    .map_err(inside)?;
    set_password(&mut tx, user, password).await?;
    record(&mut tx, by_command("admin.bootstrap", user.as_uuid())).await?;
    tx.commit().await.map_err(inside)
}

pub async fn reset_2fa(state: &AppState, email: &str) -> Result<(), AppError> {
    let mut tx = state.db.pool().begin().await.map_err(inside)?;
    let user: Uuid = sqlx::query_scalar(
        "update identity.users set totp_enabled_at = null, totp_secret_enc = null,
             mfa_key_id = null, mfa_failures = 0, mfa_locked_at = null, mfa_last_step = null
         where email = $1::citext returning id",
    )
    .bind(normalize_email(email))
    .fetch_one(&mut *tx)
    .await
    .map_err(inside)?;
    for sql in [
        "delete from identity.sessions where user_id = $1",
        "delete from identity.recovery_codes where user_id = $1",
    ] {
        sqlx::query(sql)
            .bind(user)
            .execute(&mut *tx)
            .await
            .map_err(inside)?;
    }
    let entry = by_command("admin.reset_2fa", user);
    let user = UserId::from_uuid(user);
    let request = entry.ctx.request_id.clone();
    report(&mut tx, user, "mfa_reset", entry.ctx.now, &request).await?;
    record(&mut tx, entry).await?;
    tx.commit().await.map_err(inside)
}

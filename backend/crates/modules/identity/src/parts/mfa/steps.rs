//! What the five routes do.

use std::collections::HashSet;
use std::net::IpAddr;
use std::sync::{LazyLock, Mutex, PoisonError};

use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use kernel::{AppError, RequestId, Timestamp, UserId};
use platform::access::SessionActor;
use platform::{AppState, cache};
use sha2::{Digest, Sha256};
use sqlx::{Acquire, PgConnection};
use time::OffsetDateTime;
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

use super::codes;
use super::events::{is_staff, notice, report};
use crate::api::dto::{Login2faRequest, MfaDisableRequest, MfaEnableResponse, MfaSetupResponse};
use crate::api::{db_err, normalize_email};
use crate::id01::{
    Try, cookie, decode, error, greet, is_known, may_enter, network, open_session, session_key,
    ticket_user, verify,
};

/// An error, and the seconds to wait if a limit refused.
pub(crate) struct Refused(AppError, Option<u64>);

impl From<AppError> for Refused {
    fn from(error: AppError) -> Self {
        Self(error, None)
    }
}

impl Refused {
    pub(crate) fn answer(&self, request_id: &RequestId) -> Response {
        let mut answer = platform::http::error_response(&self.0, request_id);
        if let Some(seconds) = self.1 {
            let seconds = HeaderValue::from(seconds);
            answer.headers_mut().insert(header::RETRY_AFTER, seconds);
        }
        answer
    }
}

fn limited(seconds: u64) -> Refused {
    Refused(error("request.rate_limited", 429), Some(seconds))
}

pub(crate) fn wrong_code() -> AppError {
    error("auth.mfa_invalid", 403)
}

fn no_ticket() -> AppError {
    error("auth.token_invalid", 401)
}

fn already_on() -> AppError {
    AppError::conflict("auth.mfa_already_on")
}

fn not_set_up() -> AppError {
    AppError::conflict("auth.mfa_not_set_up")
}

fn key(state: &AppState) -> Result<&[u8; 32], AppError> {
    let key = state.config.mfa_key.as_ref();
    key.map(platform::Secret::expose)
        .ok_or_else(|| AppError::internal(anyhow::anyhow!("VOCUC_MFA_KEY is missing")))
}

/// Limit A for codes: a counter of its own for each account and prefix.
fn admit(user: UserId, ip: IpAddr, now: OffsetDateTime) -> Result<Try, Refused> {
    let account = format!("codes of {user}");
    Try::admit(&account, &network(ip, 32, 64), true, now, true)
        .map(|(_, this)| this)
        .map_err(limited)
}

/// The password of somebody who is logged in; it counts like one at the login.
pub(crate) async fn check_password(
    state: &AppState,
    user: UserId,
    ip: IpAddr,
    password: &str,
) -> Result<(), Refused> {
    let mut conn = state.db.acquire().await?;
    let (email, stored): (Option<String>, Option<String>) = sqlx::query_as(
        "select u.email::text, c.password_hash from identity.users u
         left join identity.credentials c on c.user_id = u.id where u.id = $1",
    )
    .bind(user.as_uuid())
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    drop(conn);
    let account = normalize_email(&email.unwrap_or_default());
    let now = state.clock.now().as_offset();
    let (_, this) =
        Try::admit(&account, &network(ip, 32, 64), false, now, true).map_err(limited)?;
    match verify(password.nfc().collect(), stored).await {
        Ok(true) => {
            this.no_failure(true);
            Ok(())
        }
        Ok(false) => Err(error("auth.bad_credentials", 401).into()),
        Err(busy) => {
            this.no_failure(false);
            Err(busy.into())
        }
    }
}

/// One try. It is counted first, and the row stays locked until the caller commits, so of
/// many tries at the same moment each sees the count of the one before.
///
/// `false`: a wrong code. The caller must commit then as well.
async fn spend(
    tx: &mut PgConnection,
    state: &AppState,
    user: UserId,
    text: &str,
    request_id: &RequestId,
) -> Result<bool, AppError> {
    let counted: Option<(i32, Option<Vec<u8>>)> = sqlx::query_as(
        "update identity.users set mfa_failures = mfa_failures + 1
         where id = $1 and mfa_failures < 10 and totp_enabled_at is not null
         returning mfa_failures, totp_secret_enc",
    )
    .bind(user.as_uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(db_err)?;
    let Some((failures, stored)) = counted else {
        let on: bool = sqlx::query_scalar(
            "select totp_enabled_at is not null from identity.users where id = $1",
        )
        .bind(user.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        return Err(if on {
            error("auth.mfa_locked", 403)
        } else {
            not_set_up()
        });
    };
    let now = state.clock.now();
    let secret = codes::open(key(state)?, &stored.unwrap_or_default(), user);
    let unix = now.as_offset().unix_timestamp();
    let step = secret.and_then(|secret| codes::step_of(&secret, text, unix));
    let right = match step {
        Some(step) => sqlx::query(
            "update identity.users set mfa_last_step = $2
             where id = $1 and coalesce(mfa_last_step, -1) < $2",
        )
        .bind(user.as_uuid())
        .bind(step),
        None => sqlx::query(
            "update identity.recovery_codes set used_at = $3
             where user_id = $1 and code_hash = $2 and used_at is null",
        )
        .bind(user.as_uuid())
        .bind(codes::recovery_bytes(text).map(|b| Sha256::digest(b).to_vec()))
        .bind(now.as_offset()),
    }
    .execute(&mut *tx)
    .await
    .map_err(db_err)?
    .rows_affected()
        == 1;
    if right {
        sqlx::query("update identity.users set mfa_failures = 0 where id = $1")
            .bind(user.as_uuid())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
    } else if failures == 10 {
        sqlx::query("update identity.users set mfa_locked_at = $2 where id = $1")
            .bind(user.as_uuid())
            .bind(now.as_offset())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        report(tx, user, "mfa_locked", now, request_id).await?;
        notice(tx, user, "mfa_locked").await?;
    }
    Ok(right)
}

/// One code for something else than a session, such as leaving (ID-02).
pub(crate) async fn check_code(
    state: &AppState,
    actor: &SessionActor,
    ip: IpAddr,
    text: &str,
) -> Result<(), Refused> {
    let this = admit(actor.id, ip, actor.ctx.now.as_offset())?;
    let mut conn = state.db.acquire().await?;
    let mut tx = conn.begin().await.map_err(db_err)?;
    let right = match spend(&mut tx, state, actor.id, text, &actor.ctx.request_id).await {
        Ok(right) => right,
        Err(error) => {
            this.no_failure(false);
            return Err(error.into());
        }
    };
    tx.commit().await.map_err(db_err)?;
    if !right {
        return Err(wrong_code().into());
    }
    this.no_failure(true);
    Ok(())
}

/// The hash of the session that this request came with.
pub(crate) fn session_hash(headers: &HeaderMap) -> Vec<u8> {
    cookie(headers, "__Host-vc_session")
        .and_then(|text| decode(&text))
        .map(|token| Sha256::digest(token).to_vec())
        .unwrap_or_default()
}

/// A code was accepted in this session.
async fn mark(tx: &mut PgConnection, hash: &[u8], now: Timestamp) -> Result<(), AppError> {
    sqlx::query("update identity.sessions set mfa_at = $2 where token_hash = $1")
        .bind(hash)
        .bind(now.as_offset())
        .execute(tx)
        .await
        .map_err(db_err)?;
    Ok(())
}

pub(super) async fn setup(
    state: &AppState,
    actor: &SessionActor,
    ip: IpAddr,
    password: &str,
) -> Result<MfaSetupResponse, Refused> {
    check_password(state, actor.id, ip, password).await?;
    let secret: [u8; 20] = codes::random();
    let key = key(state)?;
    let key_id = format!("{:x}", Sha256::digest(key))[..8].to_owned();
    let mut conn = state.db.acquire().await?;
    let mut tx = conn.begin().await.map_err(db_err)?;
    let changed = sqlx::query(
        "update identity.users
         set totp_secret_enc = $2, mfa_key_id = $3, mfa_last_step = null
         where id = $1 and totp_enabled_at is null",
    )
    .bind(actor.id.as_uuid())
    .bind(codes::seal(key, &secret, actor.id))
    .bind(key_id)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?
    .rows_affected();
    if changed == 0 {
        return Err(already_on().into());
    }
    notice(&mut tx, actor.id, "mfa_setup").await?;
    tx.commit().await.map_err(db_err)?;
    let secret = codes::base32(&secret);
    let uri = format!(
        "otpauth://totp/TieuThuyetVoCuc?secret={secret}&issuer=TieuThuyetVoCuc&algorithm=SHA1&digits=6&period=30"
    );
    Ok(MfaSetupResponse { secret, uri })
}

pub(super) async fn enable(
    state: &AppState,
    actor: &SessionActor,
    ip: IpAddr,
    headers: &HeaderMap,
    text: &str,
) -> Result<MfaEnableResponse, Refused> {
    let mut conn = state.db.acquire().await?;
    let mut tx = conn.begin().await.map_err(db_err)?;
    let (stored, on): (Option<Vec<u8>>, bool) = sqlx::query_as(
        "select totp_secret_enc, totp_enabled_at is not null
         from identity.users where id = $1 for update",
    )
    .bind(actor.id.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .map_err(db_err)?;
    if on {
        return Err(already_on().into());
    }
    let stored = stored.ok_or_else(not_set_up)?;
    let now = actor.ctx.now;
    let this = admit(actor.id, ip, now.as_offset())?;
    let secret = codes::open(key(state)?, &stored, actor.id);
    let unix = now.as_offset().unix_timestamp();
    let Some(step) = secret.and_then(|secret| codes::step_of(&secret, text, unix)) else {
        return Err(wrong_code().into());
    };
    sqlx::query("update identity.users set totp_enabled_at = $2, mfa_last_step = $3 where id = $1")
        .bind(actor.id.as_uuid())
        .bind(now.as_offset())
        .bind(step)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    let mut recovery_codes = Vec::new();
    for _ in 0..10 {
        let code: [u8; 10] = codes::random();
        sqlx::query("insert into identity.recovery_codes (user_id, code_hash) values ($1, $2)")
            .bind(actor.id.as_uuid())
            .bind(Sha256::digest(code).to_vec())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        recovery_codes.push(codes::base32(&code));
    }
    let hash = session_hash(headers);
    mark(&mut tx, &hash, now).await?;
    report(&mut tx, actor.id, "mfa_enabled", now, &actor.ctx.request_id).await?;
    tx.commit().await.map_err(db_err)?;
    this.no_failure(true);
    cache().invalidate(&session_key(&hash));
    Ok(MfaEnableResponse { recovery_codes })
}

pub(super) async fn reauth(
    state: &AppState,
    actor: &SessionActor,
    ip: IpAddr,
    headers: &HeaderMap,
    text: &str,
) -> Result<(), Refused> {
    let this = admit(actor.id, ip, actor.ctx.now.as_offset())?;
    let mut conn = state.db.acquire().await?;
    let mut tx = conn.begin().await.map_err(db_err)?;
    let right = match spend(&mut tx, state, actor.id, text, &actor.ctx.request_id).await {
        Ok(right) => right,
        Err(error) => {
            this.no_failure(false);
            return Err(error.into());
        }
    };
    let hash = session_hash(headers);
    if right {
        mark(&mut tx, &hash, actor.ctx.now).await?;
    }
    tx.commit().await.map_err(db_err)?;
    if !right {
        return Err(wrong_code().into());
    }
    this.no_failure(true);
    cache().invalidate(&session_key(&hash));
    Ok(())
}

pub(super) async fn disable(
    state: &AppState,
    actor: &SessionActor,
    ip: IpAddr,
    body: &MfaDisableRequest,
) -> Result<(), Refused> {
    let mut conn = state.db.acquire().await?;
    if is_staff(&mut conn, actor.id).await? {
        return Err(AppError::forbidden("auth.forbidden").into());
    }
    drop(conn);
    check_password(state, actor.id, ip, &body.password).await?;
    let now = actor.ctx.now;
    let request_id = &actor.ctx.request_id;
    let this = admit(actor.id, ip, now.as_offset())?;
    let mut conn = state.db.acquire().await?;
    let mut tx = conn.begin().await.map_err(db_err)?;
    match spend(&mut tx, state, actor.id, &body.code, request_id).await {
        Ok(true) => {}
        Ok(false) => {
            tx.commit().await.map_err(db_err)?;
            return Err(wrong_code().into());
        }
        Err(error) => {
            this.no_failure(false);
            return Err(error.into());
        }
    }
    for sql in [
        "update identity.users set totp_secret_enc = null, totp_enabled_at = null,
             mfa_key_id = null, mfa_last_step = null where id = $1",
        "delete from identity.recovery_codes where user_id = $1",
    ] {
        sqlx::query(sql)
            .bind(actor.id.as_uuid())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
    }
    let sessions: Vec<Vec<u8>> = sqlx::query_scalar(
        "update identity.sessions set mfa_at = null where user_id = $1 returning token_hash",
    )
    .bind(actor.id.as_uuid())
    .fetch_all(&mut *tx)
    .await
    .map_err(db_err)?;
    report(&mut tx, actor.id, "mfa_disabled", now, request_id).await?;
    notice(&mut tx, actor.id, "mfa_disabled").await?;
    tx.commit().await.map_err(db_err)?;
    this.no_failure(true);
    for hash in sessions {
        cache().invalidate(&session_key(&hash));
    }
    Ok(())
}

/// Tickets that have opened a session. (A real implementation forgets old ones.)
static USED: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Mutex::default);

fn is_used(ticket: &str) -> bool {
    let used = USED.lock().unwrap_or_else(PoisonError::into_inner);
    used.contains(ticket)
}

/// `false`: somebody was faster.
fn use_up(ticket: String) -> bool {
    let mut used = USED.lock().unwrap_or_else(PoisonError::into_inner);
    used.insert(ticket)
}

pub(super) async fn login(
    state: &AppState,
    ip: IpAddr,
    headers: &HeaderMap,
    body: Login2faRequest,
    request_id: &RequestId,
) -> Result<Response, Refused> {
    let user = ticket_user(state, &body.mfa_ticket, ip)
        .filter(|_| !is_used(&body.mfa_ticket))
        .ok_or_else(no_ticket)?;
    let now = state.clock.now();
    let this = admit(user, ip, now.as_offset())?;
    let mut conn = state.db.acquire().await?;
    let mut tx = conn.begin().await.map_err(db_err)?;
    let (status, until, version): (String, Option<OffsetDateTime>, i32) = sqlx::query_as(
        "select status, suspended_until, password_version
         from identity.users where id = $1 for update",
    )
    .bind(user.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .map_err(db_err)?;
    let refused = match status.as_str() {
        "banned" => Some("auth.banned"),
        "suspended" if !may_enter(&status, until, now.as_offset()) => Some("auth.suspended"),
        _ => None,
    };
    if let Some(code) = refused {
        this.no_failure(false);
        return Err(error(code, 403).into());
    }
    match spend(&mut tx, state, user, &body.code, request_id).await {
        Ok(true) => {}
        Ok(false) => {
            tx.commit().await.map_err(db_err)?;
            return Err(wrong_code().into());
        }
        Err(error) => {
            this.no_failure(false);
            return Err(error.into());
        }
    }
    let id: Uuid = user.as_uuid();
    let known =
        cookie(headers, "__Host-vc_dev2").is_some_and(|text| is_known(state, &text, id, version));
    if !known && is_staff(&mut tx, user).await? {
        report(&mut tx, user, "staff_login_new_device", now, request_id).await?;
    }
    let at = now.as_offset();
    let opened = open_session(&mut tx, ip, headers, id, Some(at), at).await?;
    if !use_up(body.mfa_ticket) {
        return Err(no_ticket().into());
    }
    tx.commit().await.map_err(db_err)?;
    this.no_failure(true);
    let mut answer = StatusCode::NO_CONTENT.into_response();
    greet(state, &mut answer, &opened, id, version)?;
    Ok(answer)
}

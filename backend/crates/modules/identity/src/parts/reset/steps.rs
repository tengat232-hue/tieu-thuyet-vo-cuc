//! Throwaway reference for the acceptance pack of ID-02 (never merged): the smallest code
//! that does what the pack asks for.
#![allow(clippy::pedantic)]

use std::net::IpAddr;

use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use kernel::{AppError, RequestId, UserId};
use platform::access::SessionActor;
use platform::{AppState, cache};
use sha2::{Digest, Sha256};
use sqlx::{Acquire, PgConnection};

use crate::api::dto::{ChangePasswordRequest, PasswordResetConfirmRequest, PasswordResetRequest};
use crate::api::{db_err, normalize_email};
use crate::id01::{device_cookie, encode, forget_user, random, session_key, set, set_password};
use crate::parts::mfa::events::{notice, report};
use crate::parts::mfa::steps::{Refused, check_password, session_hash};
use crate::parts::register::accounts::{captcha, confirm, token_owner, wrong_field};

pub(crate) const FOR_A_YEAR: &str = "; HttpOnly; Max-Age=31536000";
const FOR_90_DAYS: &str = "; HttpOnly; Max-Age=7776000";

/// The same work for every text. The job finds out whether there is somebody to write to.
pub(super) async fn ask(
    state: &AppState,
    ip: IpAddr,
    body: PasswordResetRequest,
) -> Result<(), AppError> {
    captcha(state, &body.captcha, ip).await?;
    let mut conn = state.db.acquire().await?;
    let known: Option<uuid::Uuid> =
        sqlx::query_scalar("select id from identity.users where email = $1::citext")
            .bind(normalize_email(&body.email))
            .fetch_optional(&mut *conn)
            .await
            .map_err(db_err)?;
    let user = known.map_or_else(UserId::new, UserId::from_uuid);
    notice(&mut conn, user, "reset_password").await
}

/// Ends all sessions but one and all open links. The caller tells the cache after the commit.
pub(crate) async fn end_all(
    tx: &mut PgConnection,
    user: UserId,
    keep: &[u8],
) -> Result<Vec<Vec<u8>>, AppError> {
    sqlx::query("delete from identity.email_tokens where user_id = $1")
        .bind(user.as_uuid())
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    sqlx::query_scalar(
        "delete from identity.sessions where user_id = $1 and token_hash <> $2
         returning token_hash",
    )
    .bind(user.as_uuid())
    .bind(keep)
    .fetch_all(tx)
    .await
    .map_err(db_err)
}

pub(crate) fn forget_sessions(hashes: &[Vec<u8>]) {
    for hash in hashes {
        cache().invalidate(&session_key(hash));
    }
}

pub(super) async fn set_new(
    state: &AppState,
    body: PasswordResetConfirmRequest,
    request_id: &RequestId,
) -> Result<Response, AppError> {
    let now = state.clock.now();
    let mut conn = state.db.acquire().await?;
    let mut tx = conn.begin().await.map_err(db_err)?;
    let (user, hash) = token_owner(&mut tx, &body.token, "reset_password", now.as_offset()).await?;
    confirm(&mut tx, user, &hash, now.as_offset()).await?;
    let closed: Option<time::OffsetDateTime> =
        sqlx::query_scalar("select mfa_locked_at from identity.users where id = $1")
            .bind(user.as_uuid())
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
    set_password(&mut tx, user, &body.password).await?;
    sqlx::query("update identity.users set mfa_locked_at = $2 where id = $1")
        .bind(user.as_uuid())
        .bind(closed)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    let sessions = end_all(&mut tx, user, &[]).await?;
    report(&mut tx, user, "password_changed", now, request_id).await?;
    notice(&mut tx, user, "password_changed").await?;
    tx.commit().await.map_err(db_err)?;
    drop(conn);
    forget_sessions(&sessions);
    forget_user(user);
    let mut answer = StatusCode::NO_CONTENT.into_response();
    let device = device_cookie(state, user).await?;
    set(&mut answer, "__Host-vc_dev2", &device, FOR_A_YEAR);
    Ok(answer)
}

pub(crate) async fn change(
    state: &AppState,
    actor: &SessionActor,
    ip: IpAddr,
    headers: &HeaderMap,
    body: ChangePasswordRequest,
) -> Result<Response, Refused> {
    check_password(state, actor.id, ip, &body.current).await?;
    let old = session_hash(headers);
    let secret = random();
    let mut conn = state.db.acquire().await?;
    let mut tx = conn.begin().await.map_err(db_err)?;
    set_password(&mut tx, actor.id, &body.next)
        .await
        .map_err(|e| match &e.fields {
            Some(fields) => {
                let why = fields.values().next().copied().unwrap_or("not_allowed");
                wrong_field(e.code, e.status, "next", why)
            }
            None => e,
        })?;
    let mut sessions = end_all(&mut tx, actor.id, &old).await?;
    sqlx::query("update identity.sessions set token_hash = $2 where token_hash = $1")
        .bind(&old)
        .bind(Sha256::digest(secret).to_vec())
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    let request_id = &actor.ctx.request_id;
    report(
        &mut tx,
        actor.id,
        "password_changed",
        actor.ctx.now,
        request_id,
    )
    .await?;
    notice(&mut tx, actor.id, "password_changed").await?;
    tx.commit().await.map_err(db_err)?;
    drop(conn);
    sessions.push(old);
    forget_sessions(&sessions);
    let mut answer = StatusCode::NO_CONTENT.into_response();
    let token = encode(&secret);
    set(&mut answer, "__Host-vc_session", &token, FOR_90_DAYS);
    let device = device_cookie(state, actor.id).await?;
    set(&mut answer, "__Host-vc_dev2", &device, FOR_A_YEAR);
    Ok(answer)
}

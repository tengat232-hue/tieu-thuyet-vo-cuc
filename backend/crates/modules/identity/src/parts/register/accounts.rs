//! Throwaway reference for the acceptance pack of ID-02 (never merged): the smallest code
//! that does what the pack asks for.
#![allow(clippy::pedantic)]

use std::net::IpAddr;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use governance::api::{Flag, enabled};
use kernel::{Actor, AppError, RequestId, UserId};
use platform::AppState;
use sha2::{Digest, Sha256};
use sqlx::{Acquire, PgConnection};
use time::OffsetDateTime;

use crate::api::dto::{RegisterRequest, VerifyEmailRequest};
use crate::api::{TERMS_VERSION, db_err, normalize_email, valid_handle};
use crate::id01::{decode, error, forget_user, policy, set_password};
use crate::parts::mfa::events::notice;
use crate::parts::mfa::steps::{Refused, check_password};

/// An error about one field of the body.
pub(crate) fn wrong_field(
    code: &'static str,
    status: u16,
    field: &str,
    why: &'static str,
) -> AppError {
    AppError {
        status,
        ..AppError::invalid(code, [(field.to_owned(), why)].into())
    }
}

/// Always needed, whatever the flag `captcha` says.
pub(crate) async fn captcha(state: &AppState, token: &str, ip: IpAddr) -> Result<(), AppError> {
    match state.ports.captcha.verify(token, ip).await {
        Ok(true) => Ok(()),
        _ => Err(error("auth.captcha_failed", 403)),
    }
}

fn valid_email(email: &str) -> bool {
    let plain = |c: char| c.is_ascii_graphic() && !",<>".contains(c);
    let Some((name, host)) = email.split_once('@') else {
        return false;
    };
    email.len() <= 254
        && email.chars().all(plain)
        && (1..=64).contains(&name.len())
        && !host.contains('@')
        && host.contains('.')
        && host.split('.').all(|part| !part.is_empty())
}

pub(super) async fn register(
    state: &AppState,
    ip: IpAddr,
    body: RegisterRequest,
) -> Result<(), AppError> {
    let mut conn = state.db.acquire().await?;
    if !enabled(&mut conn, Flag::Registration).await? {
        return Err(error("auth.registration_closed", 403));
    }
    drop(conn);
    let email = body.email.trim();
    if !valid_email(email) {
        return Err(wrong_field("auth.email_invalid", 422, "email", "invalid"));
    }
    captcha(state, &body.captcha, ip).await?;
    policy(&body.password)?;
    if !valid_handle(&body.handle) {
        return Err(wrong_field("auth.handle_invalid", 422, "handle", "invalid"));
    }
    if !body.consent {
        return Err(wrong_field(
            "auth.consent_required",
            422,
            "consent",
            "required",
        ));
    }
    let mut conn = state.db.acquire().await?;
    let mut tx = conn.begin().await.map_err(db_err)?;
    let user = UserId::new();
    let added = sqlx::query(
        "insert into identity.users
             (id, handle, email, display_name, status, terms_accepted_at, terms_version)
         values ($1, $2, $3, $2, 'unverified', $4, $5) on conflict do nothing",
    )
    .bind(user.as_uuid())
    .bind(&body.handle)
    .bind(email)
    .bind(state.clock.now().as_offset())
    .bind(TERMS_VERSION)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?
    .rows_affected();
    if added == 0 {
        let known: bool = sqlx::query_scalar(
            "select exists (select from identity.users where email = $1::citext)",
        )
        .bind(normalize_email(email))
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        return Err(if known {
            wrong_field("auth.email_taken", 409, "email", "taken")
        } else {
            wrong_field("auth.handle_taken", 409, "handle", "taken")
        });
    }
    tx.commit().await.map_err(db_err)?;
    let mut tx = conn.begin().await.map_err(db_err)?;
    set_password(&mut tx, user, &body.password).await?;
    sqlx::query(
        "insert into identity.user_roles (user_id, role_id)
         select $1, id from identity.roles where key::text = 'reader'",
    )
    .bind(user.as_uuid())
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    notice(&mut tx, user, "verify_email").await?;
    tx.commit().await.map_err(db_err)
}

fn no_token() -> AppError {
    error("auth.token_invalid", 401)
}

/// Whose token this is, if it still works. The hash is what the table holds.
pub(crate) async fn token_owner(
    conn: &mut PgConnection,
    text: &str,
    purpose: &str,
    now: OffsetDateTime,
) -> Result<(UserId, Vec<u8>), AppError> {
    let hash = decode(text).map(|token| Sha256::digest(token).to_vec());
    let row: Option<(uuid::Uuid, OffsetDateTime)> = sqlx::query_as(
        "select t.user_id, t.expires_at from identity.email_tokens t
         join identity.users u on u.id = t.user_id
         where t.token_hash = $1 and t.purpose = $2 and t.used_at is null
             and u.deleted_at is null and u.status <> 'banned'",
    )
    .bind(&hash)
    .bind(purpose)
    .fetch_optional(conn)
    .await
    .map_err(db_err)?;
    let (user, end) = row.ok_or_else(no_token)?;
    if now > end {
        return Err(error("auth.token_expired", 401));
    }
    Ok((UserId::from_uuid(user), hash.unwrap_or_default()))
}

/// Uses the token up, and confirms the address: whoever has the token has read the mail.
pub(crate) async fn confirm(
    tx: &mut PgConnection,
    user: UserId,
    hash: &[u8],
    now: OffsetDateTime,
) -> Result<(), AppError> {
    let used = sqlx::query(
        "update identity.email_tokens set used_at = $2
         where token_hash = $1",
    )
    .bind(hash)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?
    .rows_affected();
    if used == 0 {
        return Err(no_token());
    }
    sqlx::query(
        "update identity.users set email_verified_at = coalesce(email_verified_at, $2),
             status = case status when 'unverified' then 'active' else status end
         where id = $1",
    )
    .bind(user.as_uuid())
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    Ok(())
}

pub(super) async fn verify(
    state: &AppState,
    ip: IpAddr,
    actor: Option<&Actor>,
    body: VerifyEmailRequest,
) -> Result<(), Refused> {
    let now = state.clock.now().as_offset();
    let mut conn = state.db.acquire().await?;
    let (user, hash) = token_owner(&mut conn, &body.token, "verify_email", now).await?;
    drop(conn);
    if actor.and_then(Actor::user_id) != Some(user) {
        let Some(password) = &body.password else {
            return Err(error("auth.password_required", 403).into());
        };
        check_password(state, user, ip, password).await?;
    }
    let mut conn = state.db.acquire().await?;
    let mut tx = conn.begin().await.map_err(db_err)?;
    confirm(&mut tx, user, &hash, now).await?;
    tx.commit().await.map_err(db_err)?;
    forget_user(user);
    Ok(())
}

pub(super) async fn resend(state: &AppState, user: UserId) -> Result<(), AppError> {
    let mut conn = state.db.acquire().await?;
    notice(&mut conn, user, "verify_email").await
}

/// 204, 201 or 202, or the error.
pub(crate) fn plain(
    result: Result<(), AppError>,
    good: StatusCode,
    request_id: &RequestId,
) -> Response {
    match result {
        Ok(()) => good.into_response(),
        Err(error) => platform::http::error_response(&error, request_id),
    }
}

//! Throwaway reference for the acceptance pack of ID-02 (never merged): the smallest code
//! that does what the pack asks for.
#![allow(clippy::pedantic)]

use std::net::IpAddr;
use std::pin::Pin;
use std::time::Duration;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use kernel::{Actor, AppError, UserId};
use platform::access::SessionActor;
use platform::jobs::{JobContext, JobError};
use platform::{AppState, emit};
use serde_json::Value;
use sqlx::Acquire;
use time::OffsetDateTime;

use crate::api::db_err;
use crate::api::dto::DeleteMeRequest;
use crate::api::events::UserDeletedV1;
use crate::id01::{error, forget_user, random, set};
use crate::parts::mfa::steps::{Refused, check_code, check_password, wrong_code};
use crate::parts::reset::steps::{end_all, forget_sessions};

const DAY: Duration = Duration::from_secs(86_400);

pub(super) async fn leave(
    state: &AppState,
    actor: &SessionActor,
    ip: IpAddr,
    body: DeleteMeRequest,
) -> Result<Response, Refused> {
    if matches!(actor.ctx.actor, Actor::User { is_owner: true, .. }) {
        return Err(error("auth.owner_protected", 403).into());
    }
    check_password(state, actor.id, ip, &body.password).await?;
    let mut conn = state.db.acquire().await?;
    let codes: bool =
        sqlx::query_scalar("select totp_enabled_at is not null from identity.users where id = $1")
            .bind(actor.id.as_uuid())
            .fetch_one(&mut *conn)
            .await
            .map_err(db_err)?;
    drop(conn);
    if codes {
        let code = body.code.as_deref().ok_or_else(wrong_code)?;
        check_code(state, actor, ip, code).await?;
    }
    let mut conn = state.db.acquire().await?;
    let mut tx = conn.begin().await.map_err(db_err)?;
    sqlx::query(
        "update identity.users set deleted_at = $2, status = case
             when status = 'banned' or (status = 'suspended' and suspended_until is null)
             then status else 'deleted' end
         where id = $1",
    )
    .bind(actor.id.as_uuid())
    .bind(actor.ctx.now.as_offset())
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    let sessions: Vec<Vec<u8>> =
        sqlx::query_scalar("delete from identity.sessions where user_id = $1 returning token_hash")
            .bind(actor.id.as_uuid())
            .fetch_all(&mut *tx)
            .await
            .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    forget_sessions(&sessions);
    forget_user(actor.id);
    let mut answer = StatusCode::ACCEPTED.into_response();
    let gone = "; HttpOnly; Max-Age=0";
    set(&mut answer, "__Host-vc_session", "", gone);
    set(&mut answer, "vc_li", "", "; Max-Age=0");
    Ok(answer)
}

pub(super) fn finish_deletions(
    ctx: JobContext,
    _: Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(finish(ctx))
}

async fn finish(ctx: JobContext) -> Result<(), JobError> {
    let now = ctx.clock.now().as_offset();
    let before = now - 30 * DAY;
    let mut conn = ctx.db.acquire().await?;
    sqlx::query("delete from identity.sent_mails where sent_at <= $1")
        .bind(now - DAY)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    let due: Vec<uuid::Uuid> = sqlx::query_scalar(
        "select id from identity.users
         where deleted_at < $1 and email is not null order by deleted_at",
    )
    .bind(before)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    drop(conn);
    let mut result = Ok(());
    for id in due {
        if let Err(error) = remove(&ctx, UserId::from_uuid(id), before).await {
            result = Err(error.into());
        }
    }
    result
}

fn random_name() -> String {
    const SIGNS: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    random()[..8]
        .iter()
        .map(|b| char::from(SIGNS[usize::from(b & 31)]))
        .collect()
}

/// One account, all or nothing.
async fn remove(ctx: &JobContext, user: UserId, before: OffsetDateTime) -> Result<(), AppError> {
    let mut conn = ctx.db.acquire().await?;
    let mut tx = conn.begin().await.map_err(db_err)?;
    let changed = sqlx::query(
        "update identity.users set handle = $3, email = null, email_verified_at = null,
             display_name = '', bio = '', avatar_media_id = null, totp_secret_enc = null,
             totp_enabled_at = null, mfa_key_id = null, mfa_last_step = null,
             mfa_locked_at = null, mfa_failures = 0, password_version = password_version + 1
         where id = $1 and deleted_at < $2 and email is not null",
    )
    .bind(user.as_uuid())
    .bind(before)
    .bind(format!("deleted-{}", random_name()))
    .execute(&mut *tx)
    .await
    .map_err(db_err)?
    .rows_affected();
    if changed == 0 {
        return Ok(());
    }
    end_all(&mut tx, user, &[]).await?;
    for sql in [
        "delete from identity.credentials where user_id = $1",
        "delete from identity.recovery_codes where user_id = $1",
    ] {
        sqlx::query(sql)
            .bind(user.as_uuid())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
    }
    let event = UserDeletedV1 { user_id: user };
    emit(&mut tx, &ctx.registry, ctx.clock.as_ref(), &event)
        .await
        .map_err(AppError::internal)?;
    tx.commit().await.map_err(db_err)
}

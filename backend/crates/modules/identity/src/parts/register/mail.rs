//! Throwaway reference for the acceptance pack of ID-02 (never merged): the smallest code
//! that does what the pack asks for.
#![allow(clippy::pedantic)]

use std::pin::Pin;
use std::time::Duration;

use governance::api::{SettingKey, setting};
use kernel::UserId;
use platform::jobs::{JobContext, JobError};
use platform::ports::Mail;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::{Acquire, PgConnection};
use time::OffsetDateTime;

use crate::api::db_err;
use crate::id01::{encode, random};

const HOUR: Duration = Duration::from_secs(3_600);
const DAY: Duration = Duration::from_secs(86_400);
/// All mail jobs take turns while they look into the book.
const BOOK: i64 = 12_002;

struct Kind {
    subject: &'static str,
    text: &'static str,
    /// The page of the link, and how long the link works.
    link: Option<(&'static str, Duration)>,
}

fn kind_of(purpose: &str) -> Option<Kind> {
    let (subject, text, link) = match purpose {
        "verify_email" => (
            "Xác nhận địa chỉ email",
            "Mở liên kết này để xác nhận địa chỉ email của bạn. Liên kết có hiệu lực 48 giờ.",
            Some(("xac-minh-email", 48 * HOUR)),
        ),
        "reset_password" => (
            "Đặt lại mật khẩu",
            "Mở liên kết này để đặt mật khẩu mới. Liên kết có hiệu lực 30 phút.",
            Some(("dat-lai-mat-khau", HOUR / 2)),
        ),
        "password_changed" => (
            "Mật khẩu của bạn đã được đổi",
            "Nếu không phải bạn đổi, hãy đặt lại mật khẩu ngay.",
            None,
        ),
        "mfa_setup" => (
            "Đang bật xác thực hai lớp",
            "Nếu không phải bạn, hãy đặt lại mật khẩu ngay.",
            None,
        ),
        "mfa_disabled" => (
            "Đã tắt xác thực hai lớp",
            "Nếu không phải bạn, hãy đặt lại mật khẩu ngay.",
            None,
        ),
        "mfa_locked" => (
            "Bước nhập mã đã bị khóa",
            "Có mười mã sai liên tiếp. Đặt lại mật khẩu để mở lại.",
            None,
        ),
        _ => return None,
    };
    Some(Kind {
        subject,
        text,
        link,
    })
}

pub(super) fn email_send(
    ctx: JobContext,
    payload: Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(write(ctx, payload))
}

async fn write(ctx: JobContext, payload: Value) -> Result<(), JobError> {
    let wrong = || JobError::Permanent(anyhow::anyhow!("not a job of this kind"));
    let purpose = payload["purpose"].as_str().ok_or_else(wrong)?;
    let kind = kind_of(purpose).ok_or_else(wrong)?;
    let user: UserId = serde_json::from_value(payload["userId"].clone()).map_err(|_| wrong())?;
    let now = ctx.clock.now().as_offset();

    let mut conn = ctx.db.acquire().await?;
    let mut tx = conn.begin().await.map_err(db_err)?;
    sqlx::query("select pg_advisory_xact_lock($1)")
        .bind(BOOK)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    let Some(to) = address(&mut tx, user, purpose).await.map_err(db_err)? else {
        return Ok(());
    };
    let total: i64 = setting(&mut tx, SettingKey::LimitsMailsPerDay).await?;
    if !has_room(&mut tx, user, purpose, total, now)
        .await
        .map_err(db_err)?
    {
        return Ok(());
    }
    let place: i64 = sqlx::query_scalar(
        "insert into identity.sent_mails (user_id, purpose, sent_at)
         values ($1, $2, $3) returning id",
    )
    .bind(user.as_uuid())
    .bind(purpose)
    .bind(now)
    .fetch_one(&mut *tx)
    .await
    .map_err(db_err)?;
    let name: String = sqlx::query_scalar("select display_name from identity.users where id = $1")
        .bind(user.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
    let mut text = format!("Chào {name},\n\n{}", kind.text);
    if let Some((page, life)) = kind.link {
        let token = new_token(&mut tx, user, purpose, now + life)
            .await
            .map_err(db_err)?;
        text = format!("{text}\n\n{}{page}#{token}\n", ctx.ports.public_origin);
    }
    tx.commit().await.map_err(db_err)?;
    drop(conn);

    let subject = kind.subject.to_owned();
    let Err(error) = ctx.ports.mailer.send(Mail { to, subject, text }).await else {
        return Ok(());
    };
    let mut conn = ctx.db.acquire().await?;
    sqlx::query("delete from identity.sent_mails where id = $1")
        .bind(place)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    let again = error.is_repeatable();
    let cause = anyhow::anyhow!(error);
    Err(if again {
        JobError::Retry(cause)
    } else {
        JobError::Permanent(cause)
    })
}

/// Where to write to, if this account gets such a mail now.
async fn address(
    tx: &mut PgConnection,
    user: UserId,
    purpose: &str,
) -> Result<Option<String>, sqlx::Error> {
    let found: Option<Option<String>> = sqlx::query_scalar(
        "select email::text from identity.users where id = $1 and case $2
             when 'verify_email' then status = 'unverified' and deleted_at is null
             when 'reset_password' then status <> 'banned' and deleted_at is null
             else true end",
    )
    .bind(user.as_uuid())
    .bind(purpose)
    .fetch_optional(tx)
    .await?;
    Ok(found.flatten())
}

async fn has_room(
    tx: &mut PgConnection,
    user: UserId,
    purpose: &str,
    total: i64,
    now: OffsetDateTime,
) -> Result<bool, sqlx::Error> {
    let (hour, day, links, all): (i64, i64, i64, i64) = sqlx::query_as(
        "select count(*) filter (where user_id = $1 and purpose = $2 and sent_at > $3),
                count(*) filter (where user_id = $1 and purpose = $2),
                count(*) filter (where purpose in ('verify_email', 'reset_password')),
                count(*)
         from identity.sent_mails where sent_at > $4",
    )
    .bind(user.as_uuid())
    .bind(purpose)
    .bind(now - HOUR)
    .bind(now - DAY)
    .fetch_one(tx)
    .await?;
    let is_link = ["verify_email", "reset_password"].contains(&purpose);
    let own = hour < 3 && day < 10;
    Ok(own && all < total && (!is_link || links < total * 4 / 5))
}

/// The new token replaces the older ones of this kind.
async fn new_token(
    tx: &mut PgConnection,
    user: UserId,
    purpose: &str,
    end: OffsetDateTime,
) -> Result<String, sqlx::Error> {
    let token = random();
    sqlx::query(
        "insert into identity.email_tokens (token_hash, user_id, purpose, expires_at)
         values ($1, $2, $3, $4)",
    )
    .bind(Sha256::digest(token).to_vec())
    .bind(user.as_uuid())
    .bind(purpose)
    .bind(end)
    .execute(&mut *tx)
    .await?;
    Ok(encode(&token))
}

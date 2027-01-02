//! Reference for the MD-01 pack: how much one account may send in a day and have in all.
//! Never merged.
#![allow(clippy::pedantic)]

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};

use governance::api::{SettingKey, setting};
use kernel::{AppError, Timestamp, UserId};
use sqlx::PgConnection;

use crate::api::{db_err, refusal};

const DAY: i128 = 86_400 * 1_000_000_000;

/// What every picture counts for the day.
const PICTURE: i128 = 1_048_576;

/// When the day of each account is empty again, in nanoseconds.
static EMPTY_AT: LazyLock<Mutex<HashMap<UserId, i128>>> = LazyLock::new(Mutex::default);

/// Counts one picture for the day, or says how many seconds to wait.
pub fn take(user: UserId, limit: i64, now: Timestamp) -> Result<(), i64> {
    let now = now.as_offset().unix_timestamp_nanos();
    let mut all = EMPTY_AT.lock().unwrap_or_else(PoisonError::into_inner);
    let empty_at = all.get(&user).copied().unwrap_or(now).max(now);
    let after = empty_at + PICTURE * DAY / i128::from(limit);
    let wait = after - now - DAY;
    if wait > 0 {
        return Err(wait.unsigned_abs().div_ceil(1_000_000_000) as i64);
    }
    all.retain(|_, at| *at > now);
    all.insert(user, after);
    Ok(())
}

/// Is there room for these bytes among the stored pictures?
pub async fn room(conn: &mut PgConnection, bytes: i64) -> Result<(), AppError> {
    let limit: i64 = setting(conn, SettingKey::LimitsUploadTotalBytesMax).await?;
    let stored: i64 = sqlx::query_scalar(
        "select coalesce(sum(bytes), 0)::bigint from media.media
         where original_key is not null",
    )
    .fetch_one(conn)
    .await
    .map_err(db_err)?;
    if stored + bytes > limit {
        return Err(refusal(409, "media.quota_full"));
    }
    Ok(())
}

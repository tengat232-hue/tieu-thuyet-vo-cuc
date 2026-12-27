//! Reference for the MD-01 pack: bytes a day, for one account and for all. Never merged.
#![allow(clippy::pedantic)]

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};

use kernel::{Timestamp, UserId};

const DAY: i128 = 86_400 * 1_000_000_000;
const MB: i128 = 1_048_576;

/// When each counter is empty again, in nanoseconds; `None` is the one for all.
static EMPTY_AT: LazyLock<Mutex<HashMap<Option<UserId>, i128>>> = LazyLock::new(Mutex::default);

/// Counts these bytes, or says how many seconds to wait.
pub fn take(user: UserId, bytes: usize, now: Timestamp) -> Result<(), i128> {
    let now = now.as_offset().unix_timestamp_nanos();
    let mut all = EMPTY_AT.lock().unwrap_or_else(PoisonError::into_inner);
    let after = [(Some(user), 100 * MB), (None, 200 * MB)].map(|(who, limit)| {
        let empty_at = all.get(&who).copied().unwrap_or(now).max(now);
        (who, empty_at + bytes as i128 * DAY / limit)
    });
    let wait = after.iter().map(|(_, at)| at - now - DAY).max();
    if let Some(wait) = wait.filter(|w| *w > 0) {
        return Err(wait / 1_000_000_000 + 1);
    }
    all.retain(|_, at| *at > now);
    all.extend(after);
    Ok(())
}

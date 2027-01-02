//! The words that stand in titles, pen names and tags, kept in memory for 10 minutes.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use kernel::{AppError, Timestamp};
use sqlx::PgConnection;

use crate::api::db_err;

const SECONDS: i64 = 600;

type Known = Arc<HashSet<String>>;

static KNOWN: Mutex<Option<(Timestamp, Known)>> = Mutex::new(None);
/// Held by the search that reads the words anew; the others wait for it.
static READING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn at_hand(now: Timestamp) -> Option<Known> {
    let known = KNOWN.lock().unwrap();
    let (read_at, words) = known.as_ref()?;
    let age = now.as_offset() - read_at.as_offset();
    (age.whole_seconds() <= SECONDS).then(|| Arc::clone(words))
}

#[cfg(feature = "testing")]
pub(crate) fn forget() {
    *KNOWN.lock().unwrap() = None;
}

pub(super) async fn known(conn: &mut PgConnection, now: Timestamp) -> Result<Known, AppError> {
    if let Some(words) = at_hand(now) {
        return Ok(words);
    }
    let _reading = READING.lock().await;
    if let Some(words) = at_hand(now) {
        return Ok(words);
    }
    let words: Vec<String> = sqlx::query_scalar(
        "select word from ts_stat('select doc from catalog.story_search', 'abc')",
    )
    .fetch_all(conn)
    .await
    .map_err(db_err)?;
    let words: Known = Arc::new(words.into_iter().collect());
    *KNOWN.lock().unwrap() = Some((now, Arc::clone(&words)));
    Ok(words)
}

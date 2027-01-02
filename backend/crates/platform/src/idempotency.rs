//! One effect and one answer per request with an `Idempotency-Key` (PL-02,
//! ALGORITHMS-R1 section 4).

use futures::future::BoxFuture;
use kernel::{AppError, UserId};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::{Digest as _, Sha256};
use sqlx::{Connection, PgConnection};

use crate::db::{Db, with_tx};

const LONGEST_KEY: usize = 64;

fn refused(code: &'static str) -> AppError {
    AppError {
        status: 422,
        ..AppError::conflict(code)
    }
}

fn internal(error: impl Into<anyhow::Error>) -> AppError {
    AppError::internal(error.into())
}

fn is_valid(key: &str) -> bool {
    (1..=LONGEST_KEY).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Runs `run` in one transaction, as [`with_tx`] does. With a key, a repeat of the request
/// gets the stored answer of the first one and has no effect; a repeat that arrives while
/// the first one still runs waits for its end.
///
/// Only a success is stored. After an error, or when the request is given up, nothing of it
/// is left and the key is free, also for another body.
///
/// The key belongs to the user and not to the route: `body` must differ between routes, or
/// the caller must put the route into the bytes that it passes.
///
/// # Errors
/// - `request.idempotency_key_invalid` (422): not 1 to 64 characters of `[A-Za-z0-9_-]`;
/// - `request.idempotency_mismatch` (422): the key was used with another body;
/// - the error of `run`, or an internal one when the database fails.
pub async fn idempotent<T, F>(
    db: &Db,
    user: UserId,
    key: Option<&str>,
    body: &[u8],
    run: F,
) -> Result<T, AppError>
where
    T: Serialize + DeserializeOwned,
    F: for<'c> FnOnce(&'c mut PgConnection) -> BoxFuture<'c, Result<T, AppError>>,
{
    let Some(key) = key else {
        return with_tx(db, run).await;
    };
    if !is_valid(key) {
        return Err(refused("request.idempotency_key_invalid"));
    }
    // Not `with_tx`: its closure could not borrow `key` and `run`. When this future is
    // dropped before the commit, the transaction rolls back as well.
    let mut conn = db.acquire().await?;
    let mut tx = conn.begin().await.map_err(internal)?;
    match first_or_stored(&mut tx, user, key, body, run).await {
        Ok(answer) => {
            tx.commit().await.map_err(internal)?;
            Ok(answer)
        }
        Err(error) => {
            let _ = tx.rollback().await;
            Err(error)
        }
    }
}

async fn first_or_stored<T, F>(
    conn: &mut PgConnection,
    user: UserId,
    key: &str,
    body: &[u8],
    run: F,
) -> Result<T, AppError>
where
    T: Serialize + DeserializeOwned,
    F: for<'c> FnOnce(&'c mut PgConnection) -> BoxFuture<'c, Result<T, AppError>>,
{
    let request_hash = Sha256::digest(body).to_vec();
    // A twin waits here until the first request has committed or rolled back.
    let inserted = sqlx::query(
        "insert into platform.idempotency_keys (user_id, key, request_hash) values ($1, $2, $3)
         on conflict (user_id, key) do nothing",
    )
    .bind(user)
    .bind(key)
    .bind(&request_hash)
    .execute(&mut *conn)
    .await
    .map_err(internal)?;
    if inserted.rows_affected() == 1 {
        let answer = run(&mut *conn).await?;
        sqlx::query(
            "update platform.idempotency_keys set response_body = $3 where user_id = $1 and key = $2",
        )
        .bind(user)
        .bind(key)
        .bind(serde_json::to_string(&answer).map_err(internal)?)
        .execute(&mut *conn)
        .await
        .map_err(internal)?;
        return Ok(answer);
    }
    let (first_hash, answer): (Vec<u8>, String) = sqlx::query_as(
        "select request_hash, response_body from platform.idempotency_keys where user_id = $1 and key = $2",
    )
    .bind(user)
    .bind(key)
    .fetch_one(conn)
    .await
    .map_err(internal)?;
    if first_hash != request_hash {
        return Err(refused("request.idempotency_mismatch"));
    }
    serde_json::from_str(&answer).map_err(internal)
}

//! One effect per event (PL-02, ALGORITHMS-R1 section 4).

use kernel::AppError;
use sqlx::PgConnection;
use uuid::Uuid;

/// `true` when `handler` sees this event for the first time. Call it first in the handler's
/// transaction and do nothing when it says `false`.
///
/// The row is part of that transaction: after a rollback the next try is the first one
/// again, and a second call at the same time waits here until the first one has ended.
///
/// # Errors
/// An internal error when the database fails.
pub async fn once(
    conn: &mut PgConnection,
    handler: &'static str,
    event_id: Uuid,
) -> Result<bool, AppError> {
    let inserted = sqlx::query(
        "insert into platform.handled_events (handler, event_id) values ($1, $2)
         on conflict (handler, event_id) do nothing",
    )
    .bind(handler)
    .bind(event_id)
    .execute(conn)
    .await
    .map_err(|e| AppError::internal(e.into()))?;
    Ok(inserted.rows_affected() == 1)
}

//! What every write of a person begins with, and their first votes.

use kernel::{AppError, StoryId, UserId};
use sqlx::PgConnection;

use crate::api::db_err;

/// One lock for a person, until the end of the transaction. Every write
/// of a rating, a follow or a comment and the removal of the person take
/// it first, before they read or lock anything else.
///
/// # Errors
/// A database error.
pub(crate) async fn lock_person(conn: &mut PgConnection, user: UserId) -> Result<(), AppError> {
    sqlx::query(
        "select pg_advisory_xact_lock(hashtextextended('community.person:' || $1::text, 0))",
    )
    .bind(user.as_uuid())
    .execute(conn)
    .await
    .map_err(db_err)?;
    Ok(())
}

/// Whether this is the first vote of this kind of the person on the story.
///
/// # Errors
/// A database error.
pub(crate) async fn first_vote(
    conn: &mut PgConnection,
    user: UserId,
    story: StoryId,
    kind: &str,
) -> Result<bool, AppError> {
    let done = sqlx::query(
        "insert into community.first_votes (user_id, story_id, kind) values ($1, $2, $3) \
         on conflict do nothing",
    )
    .bind(user.as_uuid())
    .bind(story.as_uuid())
    .bind(kind)
    .execute(conn)
    .await
    .map_err(db_err)?;
    Ok(done.rows_affected() == 1)
}

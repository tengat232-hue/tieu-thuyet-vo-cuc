//! Removing a deleted user's library rows (CN-02), on the event of the
//! identity module. Steps of 1,000 rows, so one long shelf never holds a
//! long lock; a repeat changes nothing.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use anyhow::anyhow;
use identity::api::events::UserDeletedV1;
use kernel::{AppError, Event, UserId};
use platform::SubscriptionDef;
use platform::jobs::{JobContext, JobError, JobHandlerDef};
use serde::Deserialize;
use sqlx::PgConnection;

use crate::api::db_err;

const DELETE_USER: &str = "library.delete_user";

pub(crate) const JOBS: &[JobHandlerDef] = &[JobHandlerDef {
    kind: DELETE_USER,
    handler: delete_user,
    timeout: Duration::from_secs(60),
}];

pub(crate) const SUBSCRIPTIONS: &[SubscriptionDef] = &[SubscriptionDef {
    event_kind: UserDeletedV1::KIND,
    handler_kind: DELETE_USER,
}];

/// Every table of this module that holds a user's rows.
const TABLES: &[&str] = &[
    "library.bookmarks",
    "library.library_entries",
    "library.reading_progress",
    "library.story_reads",
];

fn delete_user(
    ctx: JobContext,
    payload: serde_json::Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async move {
        let event = UserDeletedV1::deserialize(&payload["data"])
            .map_err(|e| JobError::Permanent(anyhow!("unreadable event data: {e}")))?;
        let mut conn = ctx
            .db
            .pool()
            .acquire()
            .await
            .map_err(|e| JobError::Retry(anyhow!(e)))?;
        remove_user(&mut conn, event.user_id)
            .await
            .map_err(|e| JobError::Retry(anyhow!(e)))
    })
}

/// Remove every row of the user, 1,000 at a time per table.
pub(crate) async fn remove_user(conn: &mut PgConnection, user: UserId) -> Result<(), AppError> {
    for table in TABLES {
        loop {
            let deleted = sqlx::query(&format!(
                "delete from {table} where ctid in \
                 (select ctid from {table} where user_id = $1 limit 1000)"
            ))
            .bind(user.as_uuid())
            .execute(&mut *conn)
            .await
            .map_err(db_err)?
            .rows_affected();
            if deleted != 1000 {
                break;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel::StoryId;
    use platform::testing::TestDb;

    /// Criterion 8 of CN-02: after the deletion no row of the user is
    /// left, the rows of others stay, and a repeat changes nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn deletion_leaves_no_row_of_the_user() {
        let t = TestDb::new().await;
        let mut conn = t.db.pool().acquire().await.expect("a connection");
        let gone = UserId::new();
        let stays = UserId::new();
        for user in [gone, stays] {
            for _ in 0..3 {
                let story = StoryId::new().as_uuid();
                sqlx::query(
                    "insert into library.library_entries (user_id, story_id) values ($1, $2)",
                )
                .bind(user.as_uuid())
                .bind(story)
                .execute(&mut *conn)
                .await
                .expect("a shelf row");
                sqlx::query(
                    "insert into library.reading_progress (user_id, story_id, chapter_number) \
                     values ($1, $2, 1)",
                )
                .bind(user.as_uuid())
                .bind(story)
                .execute(&mut *conn)
                .await
                .expect("a progress row");
                sqlx::query("insert into library.story_reads (user_id, story_id) values ($1, $2)")
                    .bind(user.as_uuid())
                    .bind(story)
                    .execute(&mut *conn)
                    .await
                    .expect("a reads row");
                sqlx::query(
                    "insert into library.bookmarks (id, user_id, chapter_id) \
                     values ($1, $2, $3)",
                )
                .bind(uuid::Uuid::now_v7())
                .bind(user.as_uuid())
                .bind(story)
                .execute(&mut *conn)
                .await
                .expect("a bookmark row");
            }
        }
        // More than one step of bookmarks for the deleted user.
        sqlx::query(
            "insert into library.bookmarks (id, user_id, chapter_id) \
             select gen_random_uuid(), $1, gen_random_uuid() from generate_series(1, 1001)",
        )
        .bind(gone.as_uuid())
        .execute(&mut *conn)
        .await
        .expect("many bookmarks");

        remove_user(&mut conn, gone).await.expect("the deletion");
        remove_user(&mut conn, gone).await.expect("a repeat");

        for table in TABLES {
            let left: i64 =
                sqlx::query_scalar(&format!("select count(*) from {table} where user_id = $1"))
                    .bind(gone.as_uuid())
                    .fetch_one(&mut *conn)
                    .await
                    .expect("counting");
            assert_eq!(left, 0, "{table} still holds the deleted user");
            let kept: i64 =
                sqlx::query_scalar(&format!("select count(*) from {table} where user_id = $1"))
                    .bind(stays.as_uuid())
                    .fetch_one(&mut *conn)
                    .await
                    .expect("counting");
            assert_eq!(kept, 3, "{table} lost another user's rows");
        }
    }
}

//! Removing a deleted user's notices (CN-03), on the event of the
//! identity module, and what every job of this crate shares (NT-01).

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use anyhow::anyhow;
use identity::api::events::UserDeletedV1;
use kernel::{AppError, Event, UserId};
use platform::jobs::{JobContext, JobError, JobHandlerDef};
use platform::{SubscriptionDef, with_tx};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api::db_err;

const DELETE_USER: &str = "notify.delete_user";

/// One lock for the crate: `delete_user` takes it alone, everybody who
/// writes notices takes it together with the others.
const ALONE: &str = "select pg_advisory_xact_lock(hashtextextended('notify.delete_user', 0))";
const TOGETHER: &str =
    "select pg_advisory_xact_lock_shared(hashtextextended('notify.delete_user', 0))";

pub(crate) const JOBS: &[JobHandlerDef] = &[JobHandlerDef {
    kind: DELETE_USER,
    handler: delete_user,
    timeout: Duration::from_secs(60),
}];

pub(crate) const SUBSCRIPTIONS: &[SubscriptionDef] = &[SubscriptionDef {
    event_kind: UserDeletedV1::KIND,
    handler_kind: DELETE_USER,
}];

pub(crate) type Work = Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>>;

/// The payload of one of our own jobs, or the data of an event.
pub(crate) fn readable<T: DeserializeOwned>(value: &serde_json::Value) -> Result<T, JobError> {
    T::deserialize(value).map_err(|e| JobError::Permanent(anyhow!("unreadable job data: {e}")))
}

/// Id and data of an event.
pub(crate) fn event_of<T: DeserializeOwned>(
    payload: &serde_json::Value,
) -> Result<(Uuid, T), JobError> {
    Ok((readable(&payload["eventId"])?, readable(&payload["data"])?))
}

/// Those of these people who still have an account. From here to the end
/// of the transaction `delete_user` waits, so it also removes what this
/// transaction writes; whoever was deleted before is left out.
pub(crate) async fn still_there(
    conn: &mut PgConnection,
    users: &[UserId],
) -> Result<Vec<UserId>, AppError> {
    sqlx::query(TOGETHER)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    let found = identity::api::registered_at(conn, users).await?;
    Ok(found.into_iter().map(|(user, _)| user).collect())
}

fn delete_user(ctx: JobContext, payload: serde_json::Value) -> Work {
    Box::pin(async move {
        let event: UserDeletedV1 = readable(&payload["data"])?;
        with_tx(&ctx.db, |conn| {
            Box::pin(async move {
                sqlx::query(ALONE)
                    .execute(&mut *conn)
                    .await
                    .map_err(db_err)?;
                sqlx::query("delete from notify.notifications where user_id = $1")
                    .bind(event.user_id.as_uuid())
                    .execute(&mut *conn)
                    .await
                    .map_err(db_err)?;
                Ok(())
            })
        })
        .await
        .map_err(JobError::from)
    })
}

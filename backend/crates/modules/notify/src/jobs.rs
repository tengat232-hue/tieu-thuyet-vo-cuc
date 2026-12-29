//! Removing a deleted user's notices (CN-03), on the event of the
//! identity module. A repeat changes nothing.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use anyhow::anyhow;
use identity::api::events::UserDeletedV1;
use kernel::Event;
use platform::SubscriptionDef;
use platform::jobs::{JobContext, JobError, JobHandlerDef};
use serde::Deserialize;

use crate::api::db_err;

const DELETE_USER: &str = "notify.delete_user";

pub(crate) const JOBS: &[JobHandlerDef] = &[JobHandlerDef {
    kind: DELETE_USER,
    handler: delete_user,
    timeout: Duration::from_secs(60),
}];

pub(crate) const SUBSCRIPTIONS: &[SubscriptionDef] = &[SubscriptionDef {
    event_kind: UserDeletedV1::KIND,
    handler_kind: DELETE_USER,
}];

fn delete_user(
    ctx: JobContext,
    payload: serde_json::Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async move {
        let event = UserDeletedV1::deserialize(&payload["data"])
            .map_err(|e| JobError::Permanent(anyhow!("unreadable event data: {e}")))?;
        let mut conn = ctx
            .db
            .acquire()
            .await
            .map_err(|e| JobError::Retry(anyhow!(e)))?;
        sqlx::query("delete from notify.notifications where user_id = $1")
            .bind(event.user_id.as_uuid())
            .execute(&mut *conn)
            .await
            .map_err(db_err)
            .map_err(JobError::from)?;
        Ok(())
    })
}

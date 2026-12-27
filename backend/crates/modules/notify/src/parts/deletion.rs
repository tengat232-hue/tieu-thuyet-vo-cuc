//! A person leaves (reference).
#![allow(clippy::pedantic, clippy::nursery)]

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use identity::api::events::UserDeletedV1;
use kernel::{Event, UserId};
use platform::jobs::{JobContext, JobError, JobHandlerDef};
use platform::{ModuleDef, SubscriptionDef};
use serde_json::Value;

fn handler(
    ctx: JobContext,
    payload: Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async move {
        let user: UserId = serde_json::from_value(payload["data"]["userId"].clone())
            .map_err(|e| JobError::Permanent(e.into()))?;
        sqlx::query("delete from notify.notifications where user_id = $1")
            .bind(user)
            .execute(ctx.db.pool())
            .await
            .map(|_| ())
            .map_err(|e| JobError::Retry(e.into()))
    })
}

const JOBS: &[JobHandlerDef] = &[JobHandlerDef {
    kind: "notify.user_deleted",
    handler,
    timeout: Duration::from_secs(60),
}];

const SUBSCRIPTIONS: &[SubscriptionDef] = &[SubscriptionDef {
    event_kind: UserDeletedV1::KIND,
    handler_kind: "notify.user_deleted",
}];

pub const fn part() -> ModuleDef {
    ModuleDef {
        name: "notify",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: JOBS,
        subscriptions: SUBSCRIPTIONS,
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

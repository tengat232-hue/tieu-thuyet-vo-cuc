//! A person leaves (reference).

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use kernel::UserId;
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

pub const fn part() -> ModuleDef {
    ModuleDef {
        name: "notify",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: &[JobHandlerDef {
            kind: "notify.user_deleted",
            handler,
            timeout: Duration::from_secs(60),
        }],
        subscriptions: &[SubscriptionDef {
            event_kind: "identity.user_deleted.v1",
            handler_kind: "notify.user_deleted",
        }],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

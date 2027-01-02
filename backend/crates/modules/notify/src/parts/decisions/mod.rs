//! `decisions` part (NT-01): telling the author of a decision.

use std::time::Duration;

use axum::Router;
use kernel::{AppError, ChapterId, CommentId, Event, StoryId, UserId};
use moderation::api::events::{DecisionMadeV1, DecisionTarget};
use moderation::api::{DecisionAction, TargetRef};
use platform::jobs::{JobContext, JobError, JobHandlerDef};
use platform::once::once;
use platform::{AppState, ModuleDef, SubscriptionDef, with_tx};

use crate::jobs::{Work, event_of, still_there};
use crate::parts::fanout::{Notice, upsert};

const DECISION: &str = "notify.decision_made";

#[derive(utoipa::OpenApi)]
#[openapi(info(title = "notify", version = "0.1.0"))]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "notify",
        routes,
        openapi,
        jobs: &[JobHandlerDef {
            kind: DECISION,
            handler: decision_made,
            timeout: Duration::from_secs(60),
        }],
        subscriptions: &[SubscriptionDef {
            event_kind: DecisionMadeV1::KIND,
            handler_kind: DECISION,
        }],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

/// What the author reads. `None`: there is nothing to tell, because
/// nothing happened to the content or the account tells it itself.
pub(crate) const fn line(action: DecisionAction, target: DecisionTarget) -> Option<&'static str> {
    let [story, chapter, comment] = match action {
        DecisionAction::Approve => [
            "Truyện đã được duyệt",
            "Chương đã được duyệt",
            "Bình luận đã được duyệt",
        ],
        DecisionAction::Reject => [
            "Truyện chưa được duyệt",
            "Chương chưa được duyệt",
            "Bình luận chưa được duyệt",
        ],
        DecisionAction::Hide => ["Truyện đã bị ẩn", "Chương đã bị ẩn", "Bình luận đã bị ẩn"],
        DecisionAction::Restore => [
            "Truyện đã được hiện lại",
            "Chương đã được hiện lại",
            "Bình luận đã được hiện lại",
        ],
        DecisionAction::Takedown => [
            "Truyện đã bị gỡ vì bản quyền",
            "Chương đã bị gỡ vì bản quyền",
            "Bình luận đã bị gỡ vì bản quyền",
        ],
        DecisionAction::Dismiss => return None,
    };
    match target {
        DecisionTarget::Story => Some(story),
        DecisionTarget::Chapter => Some(chapter),
        DecisionTarget::Comment => Some(comment),
        DecisionTarget::User => None,
    }
}

fn decision_made(ctx: JobContext, payload: serde_json::Value) -> Work {
    Box::pin(async move {
        let (event_id, event) = event_of::<DecisionMadeV1>(&payload)?;
        let Some(user) = event.affected_user_id else {
            return Ok(());
        };
        if line(event.action, event.target_type).is_none() {
            return Ok(());
        }
        let target = match event.target_type {
            DecisionTarget::Story => TargetRef::Story(StoryId::from_uuid(event.target_id)),
            DecisionTarget::Chapter => TargetRef::Chapter(ChapterId::from_uuid(event.target_id)),
            DecisionTarget::Comment => TargetRef::Comment(CommentId::from_uuid(event.target_id)),
            DecisionTarget::User => TargetRef::User(UserId::from_uuid(event.target_id)),
        };
        let reason = match event.action {
            DecisionAction::Reject | DecisionAction::Hide | DecisionAction::Takedown => {
                event.reason_code
            }
            DecisionAction::Approve | DecisionAction::Restore | DecisionAction::Dismiss => None,
        };
        let notice = Notice::Decision {
            action: event.action,
            target,
            reason,
        };
        // A decision is the event, not the action: the same case may be
        // decided in the same way again, with another reason.
        let key = format!("decision:{}:{event_id}", event.case_id);
        with_tx(&ctx.db, |conn| {
            Box::pin(async move {
                let _ = once(conn, DECISION, event_id).await?;
                {
                    let _ = still_there(conn, &[user]).await?;
                    let readers = [user];
                    upsert(conn, &readers, &key, &notice).await?;
                    sqlx::query(
                        "update notify.notifications set payload = payload || $1 \
                         where group_key = $2",
                    )
                    .bind(&payload["data"])
                    .bind(&key)
                    .execute(&mut *conn)
                    .await
                    .map_err(crate::api::db_err)?;
                }
                Ok::<(), AppError>(())
            })
        })
        .await
        .map_err(JobError::from)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = PartTest::new(routes, openapi).await;
        t.no_routes("notify").await;
    }
}

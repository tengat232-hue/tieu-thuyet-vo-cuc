//! `fanout` part: telling the followers, declared only (CN-03); NT-01 builds it.

use axum::Router;
use platform::{AppState, ModuleDef};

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
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    /// CN-03 declared routes of this part answer 501 until NT-01 builds
    /// them; it replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = PartTest::new(routes, openapi).await;
        t.no_routes("notify").await;
    }
}

/// One notice to tell. Not for other modules: `testing` shows it to the
/// acceptance pack until NT-01 uses it inside this crate.
#[allow(dead_code)] // NT-01 builds the fan-out that calls this.
pub enum Notice {
    NewChapters {
        story: kernel::StoryId,
        first: u32,
        last: u32,
    },
    Decision {
        action: moderation::api::DecisionAction,
        target: moderation::api::TargetRef,
        reason: Option<moderation::api::ReasonCode>,
    },
    System {
        text: String,
    },
}

/// Tell these readers, combining with an unread notice under the same
/// key: smaller `first`, larger `last`, the same `id` and `created_at`.
/// One statement for the whole call, rows in the order of the user ids,
/// so two calls in another order do not deadlock; a reader named twice
/// is told once, and an empty list is no error.
///
/// # Errors
/// A database error.
#[allow(dead_code)] // NT-01 builds the fan-out that calls this.
pub async fn upsert(
    conn: &mut sqlx::PgConnection,
    users: &[kernel::UserId],
    key: &str,
    notice: &Notice,
) -> Result<(), kernel::AppError> {
    use moderation::api::TargetRef;

    let (kind, payload) = match notice {
        Notice::NewChapters { story, first, last } => (
            "new_chapters",
            serde_json::json!({"storyId": story, "first": first, "last": last}),
        ),
        Notice::Decision {
            action,
            target,
            reason,
        } => {
            let (target_type, target_id) = match target {
                TargetRef::Story(id) => ("story", id.as_uuid()),
                TargetRef::Chapter(id) => ("chapter", id.as_uuid()),
                TargetRef::Comment(id) => ("comment", id.as_uuid()),
                TargetRef::User(id) => ("user", id.as_uuid()),
            };
            (
                "decision",
                serde_json::json!({"action": action, "targetType": target_type,
                                   "targetId": target_id, "reason": reason}),
            )
        }
        Notice::System { text } => ("system", serde_json::json!({"text": text})),
    };
    let mut readers: Vec<uuid::Uuid> = users.iter().map(kernel::UserId::as_uuid).collect();
    readers.sort_unstable();
    readers.dedup();
    let ids: Vec<uuid::Uuid> = readers.iter().map(|_| uuid::Uuid::now_v7()).collect();
    sqlx::query(
        "insert into notify.notifications (id, user_id, kind, payload, group_key) \
         select id, user_id, $3, $4, $5 \
         from unnest($1::uuid[], $2::uuid[]) as told(id, user_id) \
         on conflict (user_id, group_key) where read_at is null do update \
         set payload = case \
             when excluded.kind = 'new_chapters' \
              and notify.notifications.kind = 'new_chapters' \
             then jsonb_build_object( \
                 'storyId', notify.notifications.payload -> 'storyId', \
                 'first', least((notify.notifications.payload ->> 'first')::bigint, \
                                (excluded.payload ->> 'first')::bigint), \
                 'last', greatest((notify.notifications.payload ->> 'last')::bigint, \
                                  (excluded.payload ->> 'last')::bigint)) \
             else notify.notifications.payload end",
    )
    .bind(&ids)
    .bind(&readers)
    .bind(kind)
    .bind(&payload)
    .bind(key)
    .execute(&mut *conn)
    .await
    .map_err(crate::api::db_err)?;
    Ok(())
}

//! One notice for many chapters (reference).
#![allow(clippy::pedantic, clippy::nursery)]
#![allow(dead_code)] // NT-01 uses it

use kernel::{AppError, StoryId, UserId};
use moderation::api::{DecisionAction, ReasonCode, TargetRef};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    NewChapters {
        story: StoryId,
        first: u32,
        last: u32,
    },
    Decision {
        action: DecisionAction,
        target: TargetRef,
        reason: Option<ReasonCode>,
    },
    System {
        text: String,
    },
}

/// Tells these readers; an unread notice under the same key grows instead.
pub async fn upsert(
    conn: &mut PgConnection,
    users: &[UserId],
    key: &str,
    notice: &Notice,
) -> Result<(), AppError> {
    let (kind, payload) = match notice {
        Notice::NewChapters { story, first, last } => (
            "new_chapters",
            json!({"storyId": story, "first": first, "last": last}),
        ),
        Notice::Decision {
            action,
            target,
            reason,
        } => {
            let (target_type, id) = target.parts();
            let payload = json!({"action": action, "targetType": target_type, "targetId": id,
                                 "reason": reason});
            ("decision", payload)
        }
        Notice::System { text } => ("system", json!({"text": text})),
    };
    let mut people: Vec<Uuid> = users.iter().map(UserId::as_uuid).collect();
    people.sort_unstable();
    people.dedup();
    let ids: Vec<Uuid> = people.iter().map(|_| Uuid::now_v7()).collect();
    sqlx::query(
        "insert into notify.notifications as n (id, user_id, kind, payload, group_key)
         select id, user_id, $3, $4::jsonb, $5
         from unnest($1::uuid[], $2::uuid[]) as u (id, user_id) order by user_id
         on conflict (user_id, group_key) where read_at is null do update
         set payload = case excluded.kind when 'new_chapters' then excluded.payload
             || jsonb_build_object(
                 'first', least((n.payload->>'first')::int, (excluded.payload->>'first')::int),
                 'last', greatest((n.payload->>'last')::int, (excluded.payload->>'last')::int))
             else excluded.payload end",
    )
    .bind(&ids)
    .bind(&people)
    .bind(kind)
    .bind(payload.to_string())
    .bind(key)
    .execute(conn)
    .await
    .map(|_| ())
    .map_err(|e| AppError::internal(e.into()))
}

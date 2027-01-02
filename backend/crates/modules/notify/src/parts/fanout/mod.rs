//! `fanout` part (NT-01): telling the followers about a new chapter, in
//! steps of a fixed size (ALGORITHMS-R1 section 15).

use std::collections::BTreeSet;
use std::time::Duration;

use axum::Router;
use catalog::api::events::ChapterPublishedV1;
use kernel::{AppError, Event, Timestamp, UserId};
use platform::jobs::{JobContext, JobError, JobHandlerDef, NewJob, enqueue};
use platform::once::once;
use platform::{AppState, ModuleDef, SubscriptionDef, with_tx};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::jobs::{Work, event_of, readable, still_there};

const PUBLISHED: &str = "notify.chapter_published";
const STEP: &str = "notify.new_chapter_batch";
/// Readers of one list in one step.
const PAGE: u32 = 1_000;
/// Between two steps, so that other jobs have room.
const PAUSE: Duration = Duration::from_secs(1);
/// As for events: a step that is given up leaves people out.
const ATTEMPTS: u16 = 8;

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
        jobs: &[
            JobHandlerDef {
                kind: PUBLISHED,
                handler: chapter_published,
                timeout: Duration::from_secs(60),
            },
            JobHandlerDef {
                kind: STEP,
                handler: tell_step,
                timeout: Duration::from_secs(60),
            },
        ],
        subscriptions: &[SubscriptionDef {
            event_kind: ChapterPublishedV1::KIND,
            handler_kind: PUBLISHED,
        }],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

/// One step of a run. `id` is new for every step, so that each has its
/// effect once, however often the job runs.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Step {
    id: Uuid,
    event: ChapterPublishedV1,
    after: Option<UserId>,
}

impl Step {
    async fn plan(self, conn: &mut PgConnection, at: Timestamp) -> Result<(), AppError> {
        let job = NewJob {
            kind: STEP,
            payload: serde_json::to_value(self).map_err(|e| AppError::internal(e.into()))?,
            run_at: Some(at),
            dedupe_key: None,
            max_attempts: ATTEMPTS,
        };
        enqueue(conn, job).await.map_err(AppError::internal)?;
        Ok(())
    }
}

fn chapter_published(ctx: JobContext, payload: serde_json::Value) -> Work {
    Box::pin(async move {
        let (event_id, event) = event_of::<ChapterPublishedV1>(&payload)?;
        let now = ctx.clock.now();
        with_tx(&ctx.db, |conn| {
            Box::pin(async move {
                if !once(conn, PUBLISHED, event_id).await? {
                    return Ok(());
                }
                let first = Step {
                    id: Uuid::now_v7(),
                    event,
                    after: None,
                };
                first.plan(conn, now).await
            })
        })
        .await
        .map_err(JobError::from)
    })
}

fn tell_step(ctx: JobContext, payload: serde_json::Value) -> Work {
    Box::pin(async move {
        let step: Step =
            readable(&payload).map_err(|_| JobError::Retry(anyhow::anyhow!("unreadable")))?;
        let now = ctx.clock.now();
        let next = with_tx(&ctx.db, |conn| Box::pin(tell(conn, step))).await?;
        if let Some(next) = next {
            let mut conn = ctx.db.acquire().await?;
            next.plan(&mut conn, now.add(PAUSE)).await?;
        }
        Ok(())
    })
}

async fn tell(conn: &mut PgConnection, step: Step) -> Result<Option<Step>, AppError> {
    let event = &step.event;
    let chapters = catalog::api::chapter_refs(conn, &[event.chapter_id]).await?;
    if step.after.is_none() && !chapters.iter().any(|chapter| chapter.visible) {
        return Ok(None);
    }
    let (story, author) = (event.story_id, event.author_id);
    let of_story = community::api::story_followers(conn, story, step.after, PAGE).await?;
    let of_author = community::api::author_followers(conn, author, step.after, PAGE).await?;
    let mut found = next_readers(&of_story, &of_author, PAGE as usize);
    found.readers.retain(|reader| *reader != author);
    let readers = still_there(conn, &found.readers).await?;
    let notice = Notice::NewChapters {
        story,
        first: event.number,
        last: event.number,
    };
    let key = format!("story:{story}");
    let ids: Vec<Uuid> = readers.iter().map(UserId::as_uuid).collect();
    sqlx::query(
        "update notify.notifications n set read_at = null \
         where user_id = any($1) and group_key = $2 and read_at is not null \
           and not exists (select 1 from notify.notifications o \
                           where o.user_id = n.user_id and o.group_key = $2 \
                             and (o.read_at is null or o.id > n.id))",
    )
    .bind(&ids)
    .bind(&key)
    .execute(&mut *conn)
    .await
    .map_err(crate::api::db_err)?;
    upsert(conn, &readers, &key, &notice).await?;
    Ok(found.next.map(|after| Step {
        id: Uuid::now_v7(),
        after: Some(after),
        ..step
    }))
}

/// Whom one step tells, and where the next one begins.
pub struct NextReaders {
    pub readers: Vec<UserId>,
    pub next: Option<UserId>,
}

/// Merge two sorted pages that were read after the same cursor. Only ids
/// up to the boundary count: behind it a full page may hide someone.
#[must_use]
pub fn next_readers(story: &[UserId], author: &[UserId], limit: usize) -> NextReaders {
    let end = |page: &[UserId]| {
        if page.len() >= limit {
            page.last().copied()
        } else {
            None
        }
    };
    let next = match (end(story), end(author)) {
        (Some(story), Some(author)) => Some(story.max(author)),
        (story, author) => story.or(author),
    };
    let readers: BTreeSet<UserId> = story
        .iter()
        .chain(author)
        .copied()
        .filter(|reader| next.is_none_or(|last| *reader <= last))
        .collect();
    NextReaders {
        readers: readers.into_iter().collect(),
        next,
    }
}

/// One notice to tell. Not for other modules: `testing` shows it to the
/// acceptance packs.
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

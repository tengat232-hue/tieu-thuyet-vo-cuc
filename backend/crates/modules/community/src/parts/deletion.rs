//! A person leaves (reference).
#![allow(clippy::pedantic, clippy::nursery)]

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use identity::api::events::UserDeletedV1;
use kernel::{AppError, ChapterId, Clock, CommentId, Event, StoryId, UserId};
use platform::jobs::{JobContext, JobError, JobHandlerDef};
use platform::{ModuleDef, Registry, SubscriptionDef};
use serde_json::Value;
use sqlx::PgConnection;
use uuid::Uuid;

use super::facades::db_err;
use crate::api::events::{CommentVisibilityV1, FollowTarget, FollowedV1, RatingChangedV1};

type Gone = (CommentId, StoryId, Option<ChapterId>, Option<String>);

/// Removes everything of this person and tells it to those who count.
pub async fn forget_user(
    conn: &mut PgConnection,
    registry: &Registry,
    clock: &dyn Clock,
    user: UserId,
) -> Result<(), AppError> {
    let ratings: Vec<(StoryId, i16)> = sqlx::query_as(
        "delete from community.ratings where user_id = $1 returning story_id, score",
    )
    .bind(user)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    for (story_id, score) in ratings {
        let event = RatingChangedV1 {
            story_id,
            user_id: user,
            old: u8::try_from(score).ok(),
            new: None,
            first: false,
        };
        send(conn, registry, clock, &event).await?;
    }

    for (target_type, sql) in [
        (
            FollowTarget::Story,
            "delete from community.story_follows where user_id = $1 returning story_id",
        ),
        (
            FollowTarget::Author,
            "delete from community.author_follows where user_id = $1 returning author_id",
        ),
    ] {
        let targets: Vec<Uuid> = sqlx::query_scalar(sql)
            .bind(user)
            .fetch_all(&mut *conn)
            .await
            .map_err(db_err)?;
        for target_id in targets {
            let event = FollowedV1 {
                target_type,
                target_id,
                user_id: user,
                followed: false,
                first: false,
            };
            send(conn, registry, clock, &event).await?;
        }
    }

    // Counted in the statement that changes the state (ALGORITHMS-R1 §7).
    let gone: Vec<Gone> = sqlx::query_as(
        "with mine as (
             select id, story_id, chapter_id, paragraph_id, parent_id, state
             from community.comments where user_id = $1 order by id for update
         ), changed as (
             update community.comments c
             set state = 'deleted', body = '', user_id = null, hidden_by = null
             from mine where c.id = mine.id returning c.id
         ), counted as (
             update community.comment_counts k set visible = k.visible - n.n
             from (select chapter_id, coalesce(paragraph_id, '') as paragraph_id,
                       count(*)::int as n
                   from mine where state = 'visible' and chapter_id is not null
                   group by 1, 2) n
             where k.chapter_id = n.chapter_id and k.paragraph_id = n.paragraph_id
             returning 1
         )
         select id, story_id, chapter_id, paragraph_id from mine
         where state = 'visible' order by id",
    )
    .bind(user)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let ids: Vec<Uuid> = gone.iter().map(|(id, ..)| id.as_uuid()).collect();
    for (sql, by_ids) in [
        (
            "update community.comments p set reply_count = p.reply_count - n.n
             from (select parent_id, count(*)::int as n from community.comments
                   where id = any($1) and parent_id is not null group by 1) n
             where p.id = n.parent_id",
            true,
        ),
        (
            "update community.comments set story_author_id = null where story_author_id = $1",
            false,
        ),
        (
            "delete from community.first_votes where user_id = $1",
            false,
        ),
        (
            "delete from community.author_follows where author_id = $1",
            false,
        ),
    ] {
        let query = sqlx::query(sql);
        let query = if by_ids {
            query.bind(&ids)
        } else {
            query.bind(user)
        };
        query.execute(&mut *conn).await.map_err(db_err)?;
    }
    for (comment_id, story_id, chapter_id, paragraph_id) in gone {
        let event = CommentVisibilityV1 {
            comment_id,
            story_id,
            chapter_id,
            paragraph_id,
            visible: false,
        };
        send(conn, registry, clock, &event).await?;
        send(conn, registry, clock, &event).await?;
    }
    Ok(())
}

async fn send<E: Event>(
    conn: &mut PgConnection,
    registry: &Registry,
    clock: &dyn Clock,
    event: &E,
) -> Result<(), AppError> {
    platform::emit(conn, registry, clock, event)
        .await
        .map(|_| ())
        .map_err(AppError::internal)
}

fn handler(
    ctx: JobContext,
    payload: Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async move {
        let user: UserId = serde_json::from_value(payload["data"]["userId"].clone())
            .map_err(|e| JobError::Permanent(e.into()))?;
        platform::with_tx(&ctx.db, |conn| {
            Box::pin(
                async move { forget_user(conn, &ctx.registry, ctx.clock.as_ref(), user).await },
            )
        })
        .await
        .map_err(|e| JobError::Retry(anyhow::anyhow!("{e}")))
    })
}

const JOBS: &[JobHandlerDef] = &[JobHandlerDef {
    kind: "community.user_deleted",
    handler,
    timeout: Duration::from_secs(60),
}];

const SUBSCRIPTIONS: &[SubscriptionDef] = &[SubscriptionDef {
    event_kind: UserDeletedV1::KIND,
    handler_kind: "community.user_deleted",
}];

pub const fn part() -> ModuleDef {
    ModuleDef {
        name: "community",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: JOBS,
        subscriptions: SUBSCRIPTIONS,
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

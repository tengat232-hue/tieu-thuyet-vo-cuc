//! Removing a deleted user from community (CN-03), on the event of the
//! identity module: texts and the link to the person go, the comments
//! stay as shells for their replies, ratings and follows are removed,
//! and the counting modules hear of each change once, in the same
//! transaction. A repeat changes and sends nothing.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use anyhow::anyhow;
use identity::api::events::UserDeletedV1;
use kernel::{AppError, Clock, Event, StoryId, UserId};
use platform::SubscriptionDef;
use platform::jobs::{JobContext, JobError, JobHandlerDef};
use platform::{Registry, with_tx};
use serde::Deserialize;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api::db_err;
use crate::api::events::{FollowTarget, FollowedV1, RatingChangedV1};
use crate::comments::{COLUMNS, Row, change};
use crate::person::lock_person;

const DELETE_USER: &str = "community.delete_user";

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
        let registry = ctx.registry;
        let clock = ctx.clock;
        with_tx(&ctx.db, |conn| {
            Box::pin(
                async move { forget_user(conn, &registry, clock.as_ref(), event.user_id).await },
            )
        })
        .await
        .map_err(JobError::from)
    })
}

/// Remove every trace of the user from this module and tell the counting
/// modules, in the caller's transaction.
///
/// # Errors
/// A database error.
pub async fn forget_user(
    conn: &mut PgConnection,
    registry: &Registry,
    clock: &dyn Clock,
    user: UserId,
) -> Result<(), AppError> {
    lock_person(conn, user).await?;
    // First comments before replies, each by id: the order of everybody.
    sqlx::query(
        "select id from community.comments \
         where user_id = $1 \
         order by parent_id is not null, id for update",
    )
    .bind(user.as_uuid())
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    // First comments before replies, each by id: the order of everybody.
    sqlx::query(
        "select id from community.comments \
         where user_id = $1 or story_author_id = $1 or id in \
               (select parent_id from community.comments where user_id = $1) \
         order by parent_id is not null, id for update",
    )
    .bind(user.as_uuid())
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    let visible: Vec<Row> = sqlx::query_as(&format!(
        "select {COLUMNS} from community.comments where user_id = $1 and state = 'visible'"
    ))
    .bind(user.as_uuid())
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let ratings: Vec<(Uuid, i16)> =
        sqlx::query_as("select story_id, score from community.ratings where user_id = $1")
            .bind(user.as_uuid())
            .fetch_all(&mut *conn)
            .await
            .map_err(db_err)?;
    let story_follows: Vec<Uuid> =
        sqlx::query_scalar("select story_id from community.story_follows where user_id = $1")
            .bind(user.as_uuid())
            .fetch_all(&mut *conn)
            .await
            .map_err(db_err)?;
    let author_follows: Vec<Uuid> =
        sqlx::query_scalar("select author_id from community.author_follows where user_id = $1")
            .bind(user.as_uuid())
            .fetch_all(&mut *conn)
            .await
            .map_err(db_err)?;

    // The texts and the link to the person go; the shell stays.
    sqlx::query(
        "update community.comments \
         set body = '', user_id = null, state = 'deleted', hidden_by = null \
         where user_id = $1",
    )
    .bind(user.as_uuid())
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    sqlx::query("update community.comments set story_author_id = null where story_author_id = $1")
        .bind(user.as_uuid())
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;

    change::visibility(conn, registry, clock, &visible, false).await?;

    for sql in [
        "delete from community.ratings where user_id = $1",
        "delete from community.story_follows where user_id = $1",
        "delete from community.author_follows where user_id = $1 or author_id = $1",
        "delete from community.first_votes where user_id = $1",
    ] {
        sqlx::query(sql)
            .bind(user.as_uuid())
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
    }

    tell(
        conn,
        registry,
        clock,
        user,
        &Facts {
            ratings: &ratings,
            story_follows: &story_follows,
            author_follows: &author_follows,
        },
    )
    .await
}

/// What the counting modules must hear about.
struct Facts<'a> {
    ratings: &'a [(Uuid, i16)],
    story_follows: &'a [Uuid],
    author_follows: &'a [Uuid],
}

/// Each fact once: a repeat finds nothing left to tell.
async fn tell(
    conn: &mut PgConnection,
    registry: &Registry,
    clock: &dyn Clock,
    user: UserId,
    facts: &Facts<'_>,
) -> Result<(), AppError> {
    let (ratings, story_follows, author_follows) =
        (facts.ratings, facts.story_follows, facts.author_follows);
    // Each fact once: a repeat finds nothing left to tell.
    for (story, score) in ratings {
        let event = RatingChangedV1 {
            story_id: StoryId::from_uuid(*story),
            user_id: user,
            old: u8::try_from(*score).ok(),
            new: None,
            first: false,
        };
        platform::emit(conn, registry, clock, &event)
            .await
            .map_err(AppError::internal)?;
    }
    for (target_type, targets) in [
        (FollowTarget::Story, story_follows),
        (FollowTarget::Author, author_follows),
    ] {
        for target in targets {
            let event = FollowedV1 {
                target_type,
                target_id: *target,
                user_id: user,
                followed: false,
                first: false,
            };
            platform::emit(conn, registry, clock, &event)
                .await
                .map_err(AppError::internal)?;
        }
    }
    Ok(())
}

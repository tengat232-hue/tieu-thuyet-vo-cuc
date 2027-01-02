//! `votes` part (CM-02): the events of community become counters, and a
//! nightly check compares both.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use anyhow::anyhow;
use axum::Router;
use catalog::api::StoryCounterDelta;
use community::api::events::{
    CommentCreatedV1, CommentVisibilityV1, FollowTarget, FollowedV1, RatingChangedV1,
};
use community::api::{StoryFacts, story_facts};
use kernel::{AppError, Event, StoryId, Timestamp, UserId, vietnam_day};
use platform::jobs::{JobContext, JobError, JobHandlerDef, ScheduleDef};
use platform::{AppState, ModuleDef, SubscriptionDef, with_tx};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use sqlx::PgConnection;
use uuid::Uuid;

const COUNT: &str = "stats.count_votes";
const CHECK: &str = "stats.check_counters";

fn db_err(e: sqlx::Error) -> AppError {
    AppError::internal(anyhow::Error::from(e))
}

/// Whose numbers change.
#[derive(Clone, Copy)]
enum Target {
    Story(StoryId),
    Author(UserId),
}

/// What one event changes: followers, comments, rating count, sum and
/// square sum; the hot votes and the daily numbers of follows, comments
/// and ratings.
#[derive(Clone, Copy)]
struct Change {
    target: Target,
    sums: [i64; 5],
    hot: [bool; 3],
    daily: [i32; 3],
}

const fn sign(up: bool) -> i64 {
    if up { 1 } else { -1 }
}

/// What a rating adds: (1, r, r²).
fn worth(score: Option<u8>) -> [i64; 3] {
    score.map_or([0; 3], |score| {
        let score = i64::from(score);
        [1, score, score * score]
    })
}

fn followed(event: &FollowedV1) -> Change {
    let target = match event.target_type {
        FollowTarget::Story => Target::Story(StoryId::from_uuid(event.target_id)),
        FollowTarget::Author => Target::Author(UserId::from_uuid(event.target_id)),
    };
    Change {
        target,
        sums: [sign(event.followed), 0, 0, 0, 0],
        hot: [event.first, false, false],
        daily: [i32::from(event.first), 0, 0],
    }
}

fn rated(event: &RatingChangedV1) -> Change {
    let (old, new) = (worth(event.old), worth(event.new));
    Change {
        target: Target::Story(event.story_id),
        sums: [0, 0, new[0] - old[0], new[1] - old[1], new[2] - old[2]],
        hot: [false, false, event.first],
        daily: [0, 0, i32::from(event.first)],
    }
}

fn commented(event: &CommentCreatedV1) -> Change {
    Change {
        target: Target::Story(event.story_id),
        sums: [0, 1, 0, 0, 0],
        hot: [false, event.first, false],
        daily: [0, 1, 0],
    }
}

fn shown(event: &CommentVisibilityV1) -> Change {
    Change {
        target: Target::Story(event.story_id),
        sums: [0, sign(event.visible), 0, 0, 0],
        hot: [false; 3],
        daily: [0; 3],
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Envelope {
    event: String,
    event_id: Uuid,
    occurred_at: Timestamp,
    data: Value,
}

fn read<E: DeserializeOwned>(data: Value) -> anyhow::Result<E> {
    Ok(serde_json::from_value(data)?)
}

fn change_of(event: &str, data: Value) -> anyhow::Result<Change> {
    match event {
        FollowedV1::KIND => Ok(followed(&read(data)?)),
        RatingChangedV1::KIND => Ok(rated(&read(data)?)),
        CommentCreatedV1::KIND => Ok(commented(&read(data)?)),
        CommentVisibilityV1::KIND => Ok(shown(&read(data)?)),
        other => Err(anyhow!("nobody counts {other}")),
    }
}

/// Adds to the plain sums and returns how the cut ones change. The row
/// lock orders the events of one target.
async fn add(conn: &mut PgConnection, change: &Change) -> Result<[i64; 5], AppError> {
    let (kind, id) = match change.target {
        Target::Story(story) => ("story", story.as_uuid()),
        Target::Author(author) => ("author", author.as_uuid()),
    };
    let [followers, comments, count, sum, squares] = change.sums;
    let (before, after): (Vec<i64>, Vec<i64>) = sqlx::query_as(
        "insert into stats.vote_sums as v \
             (target_type, target_id, followers, comments, rating_count, rating_sum, \
              rating_sq_sum) \
         values ($1, $2, $3, $4, $5, $6, $7) \
         on conflict (target_type, target_id) do update set \
             followers = v.followers + excluded.followers, \
             comments = v.comments + excluded.comments, \
             rating_count = v.rating_count + excluded.rating_count, \
             rating_sum = v.rating_sum + excluded.rating_sum, \
             rating_sq_sum = v.rating_sq_sum + excluded.rating_sq_sum \
         returning \
             array[coalesce(old.followers, 0), coalesce(old.comments, 0), \
                   coalesce(old.rating_count, 0), coalesce(old.rating_sum, 0), \
                   coalesce(old.rating_sq_sum, 0)], \
             array[new.followers, new.comments, new.rating_count, new.rating_sum, \
                   new.rating_sq_sum]",
    )
    .bind(kind)
    .bind(id)
    .bind(followers)
    .bind(comments)
    .bind(count)
    .bind(sum)
    .bind(squares)
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    let mut cut = [0; 5];
    for (i, change) in cut.iter_mut().enumerate() {
        *change = after[i].max(0) - before[i].max(0);
    }
    Ok(cut)
}

async fn count_story(
    conn: &mut PgConnection,
    story: StoryId,
    (at, now): (Timestamp, Timestamp),
    change: &Change,
    sums: [i64; 5],
) -> Result<(), AppError> {
    let weight = |vote: bool| if vote { 1.0 } else { 0.0 };
    let delta = StoryCounterDelta {
        follower_count: sums[0],
        comment_count: sums[1],
        rating_count: sums[2],
        rating_sum: sums[3],
        rating_sq_sum: sums[4],
        hot_follows: weight(change.hot[0]),
        hot_comments: weight(change.hot[1]),
        hot_ratings: weight(change.hot[2]),
        ..StoryCounterDelta::new(story, at)
    };
    catalog::api::apply_counter_deltas(conn, &[delta]).await?;
    let [follows, comments, ratings] = change.daily;
    sqlx::query(
        "insert into stats.story_stats_daily as d \
             (story_id, day, new_follows, new_comments, new_ratings) \
         values ($1, $2, $3, $4, $5) \
         on conflict (story_id, day) do update set \
             new_follows = d.new_follows + excluded.new_follows, \
             new_comments = d.new_comments + excluded.new_comments, \
             new_ratings = d.new_ratings + excluded.new_ratings",
    )
    .bind(story.as_uuid())
    .bind(vietnam_day(now))
    .bind(follows)
    .bind(comments)
    .bind(ratings)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(())
}

async fn count(
    conn: &mut PgConnection,
    event_id: Uuid,
    at: (Timestamp, Timestamp),
    change: &Change,
) -> Result<(), AppError> {
    let _ = event_id;
    let sums = add(conn, change).await?;
    match change.target {
        Target::Story(story) => count_story(conn, story, at, change, sums).await,
        Target::Author(author) => {
            let followers = i32::try_from(sums[0]).map_err(|e| AppError::internal(e.into()))?;
            catalog::api::change_author_followers(conn, &[(author, followers)]).await
        }
    }
}

fn count_votes(
    ctx: JobContext,
    payload: Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async move {
        let envelope: Envelope = read(payload).map_err(JobError::Permanent)?;
        let (event_id, at) = (envelope.event_id, envelope.occurred_at);
        let change = change_of(&envelope.event, envelope.data).map_err(JobError::Permanent)?;
        let new = with_tx(&ctx.db, |conn| {
            Box::pin(async move { platform::once::once(conn, COUNT, event_id).await })
        })
        .await
        .map_err(JobError::from)?;
        if !new {
            return Ok(());
        }
        let now = ctx.clock.now();
        with_tx(&ctx.db, |conn| {
            Box::pin(async move { count(conn, event_id, (at, now), &change).await })
        })
        .await
        .map_err(JobError::from)
    })
}

/// One hundredth of the visible stories each day; a difference is logged
/// and nothing is repaired.
async fn compare(conn: &mut PgConnection, now: Timestamp) -> Result<(), AppError> {
    let turn = i128::from(vietnam_day(now).to_julian_day()).rem_euclid(100);
    let mut inputs = catalog::api::hot_inputs(conn).await?;
    inputs.retain(|_| turn < 100);
    for input in &inputs {
        let touch = StoryCounterDelta::new(input.story_id, now);
        catalog::api::apply_counter_deltas(conn, &[touch]).await?;
    }
    for chunk in inputs.chunks(1_000) {
        let ids: Vec<StoryId> = chunk.iter().map(|input| input.story_id).collect();
        let facts: Vec<StoryFacts> = story_facts(conn, &ids).await?;
        for (input, fact) in chunk.iter().zip(facts) {
            for (counter, stored, counted) in [
                ("follower_count", input.follower_count, fact.followers),
                ("comment_count", input.comment_count, fact.comments),
                ("rating_count", input.rating_count, fact.rating_count),
                ("rating_sum", input.rating_sum, fact.rating_sum),
            ] {
                if stored != counted {
                    let story = input.story_id;
                    tracing::warn!(%story, counter, stored, counted, "a counter is not the count");
                }
            }
        }
    }
    Ok(())
}

fn check_counters(
    ctx: JobContext,
    _payload: Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async move {
        let mut conn = ctx.db.acquire().await?;
        compare(&mut conn, ctx.clock.now()).await?;
        Ok(())
    })
}

const JOBS: &[JobHandlerDef] = &[
    JobHandlerDef {
        kind: COUNT,
        handler: count_votes,
        timeout: Duration::from_secs(60),
    },
    JobHandlerDef {
        kind: CHECK,
        handler: check_counters,
        timeout: Duration::from_secs(300),
    },
];

const fn counted(event_kind: &'static str) -> SubscriptionDef {
    SubscriptionDef {
        event_kind,
        handler_kind: COUNT,
    }
}

const SUBSCRIPTIONS: &[SubscriptionDef] = &[
    counted(CommentCreatedV1::KIND),
    counted(CommentVisibilityV1::KIND),
    counted(FollowedV1::KIND),
    counted(RatingChangedV1::KIND),
];

/// 03:30 in Vietnam.
const SCHEDULES: &[ScheduleDef] = &[ScheduleDef {
    kind: CHECK,
    every: None,
    cron_utc: Some("30 20 * * *"),
}];

#[derive(utoipa::OpenApi)]
#[openapi(info(title = "stats", version = "0.1.0"))]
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
        name: "stats",
        routes,
        openapi,
        jobs: JOBS,
        subscriptions: SUBSCRIPTIONS,
        schedules: SCHEDULES,
        error_codes: &[],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    /// CN-03 declared routes of this part answer 501 until ST-01 builds
    /// them; it replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = PartTest::new(routes, openapi).await;
        t.no_routes("stats").await;
    }
}

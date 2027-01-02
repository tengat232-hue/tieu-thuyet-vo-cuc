//! `ratings` part (CM-02): one rating of a reader for a story.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, put};
use kernel::{AppError, Capability, Clock, StoryId, UserId, vietnam_day};
use platform::access::Cap;
use platform::http::error_response;
use platform::{AppState, ModuleDef, Registry, with_tx};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api::db_err;
use crate::api::dto::RatingRequest;
use crate::api::events::RatingChangedV1;
use crate::person::{first_vote, lock_person};

const DAILY_LIMIT: i64 = 20;
const MAX_SCORE: u32 = 5;
type Rater = Cap<{ Capability::RatingCreate as u8 }>;

fn bad_score(reason: &'static str) -> AppError {
    AppError::invalid(
        "rating.invalid",
        BTreeMap::from([("score".to_owned(), reason)]),
    )
}

/// 1 to 5, or why not.
fn score_of(body: &[u8]) -> Result<i16, AppError> {
    let Ok(request) = serde_json::from_slice::<RatingRequest>(body) else {
        return Err(bad_score("invalid"));
    };
    match request.score {
        0 => Err(bad_score("too_small")),
        1..=MAX_SCORE => i16::try_from(request.score).map_err(|_| bad_score("too_large")),
        _ => Err(bad_score("too_large")),
    }
}

async fn tell(
    conn: &mut PgConnection,
    registry: &Registry,
    clock: &dyn Clock,
    event: &RatingChangedV1,
) -> Result<(), AppError> {
    platform::emit(conn, registry, clock, event)
        .await
        .map_err(AppError::internal)?;
    Ok(())
}

async fn rate(
    conn: &mut PgConnection,
    registry: &Registry,
    clock: &dyn Clock,
    user: UserId,
    story: StoryId,
    score: i16,
) -> Result<(), AppError> {
    let before: Option<i16> = sqlx::query_scalar(
        "select score from community.ratings where story_id = $1 and user_id = $2",
    )
    .bind(story.as_uuid())
    .bind(user.as_uuid())
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;
    lock_person(conn, user).await?;
    let found = catalog::api::story_refs(conn, &[story]).await?;
    let Some(found) = found.into_iter().find(|found| found.visible) else {
        return Err(catalog::api::story_not_found());
    };
    if found.author_id == user {
        return Err(AppError::forbidden("rating.own_story"));
    }
    let now = clock.now();
    let midnight = vietnam_day(now).midnight().assume_utc() - Duration::from_hours(7);
    let (rated, today): (bool, i64) = sqlx::query_as(
        "select exists(select 1 from community.ratings where story_id = $1 and user_id = $2), \
                (select count(*) from community.ratings \
                  where user_id = $2 and created_at >= $3)",
    )
    .bind(story.as_uuid())
    .bind(user.as_uuid())
    .bind(midnight)
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    if !rated && today > DAILY_LIMIT {
        return Err(AppError {
            status: 429,
            ..AppError::forbidden("rating.daily_limit")
        });
    }
    let changed: Option<(Option<i16>, i16)> = sqlx::query_as(
        "insert into community.ratings as r (story_id, user_id, score, created_at, updated_at) \
         values ($1, $2, $3, $4, $4) \
         on conflict (story_id, user_id) do update \
         set score = excluded.score, updated_at = excluded.updated_at \
         where r.score <> excluded.score \
         returning old.score, new.score",
    )
    .bind(story.as_uuid())
    .bind(user.as_uuid())
    .bind(score)
    .bind(now.as_offset())
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;
    let Some((_, new)) = changed else {
        return Ok(());
    };
    let old = before;
    first_vote(conn, user, story, "rating").await?;
    let first = old.is_none();
    let event = RatingChangedV1 {
        story_id: story,
        user_id: user,
        old: old.and_then(|score| u8::try_from(score).ok()),
        new: u8::try_from(new).ok(),
        first,
    };
    tell(conn, registry, clock, &event).await
}

async fn unrate(
    conn: &mut PgConnection,
    registry: &Registry,
    clock: &dyn Clock,
    user: UserId,
    story: StoryId,
) -> Result<(), AppError> {
    lock_person(conn, user).await?;
    let gone: Option<i16> = sqlx::query_scalar(
        "delete from community.ratings where story_id = $1 and user_id = $2 returning score",
    )
    .bind(story.as_uuid())
    .bind(user.as_uuid())
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;
    let Some(old) = gone else {
        return Ok(());
    };
    let event = RatingChangedV1 {
        story_id: story,
        user_id: user,
        old: u8::try_from(old).ok(),
        new: None,
        first: false,
    };
    tell(conn, registry, clock, &event).await
}

#[utoipa::path(
    put,
    path = "/api/v1/stories/{id}/rating",
    params(("id" = Uuid, Path, description = "id")),
    request_body = RatingRequest,
    responses((status = 204, description = "Saved"))
)]
pub async fn put_rating(
    State(state): State<AppState>,
    Cap(actor): Rater,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let work = async {
        let score = score_of(&body)?;
        let Ok(story) = id.parse::<Uuid>() else {
            return Err(catalog::api::story_not_found());
        };
        let (registry, clock) = (Arc::clone(&state.registry), Arc::clone(&state.clock));
        with_tx(&state.db, |conn| {
            Box::pin(async move {
                let story = StoryId::from_uuid(story);
                rate(conn, &registry, clock.as_ref(), actor.id, story, score).await
            })
        })
        .await
    };
    match work.await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => error_response(&error, &actor.ctx.request_id),
    }
}

#[utoipa::path(
    delete,
    path = "/api/v1/stories/{id}/rating",
    params(("id" = Uuid, Path, description = "id")),
    responses((status = 204, description = "Removed"))
)]
pub async fn delete_rating(
    State(state): State<AppState>,
    Cap(actor): Rater,
    Path(id): Path<String>,
) -> Response {
    let Ok(story) = id.parse::<Uuid>() else {
        return StatusCode::NO_CONTENT.into_response();
    };
    let (registry, clock) = (Arc::clone(&state.registry), Arc::clone(&state.clock));
    let done = with_tx(&state.db, |conn| {
        Box::pin(async move {
            let story = StoryId::from_uuid(story);
            unrate(conn, &registry, clock.as_ref(), actor.id, story).await
        })
    })
    .await;
    match done {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => error_response(&error, &actor.ctx.request_id),
    }
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(put_rating, delete_rating), components(schemas(RatingRequest)))]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/stories/{id}/rating", put(put_rating))
        .route("/stories/{id}/rating", delete(delete_rating))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "community",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &["rating.invalid", "rating.own_story", "rating.daily_limit"],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn document_names_its_routes() {
        let t = PartTest::new(routes, openapi).await;
        t.documented("PUT", "/api/v1/stories/{id}/rating");
        t.documented("DELETE", "/api/v1/stories/{id}/rating");
    }
}

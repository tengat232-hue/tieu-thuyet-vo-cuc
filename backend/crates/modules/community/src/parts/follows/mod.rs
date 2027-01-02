//! `follows` part (CM-02): who follows which story and author.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, put};
use axum::{Json, Router};
use kernel::{AppError, Clock, StoryId, UserId};
use platform::access::{Session, SessionActor};
use platform::http::error_response;
use platform::{AppState, ModuleDef, Registry, with_tx};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api::db_err;
use crate::api::dto::FollowStateDto;
use crate::api::events::{FollowTarget, FollowedV1};
use crate::person::{first_vote, lock_person};

/// Stories and authors together.
const LIMIT: i64 = 5_000;

fn author_not_found() -> AppError {
    AppError::not_found("follow.author_not_found")
}

fn not_found(target_type: FollowTarget) -> AppError {
    match target_type {
        FollowTarget::Story => catalog::api::story_not_found(),
        FollowTarget::Author => author_not_found(),
    }
}

/// The target is there, and the reader may follow it.
async fn check_target(
    conn: &mut PgConnection,
    user: UserId,
    target_type: FollowTarget,
    target: Uuid,
) -> Result<(), AppError> {
    let found = match target_type {
        FollowTarget::Story => {
            let ids = [StoryId::from_uuid(target)];
            let refs = catalog::api::story_refs(conn, &ids).await?;
            refs.iter().any(|story| story.visible)
        }
        FollowTarget::Author => {
            let ids = [UserId::from_uuid(target)];
            let refs = catalog::api::author_refs(conn, &ids).await?;
            !refs.is_empty()
        }
    };
    if !found {
        return Err(not_found(target_type));
    }
    if target_type == FollowTarget::Author && target == user.as_uuid() {
        return Err(AppError::forbidden("follow.self"));
    }
    Ok(())
}

async fn start(
    conn: &mut PgConnection,
    registry: &Registry,
    clock: &dyn Clock,
    user: UserId,
    (target_type, target): (FollowTarget, Uuid),
) -> Result<(), AppError> {
    lock_person(conn, user).await?;
    check_target(conn, user, target_type, target).await?;
    let (follows, others): (bool, i64) = sqlx::query_as(
        "select exists(select 1 from community.story_follows \
                        where user_id = $1 and story_id = $2) \
                or exists(select 1 from community.author_follows \
                           where user_id = $1 and author_id = $2), \
                (select count(*) from community.story_follows where user_id = $1) \
                + (select count(*) from community.author_follows where user_id = $1)",
    )
    .bind(user.as_uuid())
    .bind(target)
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    if !follows && others >= LIMIT {
        return Err(AppError::conflict("follow.limit"));
    }
    let now = clock.now().as_offset();
    let sql = match target_type {
        FollowTarget::Story => {
            "insert into community.story_follows (user_id, story_id, created_at) \
             values ($1, $2, $3) on conflict do nothing"
        }
        FollowTarget::Author => {
            "insert into community.author_follows (user_id, author_id, created_at) \
             values ($1, $2, $3) on conflict do nothing"
        }
    };
    let done = sqlx::query(sql)
        .bind(user.as_uuid())
        .bind(target)
        .bind(now)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    if done.rows_affected() == 0 {
        return Ok(());
    }
    let first = target_type == FollowTarget::Story
        && first_vote(conn, user, StoryId::from_uuid(target), "follow").await?;
    let event = FollowedV1 {
        target_type,
        target_id: target,
        user_id: user,
        followed: true,
        first,
    };
    platform::emit(conn, registry, clock, &event)
        .await
        .map_err(AppError::internal)?;
    Ok(())
}

async fn stop(
    conn: &mut PgConnection,
    registry: &Registry,
    clock: &dyn Clock,
    user: UserId,
    (target_type, target): (FollowTarget, Uuid),
) -> Result<(), AppError> {
    lock_person(conn, user).await?;
    let sql = match target_type {
        FollowTarget::Story => {
            "delete from community.story_follows where user_id = $1 and story_id = $2"
        }
        FollowTarget::Author => {
            "delete from community.author_follows where user_id = $1 and author_id = $2"
        }
    };
    let done = sqlx::query(sql)
        .bind(user.as_uuid())
        .bind(target)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    if done.rows_affected() == 0 {
        return Ok(());
    }
    let event = FollowedV1 {
        target_type,
        target_id: target,
        user_id: user,
        followed: false,
        first: false,
    };
    platform::emit(conn, registry, clock, &event)
        .await
        .map_err(AppError::internal)?;
    Ok(())
}

fn answer(done: Result<(), AppError>, actor: &SessionActor) -> Response {
    match done {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => error_response(&error, &actor.ctx.request_id),
    }
}

async fn follow(
    state: &AppState,
    actor: &SessionActor,
    target_type: FollowTarget,
    id: &str,
) -> Response {
    let Ok(target) = id.parse::<Uuid>() else {
        return answer(Err(not_found(target_type)), actor);
    };
    let (registry, clock) = (Arc::clone(&state.registry), Arc::clone(&state.clock));
    let (user, what) = (actor.id, (target_type, target));
    let done = with_tx(&state.db, |conn| {
        Box::pin(async move { start(conn, &registry, clock.as_ref(), user, what).await })
    })
    .await;
    answer(done, actor)
}

async fn unfollow(
    state: &AppState,
    actor: &SessionActor,
    target_type: FollowTarget,
    id: &str,
) -> Response {
    let Ok(target) = id.parse::<Uuid>() else {
        return answer(Ok(()), actor);
    };
    let (registry, clock) = (Arc::clone(&state.registry), Arc::clone(&state.clock));
    let (user, what) = (actor.id, (target_type, target));
    let done = with_tx(&state.db, |conn| {
        Box::pin(async move { stop(conn, &registry, clock.as_ref(), user, what).await })
    })
    .await;
    answer(done, actor)
}

async fn follows_author(state: &AppState, user: UserId, id: &str) -> Result<bool, AppError> {
    let Ok(author) = id.parse::<Uuid>() else {
        return Ok(false);
    };
    let mut conn = state.db.acquire().await?;
    sqlx::query_scalar(
        "select exists(select 1 from community.author_follows \
                        where user_id = $1 and author_id = $2)",
    )
    .bind(user.as_uuid())
    .bind(author)
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)
}

#[utoipa::path(
    put,
    path = "/api/v1/stories/{id}/follow",
    params(("id" = Uuid, Path, description = "id")),
    responses((status = 204, description = "Following"))
)]
pub async fn put_story_follow(
    State(state): State<AppState>,
    Session(actor): Session,
    Path(id): Path<String>,
) -> Response {
    follow(&state, &actor, FollowTarget::Story, &id).await
}

#[utoipa::path(
    delete,
    path = "/api/v1/stories/{id}/follow",
    params(("id" = Uuid, Path, description = "id")),
    responses((status = 204, description = "Not following"))
)]
pub async fn delete_story_follow(
    State(state): State<AppState>,
    Session(actor): Session,
    Path(id): Path<String>,
) -> Response {
    unfollow(&state, &actor, FollowTarget::Story, &id).await
}

#[utoipa::path(
    put,
    path = "/api/v1/authors/{id}/follow",
    params(("id" = Uuid, Path, description = "id")),
    responses((status = 204, description = "Following"))
)]
pub async fn put_author_follow(
    State(state): State<AppState>,
    Session(actor): Session,
    Path(id): Path<String>,
) -> Response {
    follow(&state, &actor, FollowTarget::Author, &id).await
}

#[utoipa::path(
    delete,
    path = "/api/v1/authors/{id}/follow",
    params(("id" = Uuid, Path, description = "id")),
    responses((status = 204, description = "Not following"))
)]
pub async fn delete_author_follow(
    State(state): State<AppState>,
    Session(actor): Session,
    Path(id): Path<String>,
) -> Response {
    unfollow(&state, &actor, FollowTarget::Author, &id).await
}

#[utoipa::path(
    get,
    path = "/api/v1/authors/{id}/follow",
    params(("id" = Uuid, Path, description = "id")),
    responses((status = 200, description = "Whether the reader follows", body = FollowStateDto))
)]
pub async fn author_follow_state(
    State(state): State<AppState>,
    Session(actor): Session,
    Path(id): Path<String>,
) -> Response {
    match follows_author(&state, actor.id, &id).await {
        Ok(following) => Json(FollowStateDto { following }).into_response(),
        Err(error) => error_response(&error, &actor.ctx.request_id),
    }
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        put_story_follow,
        delete_story_follow,
        put_author_follow,
        delete_author_follow,
        author_follow_state
    ),
    components(schemas(FollowStateDto))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/stories/{id}/follow", put(put_story_follow))
        .route("/stories/{id}/follow", delete(delete_story_follow))
        .route("/authors/{id}/follow", put(put_author_follow))
        .route("/authors/{id}/follow", delete(delete_author_follow))
        .route("/authors/{id}/follow", get(author_follow_state))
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
        error_codes: &["follow.self", "follow.author_not_found", "follow.limit"],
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
        t.documented("PUT", "/api/v1/stories/{id}/follow");
        t.documented("DELETE", "/api/v1/stories/{id}/follow");
        t.documented("PUT", "/api/v1/authors/{id}/follow");
        t.documented("DELETE", "/api/v1/authors/{id}/follow");
        t.documented("GET", "/api/v1/authors/{id}/follow");
    }
}

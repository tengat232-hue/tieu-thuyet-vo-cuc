//! `progress` part (LB-01): where the reader stopped, per story. Saving
//! progress also marks the chapter read (history) and puts the story on the
//! reading shelf.

use std::collections::BTreeMap;

use axum::Json;
use axum::Router;
use axum::extract::{Extension, Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::put;
use kernel::{AppError, RequestId, Timestamp};
use platform::access::Cap;
use platform::http::error_response;
use platform::{AppState, ModuleDef};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::api::dto::{ProgressDto, PutProgressRequest};
use crate::api::{LIBRARY_MANAGE, db_err, visible_card};

#[utoipa::path(
    put,
    path = "/api/v1/me/progress/{storyId}",
    params(("storyId" = String, Path, description = "Story id")),
    request_body = PutProgressRequest,
    responses((status = 200, description = "Progress saved", body = ProgressDto))
)]
pub async fn put_progress(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Cap(person): Cap<LIBRARY_MANAGE>,
    Path(story_id): Path<Uuid>,
    Json(body): Json<PutProgressRequest>,
) -> Response {
    match put_inner(&state, person.id.as_uuid(), story_id, body).await {
        Ok(progress) => Json(progress).into_response(),
        Err(err) => error_response(&err, &request_id),
    }
}

async fn put_inner(
    state: &AppState,
    user: Uuid,
    story: Uuid,
    body: PutProgressRequest,
) -> Result<ProgressDto, AppError> {
    let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
    let card = visible_card(&mut conn, story).await?;
    if body.chapter_number == 0 || body.chapter_number > card.published_chapter_count {
        let mut fields = BTreeMap::new();
        fields.insert(
            "chapterNumber".to_owned(),
            "Chương này chưa có trong truyện.",
        );
        return Err(AppError::invalid("library.invalid_progress", fields));
    }
    let paragraph_id = body
        .paragraph_id
        .map(|p| p.trim().to_owned())
        .filter(|p| !p.is_empty() && p.len() <= 64);
    let chapter = i32::try_from(body.chapter_number).unwrap_or(i32::MAX);

    let mut tx = sqlx::Connection::begin(&mut *conn).await.map_err(db_err)?;
    let updated_at: OffsetDateTime = sqlx::query_scalar(
        "insert into library.progress (user_id, story_id, chapter_number, paragraph_id) \
         values ($1, $2, $3, $4) \
         on conflict (user_id, story_id) do update set \
           chapter_number = excluded.chapter_number, \
           paragraph_id = excluded.paragraph_id, updated_at = now() \
         returning updated_at",
    )
    .bind(user)
    .bind(story)
    .bind(chapter)
    .bind(&paragraph_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(db_err)?;
    sqlx::query(
        "insert into library.read_chapters (user_id, story_id, chapter_number) \
         values ($1, $2, $3) on conflict do nothing",
    )
    .bind(user)
    .bind(story)
    .bind(chapter)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    sqlx::query(
        "insert into library.entries (user_id, story_id, in_reading) values ($1, $2, true) \
         on conflict (user_id, story_id) do update set in_reading = true, updated_at = now()",
    )
    .bind(user)
    .bind(story)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    Ok(ProgressDto {
        story_id: story,
        chapter_number: body.chapter_number,
        paragraph_id,
        updated_at: Timestamp::from_offset(updated_at),
    })
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(put_progress),
    components(schemas(PutProgressRequest, ProgressDto))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/me/progress/{storyId}", put(put_progress))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "library",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

//! Story routes.

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use std::sync::Arc;
use ttvc_app::story;
use ttvc_domain::{AppError, GenreId, StoryId};

use crate::{
    dto::{CreateStoryRequest, GenreRef, StoryListQuery, StoryResponse, UpdateStoryRequest},
    error::{ApiError, ApiResult, RequestId},
    middleware::auth::{Auth, MaybeAuth},
    state::AppState,
};

fn parse_story_id(raw: &str, req_id: &RequestId) -> Result<StoryId, ApiError> {
    raw.parse::<StoryId>()
        .map_err(|_| ApiError(req_id.clone(), AppError::BadRequest("id truyện không hợp lệ".into())))
}

#[utoipa::path(
    get,
    path = "/api/v1/stories",
    tag = "stories",
    params(StoryListQuery),
    responses((status = 200, description = "Approved stories", body = Vec<StoryResponse>))
)]
pub async fn list(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Query(q): Query<StoryListQuery>,
) -> ApiResult<Json<Vec<StoryResponse>>> {
    let stories = story::list_public(
        &state.db,
        q.q.as_deref(),
        q.kind.as_deref(),
        q.limit.unwrap_or(20),
        q.offset.unwrap_or(0),
    )
    .await
    .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(Json(stories.into_iter().map(StoryResponse::from).collect()))
}

#[utoipa::path(
    post,
    path = "/api/v1/stories",
    tag = "stories",
    request_body = CreateStoryRequest,
    responses(
        (status = 201, description = "Story created (draft)", body = StoryResponse),
        (status = 401, description = "Not authenticated"),
        (status = 403, description = "Requires author role")
    )
)]
pub async fn create(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Auth(actor): Auth,
    Json(body): Json<CreateStoryRequest>,
) -> ApiResult<(StatusCode, Json<StoryResponse>)> {
    let created = story::create(
        &state.db,
        &actor,
        story::CreateStoryInput {
            kind: body.kind,
            title: body.title,
            synopsis: body.synopsis,
            cover_url: body.cover_url,
            primary_genre_id: GenreId(body.primary_genre_id),
            secondary_genre_ids: body.secondary_genre_ids.into_iter().map(GenreId).collect(),
        },
    )
    .await
    .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok((StatusCode::CREATED, Json(StoryResponse::from(created))))
}

#[utoipa::path(
    get,
    path = "/api/v1/stories/{id}",
    tag = "stories",
    responses(
        (status = 200, description = "Story detail", body = StoryResponse),
        (status = 404, description = "Not found (or not visible)")
    )
)]
pub async fn detail(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    MaybeAuth(maybe): MaybeAuth,
    Path(id): Path<String>,
) -> ApiResult<Json<StoryResponse>> {
    let id = parse_story_id(&id, &req_id)?;
    let s = story::get_visible(&state.db, id, maybe.as_ref())
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;
    let mut out = StoryResponse::from(s.clone());
    // Enrich: tên tác giả, thể loại, nhãn, số chương, lượt tim (best-effort, lỗi thì bỏ qua)
    if let Ok(Some(u)) = state.db.find_user_by_id(s.author_id).await {
        out.author_name = Some(u.display_name.clone());
    }
    if let Ok(gs) = state.db.story_genres(id).await {
        out.genres = gs
            .into_iter()
            .map(|(g, is_primary)| GenreRef {
                slug: g.slug,
                name: g.name,
                is_primary,
            })
            .collect();
    }
    if let Ok(ts) = state.db.story_tags(id).await {
        out.tags = ts.into_iter().map(|t| t.name).collect();
    }
    if let Ok(chs) = state.db.list_chapters(id).await {
        out.chapter_count = chs.len() as i64;
    }
    if let Ok(c) = state.db.count_story_likes(id).await {
        out.like_count = c;
    }
    Ok(Json(out))
}

#[utoipa::path(
    patch,
    path = "/api/v1/stories/{id}",
    tag = "stories",
    request_body = UpdateStoryRequest,
    responses(
        (status = 200, description = "Updated", body = StoryResponse),
        (status = 403, description = "Not the owner"),
        (status = 404, description = "Not found")
    )
)]
pub async fn update(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Auth(actor): Auth,
    Path(id): Path<String>,
    Json(body): Json<UpdateStoryRequest>,
) -> ApiResult<Json<StoryResponse>> {
    let id = parse_story_id(&id, &req_id)?;
    let updated = story::update(
        &state.db,
        &actor,
        id,
        story::UpdateStoryInput {
            title: body.title,
            synopsis: body.synopsis,
            cover_url: body.cover_url,
        },
    )
    .await
    .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(Json(StoryResponse::from(updated)))
}

#[utoipa::path(
    post,
    path = "/api/v1/stories/{id}/submit",
    tag = "stories",
    responses(
        (status = 200, description = "Submitted for moderation", body = StoryResponse),
        (status = 403, description = "Not the owner")
    )
)]
pub async fn submit(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> ApiResult<Json<StoryResponse>> {
    let id = parse_story_id(&id, &req_id)?;
    let updated = story::submit(&state.db, &state.ai, &actor, id)
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(Json(StoryResponse::from(updated)))
}

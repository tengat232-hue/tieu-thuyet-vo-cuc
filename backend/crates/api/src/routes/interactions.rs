//! Like / rating / favorite routes.

use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use std::sync::Arc;
use ttvc_app::interaction;
use ttvc_domain::{AppError, StoryId};

use crate::{
    dto::{FavoriteRequest, LikeResponse, RateRequest, RatingStatsResponse},
    error::{ApiError, ApiResult, RequestId},
    middleware::auth::Auth,
    state::AppState,
};

fn parse_story_id(raw: &str, req_id: &RequestId) -> Result<StoryId, ApiError> {
    raw.parse::<StoryId>()
        .map_err(|_| ApiError(req_id.clone(), AppError::BadRequest("id truyện không hợp lệ".into())))
}

#[utoipa::path(
    post,
    path = "/api/v1/stories/{id}/like",
    tag = "interactions",
    responses(
        (status = 201, description = "Liked", body = LikeResponse),
        (status = 409, description = "Already liked")
    )
)]
pub async fn like(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> ApiResult<(StatusCode, Json<LikeResponse>)> {
    let story_id = parse_story_id(&id, &req_id)?;
    let count = interaction::like(&state.db, &actor, story_id)
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok((StatusCode::CREATED, Json(LikeResponse { liked: true, count })))
}

#[utoipa::path(
    post,
    path = "/api/v1/stories/{id}/rate",
    tag = "interactions",
    request_body = RateRequest,
    responses(
        (status = 200, description = "Rating saved", body = RatingStatsResponse),
        (status = 422, description = "Stars must be 1-5")
    )
)]
pub async fn rate(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Auth(actor): Auth,
    Path(id): Path<String>,
    Json(body): Json<RateRequest>,
) -> ApiResult<Json<RatingStatsResponse>> {
    let story_id = parse_story_id(&id, &req_id)?;
    let stats = interaction::rate(&state.db, &actor, story_id, body.stars)
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(Json(RatingStatsResponse { avg: stats.avg, count: stats.count }))
}

#[utoipa::path(
    get,
    path = "/api/v1/stories/{id}/rating",
    tag = "interactions",
    responses((status = 200, description = "Rating stats", body = RatingStatsResponse))
)]
pub async fn rating_stats(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Path(id): Path<String>,
) -> ApiResult<Json<RatingStatsResponse>> {
    let story_id = parse_story_id(&id, &req_id)?;
    let stats = state
        .db
        .rating_stats(story_id)
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(Json(RatingStatsResponse { avg: stats.avg, count: stats.count }))
}

#[utoipa::path(
    post,
    path = "/api/v1/stories/{id}/favorite",
    tag = "interactions",
    request_body = FavoriteRequest,
    responses((status = 201, description = "Added to favorites"))
)]
pub async fn favorite(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Auth(actor): Auth,
    Path(id): Path<String>,
    Json(body): Json<FavoriteRequest>,
) -> ApiResult<StatusCode> {
    let story_id = parse_story_id(&id, &req_id)?;
    interaction::favorite(&state.db, &actor, story_id, &body.collection)
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(StatusCode::CREATED)
}

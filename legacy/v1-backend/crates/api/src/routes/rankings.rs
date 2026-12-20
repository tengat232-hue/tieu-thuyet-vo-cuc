//! Public ranking routes.

use axum::{extract::{Query, State}, Json};
use std::sync::Arc;
use ttvc_app::ranking;

use crate::{
    dto::{RankingQuery, StoryResponse},
    error::{ApiError, ApiResult, RequestId},
    state::AppState,
};

#[utoipa::path(
    get,
    path = "/api/v1/rankings/views",
    tag = "rankings",
    params(RankingQuery),
    responses((status = 200, description = "Top by views", body = Vec<StoryResponse>))
)]
pub async fn by_views(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Query(q): Query<RankingQuery>,
) -> ApiResult<Json<Vec<StoryResponse>>> {
    let stories = ranking::by_views(&state.db, q.limit.unwrap_or(20))
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(Json(stories.into_iter().map(StoryResponse::from).collect()))
}

#[utoipa::path(
    get,
    path = "/api/v1/rankings/ratings",
    tag = "rankings",
    params(RankingQuery),
    responses((status = 200, description = "Top by rating (min 10 ratings)", body = Vec<StoryResponse>))
)]
pub async fn by_ratings(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Query(q): Query<RankingQuery>,
) -> ApiResult<Json<Vec<StoryResponse>>> {
    let stories = ranking::by_ratings(&state.db, q.limit.unwrap_or(20))
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(Json(stories.into_iter().map(StoryResponse::from).collect()))
}

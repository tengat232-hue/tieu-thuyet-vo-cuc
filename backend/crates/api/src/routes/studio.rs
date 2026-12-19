//! Author studio routes.

use axum::{extract::State, Json};
use std::sync::Arc;
use ttvc_app::studio;

use crate::{
    dto::{DayViewsResponse, StoryResponse, StudioStatsResponse},
    error::{ApiError, ApiResult, RequestId},
    middleware::auth::Auth,
    state::AppState,
};

#[utoipa::path(
    get,
    path = "/api/v1/studio/stories",
    tag = "studio",
    responses((status = 200, description = "Own stories (any status)", body = Vec<StoryResponse>))
)]
pub async fn my_stories(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Auth(actor): Auth,
) -> ApiResult<Json<Vec<StoryResponse>>> {
    let stories = studio::my_stories(&state.db, &actor)
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(Json(stories.into_iter().map(StoryResponse::from).collect()))
}

#[utoipa::path(
    get,
    path = "/api/v1/studio/stats",
    tag = "studio",
    responses((status = 200, description = "Aggregate stats", body = StudioStatsResponse))
)]
pub async fn stats(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Auth(actor): Auth,
) -> ApiResult<Json<StudioStatsResponse>> {
    let s = studio::stats(&state.db, &actor)
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(Json(StudioStatsResponse {
        total_stories: s.total_stories,
        total_views: s.total_views,
        total_likes: s.total_likes,
        total_comments: s.total_comments,
        views_by_day: s
            .views_by_day
            .into_iter()
            .map(|d| DayViewsResponse { day: d.day, views: d.views })
            .collect(),
    }))
}

//! Genre & tag routes.

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use std::sync::Arc;
use ttvc_app::taxonomy;
use ttvc_domain::{AppError, StoryId};

use crate::{
    dto::{GenreChildResponse, GenreResponse, PageQuery, SetTagsRequest, StoryResponse, TagResponse},
    error::{ApiError, ApiResult, RequestId},
    middleware::auth::Auth,
    state::AppState,
};

fn genre_node_to_dto(n: ttvc_app::taxonomy::GenreNode) -> GenreResponse {
    GenreResponse {
        id: n.genre.id.as_uuid(),
        name: n.genre.name,
        slug: n.genre.slug,
        description: n.genre.description,
        story_count: n.story_count,
        children: n
            .children
            .into_iter()
            .map(|c| GenreChildResponse {
                id: c.genre.id.as_uuid(),
                name: c.genre.name,
                slug: c.genre.slug,
                description: c.genre.description,
                story_count: c.story_count,
            })
            .collect(),
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/genres",
    tag = "taxonomy",
    responses((status = 200, description = "2-level genre tree", body = Vec<GenreResponse>))
)]
pub async fn list_genres(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
) -> ApiResult<Json<Vec<GenreResponse>>> {
    let tree = taxonomy::genre_tree(&state.db)
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(Json(tree.into_iter().map(genre_node_to_dto).collect()))
}

#[utoipa::path(
    get,
    path = "/api/v1/genres/{slug}",
    tag = "taxonomy",
    responses(
        (status = 200, description = "Genre + stories"),
        (status = 404, description = "Genre not found")
    )
)]
pub async fn genre_detail(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Path(slug): Path<String>,
    Query(q): Query<PageQuery>,
) -> ApiResult<Json<serde_json::Value>> {
    let (genre, stories) = taxonomy::genre_detail(
        &state.db,
        &slug,
        q.limit.unwrap_or(20),
        q.offset.unwrap_or(0),
    )
    .await
    .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(Json(serde_json::json!({
        "genre": {
            "id": genre.id.as_uuid(),
            "name": genre.name,
            "slug": genre.slug,
            "description": genre.description,
        },
        "stories": stories.into_iter().map(StoryResponse::from).collect::<Vec<_>>(),
    })))
}

#[utoipa::path(
    get,
    path = "/api/v1/tags/popular",
    tag = "taxonomy",
    responses((status = 200, description = "Popular tags", body = Vec<TagResponse>))
)]
pub async fn popular_tags(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Query(q): Query<PageQuery>,
) -> ApiResult<Json<Vec<TagResponse>>> {
    let tags = taxonomy::popular_tags(&state.db, q.limit.unwrap_or(20))
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(Json(tags.into_iter().map(TagResponse::from).collect()))
}

fn parse_story_id(raw: &str, req_id: &RequestId) -> Result<StoryId, ApiError> {
    raw.parse::<StoryId>()
        .map_err(|_| ApiError(req_id.clone(), AppError::BadRequest("id truyện không hợp lệ".into())))
}

#[utoipa::path(
    post,
    path = "/api/v1/stories/{id}/tags",
    tag = "taxonomy",
    request_body = SetTagsRequest,
    responses(
        (status = 200, description = "Tags attached (auto-created)", body = Vec<TagResponse>),
        (status = 403, description = "Not the owner")
    )
)]
pub async fn set_tags(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Auth(actor): Auth,
    Path(id): Path<String>,
    Json(body): Json<SetTagsRequest>,
) -> ApiResult<Json<Vec<TagResponse>>> {
    let story_id = parse_story_id(&id, &req_id)?;
    let tags = taxonomy::set_tags(&state.db, &actor, story_id, body.tags)
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(Json(tags.into_iter().map(TagResponse::from).collect()))
}

#[utoipa::path(
    delete,
    path = "/api/v1/stories/{id}/tags/{tag}",
    tag = "taxonomy",
    responses(
        (status = 204, description = "Tag removed"),
        (status = 403, description = "Not the owner")
    )
)]
pub async fn remove_tag(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Auth(actor): Auth,
    Path((id, tag)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let story_id = parse_story_id(&id, &req_id)?;
    taxonomy::remove_tag(&state.db, &actor, story_id, &tag)
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(StatusCode::NO_CONTENT)
}

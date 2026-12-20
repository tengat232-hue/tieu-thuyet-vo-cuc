//! Comment routes (story-level + per-paragraph).

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use std::sync::Arc;
use ttvc_app::comment;
use ttvc_domain::{AppError, CommentId, ParagraphId, StoryId};

use crate::{
    dto::{CommentResponse, CreateCommentRequest, PageQuery},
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
    path = "/api/v1/stories/{id}/comments",
    tag = "comments",
    params(PageQuery),
    responses((status = 200, description = "Story-level comments", body = Vec<CommentResponse>))
)]
pub async fn list_story_comments(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    MaybeAuth(maybe): MaybeAuth,
    Path(id): Path<String>,
    Query(q): Query<PageQuery>,
) -> ApiResult<Json<Vec<CommentResponse>>> {
    let story_id = parse_story_id(&id, &req_id)?;
    let comments = comment::list_story(
        &state.db,
        story_id,
        maybe.as_ref(),
        q.limit.unwrap_or(20),
        q.offset.unwrap_or(0),
    )
    .await
    .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(Json(comments.into_iter().map(CommentResponse::from).collect()))
}

#[utoipa::path(
    post,
    path = "/api/v1/stories/{id}/comments",
    tag = "comments",
    request_body = CreateCommentRequest,
    responses(
        (status = 201, description = "Comment created", body = CommentResponse),
        (status = 401, description = "Not authenticated")
    )
)]
pub async fn create_comment(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Auth(actor): Auth,
    Path(id): Path<String>,
    Json(body): Json<CreateCommentRequest>,
) -> ApiResult<(StatusCode, Json<CommentResponse>)> {
    let story_id = parse_story_id(&id, &req_id)?;
    let paragraph_id = body
        .paragraph_id
        .map(|p| {
            p.to_string().parse::<ParagraphId>().map_err(|_| {
                ApiError(req_id.clone(), AppError::BadRequest("id đoạn văn không hợp lệ".into()))
            })
        })
        .transpose()?;
    let parent_id = body
        .parent_id
        .map(|p| {
            p.to_string().parse::<CommentId>().map_err(|_| {
                ApiError(req_id.clone(), AppError::BadRequest("id bình luận cha không hợp lệ".into()))
            })
        })
        .transpose()?;
    let created = comment::create(
        &state.db,
        &actor,
        story_id,
        paragraph_id,
        parent_id,
        &body.content,
    )
    .await
    .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok((StatusCode::CREATED, Json(CommentResponse::from(created))))
}

#[utoipa::path(
    get,
    path = "/api/v1/paragraphs/{pid}/comments",
    tag = "comments",
    params(PageQuery),
    responses((status = 200, description = "Paragraph comments", body = Vec<CommentResponse>))
)]
pub async fn list_paragraph_comments(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Path(pid): Path<String>,
    Query(q): Query<PageQuery>,
) -> ApiResult<Json<Vec<CommentResponse>>> {
    let paragraph_id: ParagraphId = pid.parse().map_err(|_| {
        ApiError(req_id.clone(), AppError::BadRequest("id đoạn văn không hợp lệ".into()))
    })?;
    let comments = comment::list_paragraph(
        &state.db,
        paragraph_id,
        q.limit.unwrap_or(20),
        q.offset.unwrap_or(0),
    )
    .await
    .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(Json(comments.into_iter().map(CommentResponse::from).collect()))
}

#[utoipa::path(
    delete,
    path = "/api/v1/comments/{id}",
    tag = "comments",
    responses(
        (status = 204, description = "Comment hidden"),
        (status = 403, description = "Not allowed")
    )
)]
pub async fn hide_comment(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let comment_id: CommentId = id.parse().map_err(|_| {
        ApiError(req_id.clone(), AppError::BadRequest("id bình luận không hợp lệ".into()))
    })?;
    comment::hide(&state.db, &actor, comment_id)
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(StatusCode::NO_CONTENT)
}

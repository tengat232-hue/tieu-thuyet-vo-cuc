//! Chapter routes. Reading a chapter records a (deduped, anonymized) view.

use axum::{
    extract::{ConnectInfo, Path, State},
    http::StatusCode,
    Json,
};
use sha2::{Digest, Sha256};
use std::{
    net::SocketAddr,
    sync::Arc,
};
use ttvc_app::chapter;
use ttvc_domain::{AppError, ChapterId, StoryId};

use crate::{
    dto::{ChapterDetailResponse, ChapterResponse, CreateChapterRequest, ParagraphResponse},
    error::{ApiError, ApiResult, RequestId},
    middleware::auth::{Auth, MaybeAuth},
    state::AppState,
};

fn parse_id<T>(raw: &str, req_id: &RequestId, what: &str) -> Result<T, ApiError>
where
    T: std::str::FromStr,
{
    raw.parse::<T>()
        .map_err(|_| ApiError(req_id.clone(), AppError::BadRequest(format!("{what} không hợp lệ"))))
}

fn client_ip(conn: ConnectInfo<SocketAddr>) -> String {
    conn.0.ip().to_string()
}

fn ip_hash(ip: &str, salt: &str) -> String {
    let mut h = Sha256::new();
    h.update(salt.as_bytes());
    h.update(ip.as_bytes());
    format!("{:x}", h.finalize())
}

#[utoipa::path(
    get,
    path = "/api/v1/stories/{id}/chapters",
    tag = "chapters",
    responses((status = 200, description = "Chapter list", body = Vec<ChapterResponse>))
)]
pub async fn list(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    MaybeAuth(maybe): MaybeAuth,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<ChapterResponse>>> {
    let story_id: StoryId = parse_id(&id, &req_id, "id truyện")?;
    let chapters = chapter::list(&state.db, story_id, maybe.as_ref())
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(Json(chapters.into_iter().map(ChapterResponse::from).collect()))
}

#[utoipa::path(
    post,
    path = "/api/v1/stories/{id}/chapters",
    tag = "chapters",
    request_body = CreateChapterRequest,
    responses(
        (status = 201, description = "Chapter created", body = ChapterResponse),
        (status = 403, description = "Not the owner")
    )
)]
pub async fn create(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Auth(actor): Auth,
    Path(id): Path<String>,
    Json(body): Json<CreateChapterRequest>,
) -> ApiResult<(StatusCode, Json<ChapterResponse>)> {
    let story_id: StoryId = parse_id(&id, &req_id, "id truyện")?;
    let created = chapter::create(
        &state.db,
        &actor,
        story_id,
        chapter::CreateChapterInput {
            number: body.number,
            title: body.title,
            paragraphs: body.paragraphs,
        },
    )
    .await
    .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok((StatusCode::CREATED, Json(ChapterResponse::from(created))))
}

#[utoipa::path(
    get,
    path = "/api/v1/chapters/{id}",
    tag = "chapters",
    responses(
        (status = 200, description = "Chapter content", body = ChapterDetailResponse),
        (status = 404, description = "Not found (or story not visible)")
    )
)]
pub async fn detail(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    MaybeAuth(maybe): MaybeAuth,
    conn: ConnectInfo<SocketAddr>,
    Path(id): Path<String>,
) -> ApiResult<Json<ChapterDetailResponse>> {
    let id: ChapterId = parse_id(&id, &req_id, "id chương")?;
    let (ch, _story, paragraphs) = chapter::get_full(&state.db, id, maybe.as_ref())
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;

    // Record a view asynchronously: deduped per (chapter, hashed IP, day),
    // counters increment only on first view. Never fail the read.
    let db = state.db.clone();
    let salt = state.config.ip_hash_salt.clone();
    let ip = client_ip(conn);
    tokio::spawn(async move {
        let hash = ip_hash(&ip, &salt);
        match db.record_view(ch.story_id, Some(ch.id), &hash).await {
            Ok(true) => {
                if let Err(e) = db.increment_chapter_views(ch.id).await {
                    tracing::warn!(event = "view.increment_failed", error = %e, "chapter counter");
                }
                if let Err(e) = db.increment_story_views(ch.story_id).await {
                    tracing::warn!(event = "view.increment_failed", error = %e, "story counter");
                }
            }
            Ok(false) => {}
            Err(e) => tracing::warn!(event = "view.record_failed", error = %e, "view not recorded"),
        }
    });

    Ok(Json(ChapterDetailResponse {
        chapter: ChapterResponse::from(ch),
        paragraphs: paragraphs.into_iter().map(ParagraphResponse::from).collect(),
    }))
}

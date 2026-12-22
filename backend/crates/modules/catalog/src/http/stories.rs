//! `GET /stories/{slug}` (M0-08).

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use kernel::{AppError, RequestId, Timestamp};
use platform::AppState;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::api::{PublicStory, StoryProgress};

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuthorDto {
    pub user_id: Uuid,
    pub pen_name: String,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChapterItemDto {
    pub number: u32,
    pub title: String,
    #[schema(value_type = String, format = DateTime)]
    pub published_at: Timestamp,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StoryDto {
    pub id: Uuid,
    pub slug: String,
    pub title: String,
    pub synopsis: String,
    pub author: AuthorDto,
    #[schema(value_type = String)]
    pub progress: StoryProgress,
    pub published_chapter_count: u32,
    pub word_count: u64,
    #[schema(value_type = String, format = DateTime)]
    pub last_chapter_at: Timestamp,
    pub chapters: Vec<ChapterItemDto>,
}

impl From<PublicStory> for StoryDto {
    fn from(s: PublicStory) -> Self {
        Self {
            id: s.id.as_uuid(),
            slug: s.slug,
            title: s.title,
            synopsis: s.synopsis,
            author: AuthorDto {
                user_id: s.author.user_id.as_uuid(),
                pen_name: s.author.pen_name,
            },
            progress: s.progress,
            published_chapter_count: s.published_chapter_count,
            word_count: s.word_count,
            last_chapter_at: s.last_chapter_at,
            chapters: s
                .chapters
                .into_iter()
                .map(|c| ChapterItemDto {
                    number: c.number,
                    title: c.title,
                    published_at: c.published_at,
                })
                .collect(),
        }
    }
}

pub(crate) fn valid_slug(slug: &str) -> bool {
    (1..=80).contains(&slug.len())
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub(crate) fn error_response(err: &AppError, request_id: &RequestId) -> Response {
    let mut error = serde_json::json!({
        "code": err.code,
        "message": err.code,
        "requestId": request_id.0,
    });
    if let Some(fields) = &err.fields {
        error["fields"] = serde_json::json!(fields);
    }
    let status = StatusCode::from_u16(err.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (status, Json(serde_json::json!({ "error": error }))).into_response()
}

#[utoipa::path(
    get,
    path = "/api/v1/stories/{slug}",
    params(("slug" = String, Path, description = "Story slug")),
    responses(
        (status = 200, description = "Public story", body = StoryDto),
        (status = 404, description = "Story not found"),
        (status = 422, description = "Malformed slug")
    )
)]
pub async fn get_story(
    State(state): State<AppState>,
    axum::Extension(request_id): axum::Extension<RequestId>,
    Path(slug): Path<String>,
) -> Response {
    if !valid_slug(&slug) {
        let mut fields = BTreeMap::new();
        fields.insert("slug".to_owned(), "must match ^[a-z0-9-]{1,80}$");
        return error_response(&AppError::invalid("catalog.bad_slug", fields), &request_id);
    }
    let mut conn = match state.db.pool().acquire().await {
        Ok(conn) => conn,
        Err(e) => {
            return error_response(&AppError::internal(anyhow::Error::from(e)), &request_id);
        }
    };
    match crate::api::public_story_by_slug(&mut conn, &slug).await {
        Ok(Some(story)) => {
            let mut response = Json(StoryDto::from(story)).into_response();
            response.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, s-maxage=60, stale-while-revalidate=300"),
            );
            response
        }
        Ok(None) => {
            let mut response =
                error_response(&AppError::not_found("catalog.story_not_found"), &request_id);
            response.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, s-maxage=30"),
            );
            response
        }
        Err(err) => error_response(&err, &request_id),
    }
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(get_story),
    components(schemas(StoryDto, AuthorDto, ChapterItemDto))
)]
struct StoryApi;

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <StoryApi as utoipa::OpenApi>::openapi()
}

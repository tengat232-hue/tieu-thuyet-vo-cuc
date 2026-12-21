//! `GET /api/v1/stories/{slug}` (M0-08 verify stub, DO NOT MERGE).

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use kernel::{AppError, RequestId, StoryId, Timestamp, UserId};
use platform::AppState;
use serde::Serialize;

use crate::api::{PublicStory, StoryProgress, public_story_by_slug};

const CACHE_OK: &str = "public, s-maxage=60, stale-while-revalidate=300";
const CACHE_NOT_FOUND: &str = "public, s-maxage=30";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthorResponse {
    pub user_id: UserId,
    pub pen_name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterListItemResponse {
    pub number: u32,
    pub title: String,
    pub published_at: Timestamp,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryResponse {
    pub id: StoryId,
    pub slug: String,
    pub title: String,
    pub synopsis: String,
    pub author: AuthorResponse,
    pub progress: StoryProgress,
    pub published_chapter_count: u32,
    pub word_count: u64,
    pub last_chapter_at: Timestamp,
    pub chapters: Vec<ChapterListItemResponse>,
}

impl From<PublicStory> for StoryResponse {
    fn from(s: PublicStory) -> Self {
        Self {
            id: s.id,
            slug: s.slug,
            title: s.title,
            synopsis: s.synopsis,
            author: AuthorResponse {
                user_id: s.author.user_id,
                pen_name: s.author.pen_name,
            },
            progress: s.progress,
            published_chapter_count: s.published_chapter_count,
            word_count: s.word_count,
            last_chapter_at: s.last_chapter_at,
            chapters: s
                .chapters
                .into_iter()
                .map(|c| ChapterListItemResponse {
                    number: c.number,
                    title: c.title,
                    published_at: c.published_at,
                })
                .collect(),
        }
    }
}

fn is_valid_slug(slug: &str) -> bool {
    (1..=80).contains(&slug.len())
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn error_response(err: &AppError, request_id: &RequestId) -> Response {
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

pub async fn get_story(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(slug): Path<String>,
) -> Response {
    if !is_valid_slug(&slug) {
        let err = AppError::invalid(
            "catalog.bad_slug",
            BTreeMap::from([("slug".to_owned(), "invalid")]),
        );
        return error_response(&err, &request_id);
    }

    let mut conn = match state.db.pool().acquire().await {
        Ok(c) => c,
        Err(e) => {
            return error_response(&AppError::internal(anyhow::Error::from(e)), &request_id);
        }
    };

    match public_story_by_slug(&mut conn, &slug).await {
        Ok(Some(story)) => {
            let mut resp = (StatusCode::OK, Json(StoryResponse::from(story))).into_response();
            resp.headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static(CACHE_OK));
            resp
        }
        Ok(None) => {
            let mut resp = error_response(
                &AppError::not_found("catalog.story_not_found"),
                &request_id,
            );
            resp.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static(CACHE_NOT_FOUND),
            );
            resp
        }
        Err(err) => error_response(&err, &request_id),
    }
}

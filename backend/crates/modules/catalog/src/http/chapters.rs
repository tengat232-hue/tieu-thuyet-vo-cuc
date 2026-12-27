//! `GET /stories/{slug}/chapters/{number}` (M0-09).

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use kernel::{AppError, BlockDocument, RequestId, Timestamp};
use platform::AppState;
use platform::http::error_response;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::api::PublicChapter;
use crate::http::stories::valid_slug;

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChapterDto {
    pub id: Uuid,
    pub story_id: Uuid,
    pub story_slug: String,
    pub story_title: String,
    pub number: u32,
    pub title: String,
    #[schema(value_type = String, format = DateTime)]
    pub published_at: Timestamp,
    pub word_count: u32,
    #[schema(value_type = BlockDocumentSchema)]
    pub content: BlockDocument,
    pub prev: Option<u32>,
    pub next: Option<u32>,
}

/// Named `OpenAPI` schema for the block document (ADR-008).
#[derive(Serialize, ToSchema)]
#[schema(as = BlockDocument)]
pub struct BlockDocumentSchema {
    pub version: u32,
    pub blocks: Vec<BlockSchema>,
}

#[derive(Serialize, ToSchema)]
#[schema(as = Block)]
pub struct BlockSchema {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: BlockTypeSchema,
    pub text: String,
    pub marks: Vec<MarkSpanSchema>,
}

#[derive(Serialize, ToSchema)]
#[schema(as = BlockType)]
#[allow(dead_code)]
#[serde(rename_all = "snake_case")]
pub enum BlockTypeSchema {
    Paragraph,
    Heading,
    Quote,
    SceneBreak,
}

#[derive(Serialize, ToSchema)]
#[schema(as = MarkSpan)]
pub struct MarkSpanSchema {
    pub mark: MarkSchema,
    pub start: u32,
    pub end: u32,
}

#[derive(Serialize, ToSchema)]
#[schema(as = Mark)]
#[allow(dead_code)]
#[serde(rename_all = "snake_case")]
pub enum MarkSchema {
    Bold,
    Italic,
}

impl From<PublicChapter> for ChapterDto {
    fn from(c: PublicChapter) -> Self {
        Self {
            id: c.id.as_uuid(),
            story_id: c.story_id.as_uuid(),
            story_slug: c.story_slug,
            story_title: c.story_title,
            number: c.number,
            title: c.title,
            published_at: c.published_at,
            word_count: c.word_count,
            content: c.content,
            prev: c.prev,
            next: c.next,
        }
    }
}

fn parse_number(raw: &str) -> Option<u32> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value: u32 = raw.parse().ok()?;
    (1..=100_000).contains(&value).then_some(value)
}

fn not_found(code: &'static str, request_id: &RequestId) -> Response {
    let mut response = error_response(&AppError::not_found(code), request_id);
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, s-maxage=30"),
    );
    response
}

#[utoipa::path(
    get,
    path = "/api/v1/stories/{slug}/chapters/{number}",
    params(
        ("slug" = String, Path, description = "Story slug"),
        ("number" = u32, Path, description = "Chapter number")
    ),
    responses(
        (status = 200, description = "Public chapter", body = ChapterDto),
        (status = 404, description = "Story or chapter not found"),
        (status = 422, description = "Malformed slug or chapter number")
    )
)]
pub async fn get_chapter(
    State(state): State<AppState>,
    axum::Extension(request_id): axum::Extension<RequestId>,
    Path((slug, raw_number)): Path<(String, String)>,
) -> Response {
    if !valid_slug(&slug) {
        let mut fields = BTreeMap::new();
        fields.insert("slug".to_owned(), "must match ^[a-z0-9-]{1,80}$");
        return error_response(&AppError::invalid("catalog.bad_slug", fields), &request_id);
    }
    let Some(number) = parse_number(&raw_number) else {
        let mut fields = BTreeMap::new();
        fields.insert("number".to_owned(), "must be an integer in 1..=100000");
        return error_response(
            &AppError::invalid("catalog.bad_chapter_number", fields),
            &request_id,
        );
    };
    let mut conn = match state.db.pool().acquire().await {
        Ok(conn) => conn,
        Err(e) => {
            return error_response(&AppError::internal(anyhow::Error::from(e)), &request_id);
        }
    };
    let story_id = match crate::api::story_id_by_slug(&mut conn, &slug).await {
        Ok(Some(id)) => id,
        Ok(None) => return not_found("catalog.story_not_found", &request_id),
        Err(err) => return error_response(&err, &request_id),
    };
    match crate::api::public_chapter(&mut conn, story_id, number).await {
        Ok(Some(chapter)) => {
            let mut response = Json(ChapterDto::from(chapter)).into_response();
            response.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, s-maxage=60, stale-while-revalidate=300"),
            );
            response
        }
        Ok(None) => not_found("catalog.chapter_not_found", &request_id),
        Err(err) => error_response(&err, &request_id),
    }
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(get_chapter),
    components(schemas(ChapterDto, BlockDocumentSchema))
)]
struct ChapterApi;

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <ChapterApi as utoipa::OpenApi>::openapi()
}

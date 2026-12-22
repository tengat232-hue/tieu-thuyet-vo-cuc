//! Public chapter handler (M0-09 verify stub, DO NOT MERGE).

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use kernel::{AppError, RequestId};
use platform::AppState;
use serde_json::json;
use utoipa::openapi::path::{OperationBuilder, PathItemBuilder};
use utoipa::openapi::schema::{ObjectBuilder, SchemaType, Type};
use utoipa::openapi::{
    ComponentsBuilder, HttpMethod, OpenApi, OpenApiBuilder, PathsBuilder, ResponseBuilder,
};

use crate::api::{public_chapter, story_id_by_slug};

const CACHE_OK: &str = "public, s-maxage=60, stale-while-revalidate=300";
const CACHE_NOT_FOUND: &str = "public, s-maxage=30";

fn is_valid_slug(slug: &str) -> bool {
    (1..=80).contains(&slug.len())
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn parse_chapter_number(raw: &str) -> Option<u32> {
    if !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let num: u32 = raw.parse().ok()?;
    (1..=100_000).contains(&num).then_some(num)
}

fn error_response(err: &AppError, request_id: &str, cache_control: Option<&str>) -> Response {
    let mut error = json!({
        "code": err.code,
        "message": err.code,
        "requestId": request_id,
    });
    if let Some(fields) = &err.fields {
        error["fields"] = json!(fields);
    }
    let status = StatusCode::from_u16(err.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut resp = (status, Json(json!({ "error": error }))).into_response();
    if let Some(cc) = cache_control
        && let Ok(val) = cc.parse()
    {
        resp.headers_mut().insert(header::CACHE_CONTROL, val);
    }
    resp
}

pub async fn get_chapter(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path((slug, raw_number)): Path<(String, String)>,
) -> Response {
    if !is_valid_slug(&slug) {
        let fields = BTreeMap::from([("slug".to_owned(), "invalid slug")]);
        let err = AppError::invalid("catalog.bad_slug", fields);
        return error_response(&err, &request_id.0, None);
    }
    let Some(number) = parse_chapter_number(&raw_number) else {
        let fields = BTreeMap::from([("number".to_owned(), "must be 1..=100000")]);
        let err = AppError::invalid("catalog.bad_chapter_number", fields);
        return error_response(&err, &request_id.0, None);
    };

    let Ok(mut conn) = state.db.pool().acquire().await else {
        let err = AppError::internal(anyhow::anyhow!("pool acquire failed"));
        return error_response(&err, &request_id.0, None);
    };
    let story_id = match story_id_by_slug(&mut conn, &slug).await {
        Ok(Some(id)) => id,
        Ok(None) => {
            let err = AppError::not_found("catalog.story_not_found");
            return error_response(&err, &request_id.0, Some(CACHE_NOT_FOUND));
        }
        Err(err) => return error_response(&err, &request_id.0, None),
    };
    let chapter = match public_chapter(&mut conn, story_id, number).await {
        Ok(Some(ch)) => ch,
        Ok(None) => {
            let err = AppError::not_found("catalog.chapter_not_found");
            return error_response(&err, &request_id.0, Some(CACHE_NOT_FOUND));
        }
        Err(err) => return error_response(&err, &request_id.0, None),
    };

    let body = json!({
        "id": chapter.id,
        "storyId": chapter.story_id,
        "storySlug": chapter.story_slug,
        "storyTitle": chapter.story_title,
        "number": chapter.number,
        "title": chapter.title,
        "publishedAt": chapter.published_at,
        "wordCount": chapter.word_count,
        "content": chapter.content,
        "prev": chapter.prev,
        "next": chapter.next,
    });
    let mut resp = (StatusCode::OK, Json(body)).into_response();
    if let Ok(val) = CACHE_OK.parse() {
        resp.headers_mut().insert(header::CACHE_CONTROL, val);
    }
    resp
}

#[must_use]
pub fn openapi() -> OpenApi {
    let op = OperationBuilder::new()
        .response(
            "200",
            ResponseBuilder::new()
                .description("Published chapter")
                .build(),
        )
        .response(
            "404",
            ResponseBuilder::new()
                .description("Story or chapter not found")
                .build(),
        )
        .response(
            "422",
            ResponseBuilder::new()
                .description("Invalid slug or chapter number")
                .build(),
        )
        .build();
    let item = PathItemBuilder::new()
        .operation(HttpMethod::Get, op)
        .build();
    let block_doc = ObjectBuilder::new()
        .schema_type(SchemaType::Type(Type::Object))
        .build();
    OpenApiBuilder::new()
        .paths(
            PathsBuilder::new()
                .path("/api/v1/stories/{slug}/chapters/{number}", item)
                .build(),
        )
        .components(Some(
            ComponentsBuilder::new()
                .schema("BlockDocument", block_doc)
                .build(),
        ))
        .build()
}

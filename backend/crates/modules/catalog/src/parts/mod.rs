//! Reference for the proof of the CT-01 pack. Never merged.

pub mod genres;
pub mod list;
pub mod story_page;

use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use kernel::{AppError, RequestId};
use platform::http::error_response;
use serde_json::Value;

pub const VISIBLE: &str =
    "s.review_state = 'approved' and s.published_chapter_count > 0 and s.deleted_at is null";

/// 200 for a minute, 404 and 410 for half a minute, everything else not at all.
pub fn answer(result: Result<Value, AppError>, request_id: &RequestId) -> Response {
    let (mut response, cache) = match result {
        Ok(body) => (
            axum::Json(body).into_response(),
            Some("public, s-maxage=60, stale-while-revalidate=300"),
        ),
        Err(err) => (
            error_response(&err, request_id),
            [404, 410]
                .contains(&err.status)
                .then_some("public, s-maxage=30"),
        ),
    };
    if let Some(cache) = cache {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    }
    response
}

//! `story_page` part: the public story and chapter pages. The two routes
//! of M0 keep their M0 answers byte for byte until CT-01 (CN-02); the
//! chapter list and the thread are declared only.

use std::collections::BTreeMap;

use axum::Json;
use axum::Router;
use axum::extract::{Extension, Path, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use kernel::{AppError, Block, BlockDocument, BlockType, Mark, MarkSpan, RequestId};
use platform::AppState;
use platform::http::error_response;

use crate::api::dto::{
    AuthorDto, ChapterDto, ChapterItemDto, ChapterListDto, ChapterRowDto, CoverDto, MilestoneDto,
    NameDto, StoryDto, ThreadDto,
};
use crate::api::{public_chapter, public_story_by_slug, story_id_by_slug};

pub(crate) fn valid_slug(slug: &str) -> bool {
    (1..=80).contains(&slug.len())
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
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
    Extension(request_id): Extension<RequestId>,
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
    match public_story_by_slug(&mut conn, &slug).await {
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

#[utoipa::path(
    get,
    path = "/api/v1/stories/{slug}/chapters",
    params(
        ("slug" = String, Path, description = "Story slug"),
        ("cursor" = Option<String>, Query, description = "Cursor"),
        ("limit" = Option<u32>, Query, description = "How many at most, 1000")
    ),
    responses(
        (status = 200, description = "The chapters of the story", body = ChapterListDto)
    )
)]
pub async fn list_chapters(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.story_page"), &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/stories/{slug}/thread",
    params(("slug" = String, Path, description = "Story slug")),
    responses(
        (status = 200, description = "Chapter count and milestones", body = ThreadDto)
    )
)]
pub async fn get_thread(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.story_page"), &request_id)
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
    Extension(request_id): Extension<RequestId>,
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
    let story_id = match story_id_by_slug(&mut conn, &slug).await {
        Ok(Some(id)) => id,
        Ok(None) => return not_found("catalog.story_not_found", &request_id),
        Err(err) => return error_response(&err, &request_id),
    };
    match public_chapter(&mut conn, story_id, number).await {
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
    paths(get_story, list_chapters, get_thread, get_chapter),
    components(schemas(
        StoryDto,
        AuthorDto,
        CoverDto,
        NameDto,
        ChapterItemDto,
        ChapterListDto,
        ChapterRowDto,
        ThreadDto,
        MilestoneDto,
        ChapterDto,
        BlockDocument,
        Block,
        MarkSpan,
        BlockType,
        Mark
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/stories/{slug}", get(get_story))
        .route("/stories/{slug}/chapters", get(list_chapters))
        .route("/stories/{slug}/thread", get(get_thread))
        .route("/stories/{slug}/chapters/{number}", get(get_chapter))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    /// CN-02 declared routes of this part answer 501 until built; the M0
    /// routes are documented. CT-01 replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = PartTest::new(routes, openapi).await;
        t.documented("GET", "/api/v1/stories/{slug}");
        t.declared("GET", "/api/v1/stories/{slug}/chapters").await;
        t.declared("GET", "/api/v1/stories/{slug}/thread").await;
        t.documented("GET", "/api/v1/stories/{slug}/chapters/{number}");
    }
}

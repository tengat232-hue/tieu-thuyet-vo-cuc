//! `read` part: reading comments, declared only (CN-03); CM-01 builds it.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::get;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::CommentState;
use crate::api::dto::{CommentCountsDto, CommentDto, CommentPageDto, CommentSort, PersonDto};

#[utoipa::path(
    get,
    path = "/api/v1/stories/{slug}/comments",
    params(("slug" = String, Path, description = "slug"), ("sort" = Option<CommentSort>, Query, description = "sort"), ("cursor" = Option<String>, Query, description = "cursor"), ("limit" = Option<u32>, Query, description = "limit")),
    responses((status = 200, description = "Comments of the story", body = CommentPageDto))
)]
pub async fn story_comments(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community.read"), &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/chapters/{id}/comments",
    params(("id" = Uuid, Path, description = "id"), ("paragraphId" = Option<String>, Query, description = "paragraphId"), ("sort" = Option<CommentSort>, Query, description = "sort"), ("cursor" = Option<String>, Query, description = "cursor"), ("limit" = Option<u32>, Query, description = "limit")),
    responses((status = 200, description = "Comments of the chapter", body = CommentPageDto))
)]
pub async fn chapter_comments(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community.read"), &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/comments/{id}/replies",
    params(("id" = Uuid, Path, description = "id"), ("cursor" = Option<String>, Query, description = "cursor"), ("limit" = Option<u32>, Query, description = "limit")),
    responses((status = 200, description = "Replies, oldest first", body = CommentPageDto))
)]
pub async fn comment_replies(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community.read"), &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/chapters/{id}/comment-counts",
    params(("id" = Uuid, Path, description = "id")),
    responses((status = 200, description = "Counts by paragraph", body = CommentCountsDto))
)]
pub async fn comment_counts(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community.read"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(story_comments, chapter_comments, comment_replies, comment_counts),
    components(schemas(
        CommentPageDto,
        CommentDto,
        PersonDto,
        CommentState,
        CommentCountsDto,
        CommentSort
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/stories/{id}/comments", get(story_comments))
        .route("/chapters/{id}/comments", get(chapter_comments))
        .route("/comments/{id}/replies", get(comment_replies))
        .route("/chapters/{id}/comment-counts", get(comment_counts))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "community",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    /// CN-03 declared routes of this part answer 501 until CM-01 builds
    /// them; it replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = PartTest::new(routes, openapi).await;
        t.declared("GET", "/api/v1/stories/{slug}/comments").await;
        t.declared("GET", "/api/v1/chapters/{id}/comments").await;
        t.declared("GET", "/api/v1/comments/{id}/replies").await;
        t.declared("GET", "/api/v1/chapters/{id}/comment-counts")
            .await;
    }
}

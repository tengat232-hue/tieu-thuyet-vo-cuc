//! `inbox` part: the author's comment inbox, declared only (CN-03); CM-01 builds it.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::get;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::CommentState;
use crate::api::dto::{
    CommentDto, PersonDto, StudioCommentDto, StudioCommentPageDto, StudioCommentStoryDto,
};

#[utoipa::path(
    get,
    path = "/api/v1/studio/comments",
    params(("storyId" = Option<Uuid>, Query, description = "storyId"), ("unanswered" = Option<bool>, Query, description = "unanswered"), ("cursor" = Option<String>, Query, description = "cursor"), ("limit" = Option<u32>, Query, description = "limit")),
    responses((status = 200, description = "Comments on the author's stories", body = StudioCommentPageDto))
)]
pub async fn studio_comments(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community.inbox"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(studio_comments),
    components(schemas(
        StudioCommentPageDto,
        StudioCommentDto,
        StudioCommentStoryDto,
        CommentDto,
        PersonDto,
        CommentState
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/studio/comments", get(studio_comments))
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
        t.declared("GET", "/api/v1/studio/comments").await;
    }
}

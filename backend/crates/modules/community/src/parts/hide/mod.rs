//! `hide` part: hiding comments, declared only (CN-03); CM-01 builds it.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::post;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{HideCommentRequest, HideReason};

#[utoipa::path(
    post,
    path = "/api/v1/comments/{id}/hide",
    params(("id" = Uuid, Path, description = "id")),
    request_body = HideCommentRequest,
    responses((status = 204, description = "Hidden"))
)]
pub async fn hide_comment(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community.hide"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/comments/{id}/restore",
    params(("id" = Uuid, Path, description = "id")),
    request_body = HideCommentRequest,
    responses((status = 204, description = "Restored"))
)]
pub async fn restore_comment(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community.hide"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(hide_comment, restore_comment),
    components(schemas(HideCommentRequest, HideReason))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/comments/{id}/hide", post(hide_comment))
        .route("/comments/{id}/restore", post(restore_comment))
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
        t.declared("POST", "/api/v1/comments/{id}/hide").await;
        t.declared("POST", "/api/v1/comments/{id}/restore").await;
    }
}

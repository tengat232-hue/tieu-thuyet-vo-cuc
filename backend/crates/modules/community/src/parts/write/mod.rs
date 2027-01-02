//! `write` part: writing comments, declared only (CN-03); CM-01 builds it.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{delete, patch, post};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::CommentState;
use crate::api::dto::{CommentDto, CreateCommentRequest, PatchCommentRequest, PersonDto};

#[utoipa::path(
    post,
    path = "/api/v1/comments",
    request_body = CreateCommentRequest,
    responses((status = 201, description = "The comment", body = CommentDto))
)]
pub async fn create_comment(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community.write"), &request_id)
}

#[utoipa::path(
    patch,
    path = "/api/v1/comments/{id}",
    params(("id" = Uuid, Path, description = "id")),
    request_body = PatchCommentRequest,
    responses((status = 200, description = "The comment", body = CommentDto))
)]
pub async fn patch_comment(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community.write"), &request_id)
}

#[utoipa::path(
    delete,
    path = "/api/v1/comments/{id}",
    params(("id" = Uuid, Path, description = "id")),
    responses((status = 204, description = "Deleted"))
)]
pub async fn delete_comment(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community.write"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(create_comment, patch_comment, delete_comment),
    components(schemas(
        CommentDto,
        PersonDto,
        CommentState,
        CreateCommentRequest,
        PatchCommentRequest
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/comments", post(create_comment))
        .route("/comments/{id}", patch(patch_comment))
        .route("/comments/{id}", delete(delete_comment))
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
        t.declared("POST", "/api/v1/comments").await;
        t.declared("PATCH", "/api/v1/comments/{id}").await;
        t.declared("DELETE", "/api/v1/comments/{id}").await;
    }
}

//! `follows` part: follows, declared only (CN-03); CM-02 builds it.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{delete, get, put};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::FollowStateDto;

#[utoipa::path(
    put,
    path = "/api/v1/stories/{id}/follow",
    params(("id" = Uuid, Path, description = "id")),
    responses((status = 204, description = "Following"))
)]
pub async fn put_story_follow(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community.follows"), &request_id)
}

#[utoipa::path(
    delete,
    path = "/api/v1/stories/{id}/follow",
    params(("id" = Uuid, Path, description = "id")),
    responses((status = 204, description = "Not following"))
)]
pub async fn delete_story_follow(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community.follows"), &request_id)
}

#[utoipa::path(
    put,
    path = "/api/v1/authors/{id}/follow",
    params(("id" = Uuid, Path, description = "id")),
    responses((status = 204, description = "Following"))
)]
pub async fn put_author_follow(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community.follows"), &request_id)
}

#[utoipa::path(
    delete,
    path = "/api/v1/authors/{id}/follow",
    params(("id" = Uuid, Path, description = "id")),
    responses((status = 204, description = "Not following"))
)]
pub async fn delete_author_follow(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community.follows"), &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/authors/{id}/follow",
    params(("id" = Uuid, Path, description = "id")),
    responses((status = 200, description = "Whether the reader follows", body = FollowStateDto))
)]
pub async fn author_follow_state(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community.follows"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        put_story_follow,
        delete_story_follow,
        put_author_follow,
        delete_author_follow,
        author_follow_state
    ),
    components(schemas(FollowStateDto))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/stories/{id}/follow", put(put_story_follow))
        .route("/stories/{id}/follow", delete(delete_story_follow))
        .route("/authors/{id}/follow", put(put_author_follow))
        .route("/authors/{id}/follow", delete(delete_author_follow))
        .route("/authors/{id}/follow", get(author_follow_state))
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

    /// CN-03 declared routes of this part answer 501 until CM-02 builds
    /// them; it replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = PartTest::new(routes, openapi).await;
        t.declared("PUT", "/api/v1/stories/{id}/follow").await;
        t.declared("DELETE", "/api/v1/stories/{id}/follow").await;
        t.declared("PUT", "/api/v1/authors/{id}/follow").await;
        t.declared("DELETE", "/api/v1/authors/{id}/follow").await;
        t.declared("GET", "/api/v1/authors/{id}/follow").await;
    }
}

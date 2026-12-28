//! `progress` part: Reading progress, declared only (CN-02); LB-01 builds it.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{post, put};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{
    MergeProgressItem, MergeProgressRequest, MergeProgressResponse, PutProgressRequest,
};

#[utoipa::path(
    put,
    path = "/api/v1/me/progress/{storyId}",
    params(("storyId" = Uuid, Path, description = "Story id")),
    request_body = PutProgressRequest,
    responses((status = 204, description = "Saved"))
)]
pub async fn put_progress(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("library.progress"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/me/progress/merge",
    request_body = MergeProgressRequest,
    responses((status = 200, description = "Merged", body = MergeProgressResponse))
)]
pub async fn merge_progress(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("library.progress"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(put_progress, merge_progress),
    components(schemas(
        PutProgressRequest,
        MergeProgressRequest,
        MergeProgressItem,
        MergeProgressResponse
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/me/progress/{storyId}", put(put_progress))
        .route("/me/progress/merge", post(merge_progress))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "library",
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

    /// CN-02 declared routes of this part answer 501 until built; LB-01
    /// replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = PartTest::new(routes, openapi).await;
        t.declared("PUT", "/api/v1/me/progress/{storyId}").await;
        t.declared("POST", "/api/v1/me/progress/merge").await;
    }
}

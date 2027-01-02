//! `ratings` part: ratings, declared only (CN-03); CM-02 builds it.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{delete, put};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::RatingRequest;

#[utoipa::path(
    put,
    path = "/api/v1/stories/{id}/rating",
    params(("id" = Uuid, Path, description = "id")),
    request_body = RatingRequest,
    responses((status = 204, description = "Saved"))
)]
pub async fn put_rating(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community.ratings"), &request_id)
}

#[utoipa::path(
    delete,
    path = "/api/v1/stories/{id}/rating",
    params(("id" = Uuid, Path, description = "id")),
    responses((status = 204, description = "Removed"))
)]
pub async fn delete_rating(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community.ratings"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(put_rating, delete_rating), components(schemas(RatingRequest)))]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/stories/{id}/rating", put(put_rating))
        .route("/stories/{id}/rating", delete(delete_rating))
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
        t.declared("PUT", "/api/v1/stories/{id}/rating").await;
        t.declared("DELETE", "/api/v1/stories/{id}/rating").await;
    }
}

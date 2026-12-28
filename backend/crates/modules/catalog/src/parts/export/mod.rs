//! `export` part: Exporting a story, declared only (CN-02); MD-02 builds it.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{get};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

#[utoipa::path(
    get,
    path = "/api/v1/studio/stories/{id}/export",
    params(("id" = Uuid, Path, description = "Id"), ("format" = String, Query, description = "txt, md or epub")),
    responses((status = 200, description = "The file", content_type = "application/octet-stream", body = Vec<u8>))
)]
pub async fn export_story(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.export"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(export_story),
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/studio/stories/{id}/export", get(export_story))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "catalog",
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

    /// CN-02 declared routes of this part answer 501 until built; a later
    /// module replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = PartTest::new(routes, openapi).await;
        t.declared("GET", "/api/v1/studio/stories/{id}/export").await;
    }
}

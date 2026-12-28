//! `import` part: Importing a book file, declared only (CN-02); MD-02 builds it.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{get, post};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{
    ImportAcceptedDto, ImportConfirmRequest, ImportCreatedDto, ImportPreviewChapterDto,
    ImportPreviewDto, ImportStateDto,
};

#[utoipa::path(
    post,
    path = "/api/v1/studio/stories/{id}/import",
    params(("id" = Uuid, Path, description = "Id"), ("preview" = Option<String>, Query, description = "Preview the file"), ("confirm" = Option<String>, Query, description = "Confirm the preview")),
    request_body(content((ImportConfirmRequest = "application/json"), (Vec<u8> = "application/octet-stream"))),
    responses((status = 201, description = "Chapters created", body = ImportCreatedDto), (status = 202, description = "Preview is being made", body = ImportAcceptedDto))
)]
pub async fn import_story(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.import"), &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/studio/imports/{importId}",
    params(("importId" = Uuid, Path, description = "Import id")),
    responses((status = 200, description = "The state of the import", body = ImportStateDto))
)]
pub async fn get_import(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.import"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(import_story, get_import),
    components(schemas(
        ImportConfirmRequest,
        ImportCreatedDto,
        ImportAcceptedDto,
        ImportStateDto,
        ImportPreviewDto,
        ImportPreviewChapterDto
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/studio/stories/{id}/import", post(import_story))
        .route("/studio/imports/{importId}", get(get_import))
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
        t.declared("POST", "/api/v1/studio/stories/{id}/import")
            .await;
        t.declared("GET", "/api/v1/studio/imports/{importId}").await;
    }
}

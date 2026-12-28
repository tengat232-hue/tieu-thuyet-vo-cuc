//! `drafts` part: Draft order and autosave, declared only (CN-02); CT-03 builds them.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{patch, put};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{
    NewBlockIdDto, OrderChapterRequest, PatchChapterRequest, PatchChapterResponse,
};
use kernel::{Block, BlockDocument, BlockType, Mark, MarkSpan};

#[utoipa::path(
    put,
    path = "/api/v1/studio/stories/{id}/chapters/order",
    params(("id" = Uuid, Path, description = "Id")),
    request_body = OrderChapterRequest,
    responses((status = 204, description = "Moved"))
)]
pub async fn order_drafts(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.drafts"), &request_id)
}

#[utoipa::path(
    patch,
    path = "/api/v1/studio/chapters/{id}",
    params(("id" = Uuid, Path, description = "Id"), ("If-Match" = String, Header, description = "The version that was read")),
    request_body = PatchChapterRequest,
    responses((status = 200, description = "Saved", body = PatchChapterResponse))
)]
pub async fn patch_studio_chapter(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.drafts"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(order_drafts, patch_studio_chapter),
    components(schemas(
        OrderChapterRequest,
        PatchChapterRequest,
        PatchChapterResponse,
        NewBlockIdDto,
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
        .route("/studio/stories/{id}/chapters/order", put(order_drafts))
        .route("/studio/chapters/{id}", patch(patch_studio_chapter))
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
        t.declared("PUT", "/api/v1/studio/stories/{id}/chapters/order")
            .await;
        t.declared("PATCH", "/api/v1/studio/chapters/{id}").await;
    }
}

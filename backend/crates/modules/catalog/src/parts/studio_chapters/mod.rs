//! `studio_chapters` part: Studio chapters, declared only (CN-02); CT-03 builds them. Foreign chapters answer 404.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{delete, get, post};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{
    CreateChapterRequest, StudioChapterDto, StudioChapterListDto, StudioChapterRowDto,
};
use kernel::{Block, BlockDocument, BlockType, Mark, MarkSpan};

#[utoipa::path(
    get,
    path = "/api/v1/studio/stories/{id}/chapters",
    params(("id" = Uuid, Path, description = "Id"), ("state" = Option<String>, Query, description = "draft or published"), ("cursor" = Option<String>, Query, description = "Cursor"), ("limit" = Option<u32>, Query, description = "How many at most")),
    responses((status = 200, description = "The chapters", body = StudioChapterListDto))
)]
pub async fn list_studio_chapters(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.studio_chapters"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/studio/stories/{id}/chapters",
    params(("id" = Uuid, Path, description = "Id")),
    request_body = CreateChapterRequest,
    responses((status = 201, description = "The new chapter", body = StudioChapterDto))
)]
pub async fn create_studio_chapter(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.studio_chapters"), &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/studio/chapters/{id}",
    params(("id" = Uuid, Path, description = "Id")),
    responses((status = 200, description = "The chapter, with an ETag", body = StudioChapterDto))
)]
pub async fn get_studio_chapter(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.studio_chapters"), &request_id)
}

#[utoipa::path(
    delete,
    path = "/api/v1/studio/chapters/{id}",
    params(("id" = Uuid, Path, description = "Id")),
    responses((status = 204, description = "Deleted"))
)]
pub async fn delete_studio_chapter(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.studio_chapters"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        list_studio_chapters,
        create_studio_chapter,
        get_studio_chapter,
        delete_studio_chapter
    ),
    components(schemas(
        StudioChapterListDto,
        StudioChapterRowDto,
        CreateChapterRequest,
        StudioChapterDto,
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
        .route("/studio/stories/{id}/chapters", get(list_studio_chapters))
        .route("/studio/stories/{id}/chapters", post(create_studio_chapter))
        .route("/studio/chapters/{id}", get(get_studio_chapter))
        .route("/studio/chapters/{id}", delete(delete_studio_chapter))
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
        t.declared("GET", "/api/v1/studio/stories/{id}/chapters")
            .await;
        t.declared("POST", "/api/v1/studio/stories/{id}/chapters")
            .await;
        t.declared("GET", "/api/v1/studio/chapters/{id}").await;
        t.declared("DELETE", "/api/v1/studio/chapters/{id}").await;
    }
}

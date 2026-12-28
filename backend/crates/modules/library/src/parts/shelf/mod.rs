//! `shelf` part: The bookshelf, declared only (CN-02); LB-01 builds it.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{delete, get, put};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{PutLibraryRequest, RecentShelfDto, ShelfItemDto, ShelfListDto};
use catalog::api::dto::{AuthorDto, CoverDto, ListedStoryDto};

#[utoipa::path(
    get,
    path = "/api/v1/me/library",
    params(("shelf" = Option<String>, Query, description = "reading, favorite or history"), ("q" = Option<String>, Query, description = "Search"), ("sort" = Option<String>, Query, description = "recent, nearly_finished or title"), ("cursor" = Option<String>, Query, description = "Cursor")),
    responses((status = 200, description = "The shelf", body = ShelfListDto))
)]
pub async fn list_library(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("library.shelf"), &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/me/library/recent",
    responses((status = 200, description = "The living shelf, at most 5", body = RecentShelfDto))
)]
pub async fn recent_library(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("library.shelf"), &request_id)
}

#[utoipa::path(
    put,
    path = "/api/v1/me/library/{storyId}",
    params(("storyId" = Uuid, Path, description = "Story id")),
    request_body = PutLibraryRequest,
    responses((status = 204, description = "Saved"))
)]
pub async fn put_library(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("library.shelf"), &request_id)
}

#[utoipa::path(
    delete,
    path = "/api/v1/me/library/{storyId}",
    params(("storyId" = Uuid, Path, description = "Story id")),
    responses((status = 204, description = "Removed"))
)]
pub async fn delete_library(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("library.shelf"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_library, recent_library, put_library, delete_library),
    components(schemas(
        ShelfListDto,
        ShelfItemDto,
        RecentShelfDto,
        PutLibraryRequest,
        ListedStoryDto,
        AuthorDto,
        CoverDto
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/me/library", get(list_library))
        .route("/me/library/recent", get(recent_library))
        .route("/me/library/{storyId}", put(put_library))
        .route("/me/library/{storyId}", delete(delete_library))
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
        t.declared("GET", "/api/v1/me/library").await;
        t.declared("GET", "/api/v1/me/library/recent").await;
        t.declared("PUT", "/api/v1/me/library/{storyId}").await;
        t.declared("DELETE", "/api/v1/me/library/{storyId}").await;
    }
}

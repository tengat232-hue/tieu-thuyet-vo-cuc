//! `bookmarks` part: Bookmarks, declared only (CN-02); LB-01 builds them.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{delete, get, post};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{
    BookmarkDto, BookmarkListDto, BookmarkStoryDto, CreateBookmarkRequest, CreateBookmarkResponse,
};

#[utoipa::path(
    get,
    path = "/api/v1/me/bookmarks",
    params(("cursor" = Option<String>, Query, description = "Cursor")),
    responses((status = 200, description = "My bookmarks", body = BookmarkListDto))
)]
pub async fn list_bookmarks(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("library.bookmarks"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/me/bookmarks",
    request_body = CreateBookmarkRequest,
    responses((status = 200, description = "The bookmark", body = CreateBookmarkResponse))
)]
pub async fn create_bookmark(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("library.bookmarks"), &request_id)
}

#[utoipa::path(
    delete,
    path = "/api/v1/me/bookmarks/{id}",
    params(("id" = Uuid, Path, description = "Bookmark id")),
    responses((status = 204, description = "Deleted"))
)]
pub async fn delete_bookmark(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("library.bookmarks"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_bookmarks, create_bookmark, delete_bookmark),
    components(schemas(
        BookmarkListDto,
        BookmarkDto,
        BookmarkStoryDto,
        CreateBookmarkRequest,
        CreateBookmarkResponse
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/me/bookmarks", get(list_bookmarks))
        .route("/me/bookmarks", post(create_bookmark))
        .route("/me/bookmarks/{id}", delete(delete_bookmark))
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
        t.declared("GET", "/api/v1/me/bookmarks").await;
        t.declared("POST", "/api/v1/me/bookmarks").await;
        t.declared("DELETE", "/api/v1/me/bookmarks/{id}").await;
    }
}

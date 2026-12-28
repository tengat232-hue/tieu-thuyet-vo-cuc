//! `genres` part: Genres and popular tags, declared only (CN-02); CT-01 builds them.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{get};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{GenreListDto, GenreDto, GenreChildDto, TagListDto, TagDto};

#[utoipa::path(
    get,
    path = "/api/v1/genres",
    responses((status = 200, description = "The genre tree", body = GenreListDto))
)]
pub async fn list_genres(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.genres"), &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/tags/popular",
    responses((status = 200, description = "Popular tags", body = TagListDto))
)]
pub async fn popular_tags(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.genres"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_genres, popular_tags),
    components(schemas(GenreListDto, GenreDto, GenreChildDto, TagListDto, TagDto))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/genres", get(list_genres))
        .route("/tags/popular", get(popular_tags))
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
        t.declared("GET", "/api/v1/genres").await;
        t.declared("GET", "/api/v1/tags/popular").await;
    }
}

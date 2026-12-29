//! `author` part: The public author page and the author profile, declared only (CN-02); CT-02 builds them.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{get, post};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{
    AuthorDto, AuthorPageDto, AuthorProfileDto, AuthorProfileRequest, CardPageDto, CoverDto,
    ListedStoryDto,
};

#[utoipa::path(
    get,
    path = "/api/v1/authors/{handle}",
    params(("handle" = String, Path, description = "Author handle"), ("cursor" = Option<String>, Query, description = "Cursor")),
    responses((status = 200, description = "The author and their stories", body = AuthorPageDto))
)]
pub async fn get_author(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.author"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/studio/author-profile",
    request_body = AuthorProfileRequest,
    responses((status = 200, description = "The profile that was there", body = AuthorProfileDto), (status = 201, description = "The new profile", body = AuthorProfileDto))
)]
pub async fn create_author_profile(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.author"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(get_author, create_author_profile),
    components(schemas(
        AuthorPageDto,
        CardPageDto,
        ListedStoryDto,
        AuthorDto,
        CoverDto,
        AuthorProfileRequest,
        AuthorProfileDto
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/authors/{handle}", get(get_author))
        .route("/studio/author-profile", post(create_author_profile))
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
        t.declared("GET", "/api/v1/authors/{handle}").await;
        t.declared("POST", "/api/v1/studio/author-profile").await;
    }
}

//! `studio_story` part: Studio stories, declared only (CN-02); CT-02 builds them. Foreign stories answer 404.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{delete, get, patch, post};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{
    CoverDto, CreateStoryRequest, PatchStoryRequest, StudioMilestoneDto, StudioStoryDto,
    StudioStoryListDto, SubmitResponse,
};

#[utoipa::path(
    get,
    path = "/api/v1/studio/stories",
    params(("cursor" = Option<String>, Query, description = "Cursor")),
    responses((status = 200, description = "My stories", body = StudioStoryListDto))
)]
pub async fn list_studio_stories(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.studio_story"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/studio/stories",
    request_body = CreateStoryRequest,
    responses((status = 201, description = "The new story", body = StudioStoryDto))
)]
pub async fn create_studio_story(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.studio_story"), &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/studio/stories/{id}",
    params(("id" = Uuid, Path, description = "Id")),
    responses((status = 200, description = "The story, with an ETag", body = StudioStoryDto))
)]
pub async fn get_studio_story(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.studio_story"), &request_id)
}

#[utoipa::path(
    patch,
    path = "/api/v1/studio/stories/{id}",
    params(("id" = Uuid, Path, description = "Id"), ("If-Match" = String, Header, description = "The version that was read")),
    request_body = PatchStoryRequest,
    responses((status = 200, description = "The story", body = StudioStoryDto))
)]
pub async fn patch_studio_story(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.studio_story"), &request_id)
}

#[utoipa::path(
    delete,
    path = "/api/v1/studio/stories/{id}",
    params(("id" = Uuid, Path, description = "Id")),
    responses((status = 204, description = "Deleted"))
)]
pub async fn delete_studio_story(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.studio_story"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/studio/stories/{id}/submit",
    params(("id" = Uuid, Path, description = "Id")),
    responses((status = 200, description = "Where the story stands", body = SubmitResponse))
)]
pub async fn submit_studio_story(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.studio_story"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        list_studio_stories,
        create_studio_story,
        get_studio_story,
        patch_studio_story,
        delete_studio_story,
        submit_studio_story
    ),
    components(schemas(
        StudioStoryListDto,
        StudioStoryDto,
        CoverDto,
        StudioMilestoneDto,
        CreateStoryRequest,
        PatchStoryRequest,
        SubmitResponse
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/studio/stories", get(list_studio_stories))
        .route("/studio/stories", post(create_studio_story))
        .route("/studio/stories/{id}", get(get_studio_story))
        .route("/studio/stories/{id}", patch(patch_studio_story))
        .route("/studio/stories/{id}", delete(delete_studio_story))
        .route("/studio/stories/{id}/submit", post(submit_studio_story))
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
        t.declared("GET", "/api/v1/studio/stories").await;
        t.declared("POST", "/api/v1/studio/stories").await;
        t.declared("GET", "/api/v1/studio/stories/{id}").await;
        t.declared("PATCH", "/api/v1/studio/stories/{id}").await;
        t.declared("DELETE", "/api/v1/studio/stories/{id}").await;
        t.declared("POST", "/api/v1/studio/stories/{id}/submit")
            .await;
    }
}

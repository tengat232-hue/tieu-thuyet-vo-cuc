//! Reference for the proof of the CN-03 pack: declared routes. Never merged.
#![allow(dead_code, clippy::pedantic)]

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::get;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};
use utoipa::ToSchema;

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct StoryStateGetMeStoryStateStoryIdAnswer {
    pub in_reading: bool,
    pub is_favorite: bool,
    pub following: bool,
    pub following_author: bool,
    #[schema(required = true)]
    pub my_rating: Option<i32>,
    #[schema(required = true)]
    pub chapter_number: Option<i32>,
    #[schema(required = true)]
    pub paragraph_id: Option<String>,
    pub read_bitmap: String,
}

#[utoipa::path(
    get,
    path = "/api/v1/me/story-state/{storyId}",
    responses((status = 200, body = StoryStateGetMeStoryStateStoryIdAnswer))
)]
pub async fn get_me_story_state_story_id(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("library.story_state"), &id)
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(get_me_story_state_story_id,))]
struct Api;

fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route(
        "/me/story-state/{storyId}",
        get(get_me_story_state_story_id),
    )
}

pub const fn module() -> ModuleDef {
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

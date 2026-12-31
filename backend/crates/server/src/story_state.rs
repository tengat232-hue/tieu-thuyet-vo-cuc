//! Per-story state for the signed-in reader (CN-03 declared, LB-01
//! builds it): it joins library and community, so it stands in `server`
//! as a part named `library`, right after the parts of `library`.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::get;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// What the reader has on this story: shelf, follows, rating, progress
/// and the read bitmap (base64; bit `n` = chapter `n` read).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StoryStateDto {
    #[serde(flatten)]
    pub shelf: ShelfFlagsDto,
    pub following: bool,
    pub following_author: bool,
    #[schema(required = true)]
    pub my_rating: Option<u32>,
    #[schema(required = true)]
    pub chapter_number: Option<u32>,
    #[schema(required = true)]
    pub paragraph_id: Option<String>,
    pub read_bitmap: String,
}

/// The shelf flags of the story.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ShelfFlagsDto {
    pub in_reading: bool,
    pub is_favorite: bool,
}

#[utoipa::path(
    get,
    path = "/api/v1/me/story-state/{storyId}",
    params(("storyId" = Uuid, Path, description = "Story id")),
    responses((status = 200, description = "The reader's state on the story", body = StoryStateDto))
)]
pub async fn story_state(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("library.story_state"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(story_state), components(schemas(StoryStateDto, ShelfFlagsDto)))]
struct Api;

fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/me/story-state/{storyId}", get(story_state))
}

fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

/// The declared route, as a part of `library` (CN-03).
#[must_use]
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

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;

    use super::*;

    /// CN-03 declared route answers 501 until LB-01 builds it, and the
    /// document names it.
    #[tokio::test]
    async fn declared_route_answers_not_built() {
        let response = story_state(Extension(RequestId("cn03-test".to_owned()))).await;
        assert_eq!(response.status(), StatusCode::NOT_IMPLEMENTED);
        let document = serde_json::to_value(openapi()).expect("the document is JSON");
        assert!(
            document["paths"]["/api/v1/me/story-state/{storyId}"]["get"].is_object(),
            "the route is documented"
        );
        assert_eq!(module().name, "library");
    }
}

//! Per-story state for the signed-in reader (CN-03 declared, LB-01
//! built): it joins library and community, so it stands in `server`
//! as a part named `library`, right after the parts of `library`.

use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use kernel::{AppError, StoryId, UserId};
use platform::access::Session;
use platform::http::error_response;
use platform::{AppState, ModuleDef};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

/// What the reader has on this story: shelf, follows, rating, progress
/// and the read bitmap (base64; bit `n - 1` = chapter `n` read).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StoryStateDto {
    #[serde(flatten)]
    pub shelf: ShelfFlagsDto,
    pub following: bool,
    pub following_author: bool,
    #[schema(required = true)]
    #[serde(skip_serializing_if = "Option::is_none")]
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
pub async fn story_state(
    State(state): State<AppState>,
    Session(person): Session,
    Path(story): Path<Uuid>,
) -> Response {
    match read(&state, person.id, StoryId::from_uuid(story)).await {
        Ok(body) => Json(body).into_response(),
        Err(error) => error_response(&error, &person.ctx.request_id),
    }
}

/// Both facades, one after the other on one connection.
async fn read(state: &AppState, user: UserId, story: StoryId) -> Result<StoryStateDto, AppError> {
    let mut conn = state.db.acquire().await?;
    let mine = library::api::story_state(&mut conn, user, story).await?;
    let ours = community::api::my_state(&mut conn, user, story).await?;
    Ok(StoryStateDto {
        shelf: ShelfFlagsDto {
            in_reading: mine.in_reading,
            is_favorite: mine.is_favorite,
        },
        following: ours.following,
        following_author: ours.following_author,
        my_rating: ours.my_rating.map(u32::from),
        chapter_number: mine.chapter_number,
        paragraph_id: mine.paragraph_id.map(|id| id.as_str().to_owned()),
        read_bitmap: STANDARD.encode(mine.read_bitmap),
    })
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
    use super::*;

    /// The document names the route (CN-03).
    #[test]
    fn route_is_documented() {
        let document = serde_json::to_value(openapi()).expect("the document is JSON");
        assert!(
            document["paths"]["/api/v1/me/story-state/{storyId}"]["get"].is_object(),
            "the route is documented"
        );
        assert_eq!(module().name, "library");
    }
}

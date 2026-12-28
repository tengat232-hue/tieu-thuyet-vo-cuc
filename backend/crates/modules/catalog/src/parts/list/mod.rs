//! `list` part: `GET /stories` (M0-35). The document already names the
//! filters of Release 1 (CN-02); until CT-01 the answer is the M0 one,
//! the 20 stories updated last, whatever the parameters say.

use std::collections::HashMap;

use axum::Router;
use axum::extract::{Query, State};
use axum::response::Response;
use axum::routing::get;
use kernel::RequestId;
use platform::AppState;

use super::answer;
use crate::api::dto::{AuthorDto, CoverDto, ListedStoryDto, StoryListDto};

pub mod logic;

#[utoipa::path(
    get,
    path = "/api/v1/stories",
    params(
        ("genre" = Option<String>, Query, description = "Genre slug"),
        ("tag" = Option<String>, Query, description = "Tag slug"),
        ("progress" = Option<String>, Query, description = "ongoing, completed or hiatus"),
        ("length" = Option<String>, Query, description = "short, medium or long"),
        ("sort" = Option<String>, Query, description = "updated, reads, rating or new"),
        ("cursor" = Option<String>, Query, description = "Cursor"),
        ("limit" = Option<u32>, Query, description = "How many at most")
    ),
    responses(
        (status = 200, description = "The public stories updated last, newest first", body = StoryListDto)
    )
)]
pub async fn list_stories(
    State(state): State<AppState>,
    axum::Extension(request_id): axum::Extension<RequestId>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    answer(logic::page(&state, &query).await, &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_stories),
    components(schemas(StoryListDto, ListedStoryDto, AuthorDto, CoverDto))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/stories", get(list_stories))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    /// The M0 route of this part is built; CT-01 replaces this line when
    /// it builds the filters.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = PartTest::new(routes, openapi).await;
        t.documented("GET", "/api/v1/stories");
    }
}

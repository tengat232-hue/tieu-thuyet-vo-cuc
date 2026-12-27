//! Catalog HTTP routes.

pub mod chapters;
pub mod declared;
pub mod stories;

use axum::Router;
use platform::AppState;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    declared::routes(router)
        .route("/stories", axum::routing::get(stories::list_stories))
        .route("/stories/{slug}", axum::routing::get(stories::get_story))
        .route(
            "/stories/{slug}/chapters/{number}",
            axum::routing::get(chapters::get_chapter),
        )
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = stories::openapi();
    doc.merge(chapters::openapi());
    doc.merge(declared::openapi());
    doc
}

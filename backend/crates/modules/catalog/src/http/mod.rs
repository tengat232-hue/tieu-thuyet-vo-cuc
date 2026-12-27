//! Catalog HTTP routes.

pub mod chapters;
pub mod demo;
pub mod stories;

use axum::Router;
use axum::routing::{get, patch, post};
use platform::AppState;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/stories", get(stories::list_stories))
        .route("/stories/{slug}", get(stories::get_story))
        .route(
            "/stories/{slug}/chapters/{number}",
            get(chapters::get_chapter),
        )
        .route("/genres", get(demo::list_genres))
        .route("/catalog/stories", get(demo::catalog_stories))
        .route("/search", get(demo::search))
        .route("/covers/{id}", get(demo::get_cover))
        .route(
            "/studio/stories",
            get(demo::my_stories).post(demo::create_story),
        )
        .route("/studio/stories/{id}", patch(demo::update_story))
        .route("/studio/stories/{id}/cover", post(demo::upload_cover))
        .route(
            "/studio/stories/{id}/chapters",
            get(demo::my_chapters).post(demo::create_chapter),
        )
        .route("/studio/chapters/{id}", patch(demo::update_chapter))
        .route("/studio/chapters/{id}/publish", post(demo::publish_chapter))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = stories::openapi();
    doc.merge(chapters::openapi());
    doc.merge(demo::openapi());
    doc
}

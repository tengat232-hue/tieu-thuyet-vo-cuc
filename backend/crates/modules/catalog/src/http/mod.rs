//! Catalog HTTP routes and `OpenAPI` spec (M0-09 verify stub, DO NOT MERGE).

mod chapters;

use axum::Router;
use axum::routing::get;
use platform::AppState;
use utoipa::openapi::OpenApi;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route(
        "/stories/{slug}/chapters/{number}",
        get(chapters::get_chapter),
    )
}

#[must_use]
pub fn openapi() -> OpenApi {
    chapters::openapi()
}

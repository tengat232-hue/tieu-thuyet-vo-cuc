//! Stats HTTP routes and `OpenAPI` spec (M0-31 verify stub, DO NOT MERGE).

mod reads;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::post;
use platform::AppState;
use utoipa::openapi::OpenApi;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route(
        "/reads",
        post(reads::post_read).layer(DefaultBodyLimit::max(1024)),
    )
}

#[must_use]
pub fn openapi() -> OpenApi {
    reads::openapi()
}

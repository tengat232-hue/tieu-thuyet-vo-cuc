//! Stats HTTP routes.

pub mod reads;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::post;
use platform::AppState;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route(
        "/reads",
        post(reads::post_read).layer(DefaultBodyLimit::max(reads::BODY_LIMIT)),
    )
}

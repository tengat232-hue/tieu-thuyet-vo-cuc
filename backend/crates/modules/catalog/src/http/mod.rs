//! Catalog HTTP routes.

pub mod stories;

use axum::Router;
use platform::AppState;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/stories/{slug}", axum::routing::get(stories::get_story))
}

//! The place for the session (PL-02): outermost of the layers around `/api/v1`.
//! ID-01 fills it; the logic lives in `identity`, whose tests judge it.

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use platform::AppState;

/// Puts the `Actor` into the request. If the request already has an
/// `Actor`, this layer leaves it alone: only code in this process can
/// put one there.
pub async fn layer(State(state): State<AppState>, request: Request, next: Next) -> Response {
    identity::api::session_layer(State(state), request, next).await
}

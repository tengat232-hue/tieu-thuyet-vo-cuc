//! The session of a request: outermost of the layers around `/api/v1`. `identity` has the logic.

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use platform::AppState;

pub async fn layer(state: State<AppState>, request: Request, next: Next) -> Response {
    identity::api::session_layer(state, request, next).await
}

//! The session layer (ID-01; Release 0.9 step 3): outermost of the layers
//! around `/api/v1`. Reads the session cookie, puts the `Actor` into the
//! request; one that is already there stays (only code in this process can
//! put one there). No cookie, unknown or expired token: a guest.
//!
//! A database error never turns a user into a guest silently for unsafe
//! methods (ID-01): those answer 503. Safe methods continue as guest.

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use kernel::{Actor, AppError, RequestId};
use platform::AppState;
use platform::http::error_response;

pub async fn layer(State(state): State<AppState>, mut request: Request, next: Next) -> Response {
    if request.extensions().get::<Actor>().is_none()
        && let Some(token) = identity::api::accounts::session_token(&state, request.headers())
    {
        match identity::api::actor_from_session(&state, &token).await {
            Ok(Some(actor)) => {
                request.extensions_mut().insert(actor);
            }
            Ok(None) => {}
            Err(err) => {
                if !request.method().is_safe() {
                    let request_id = request
                        .extensions()
                        .get::<RequestId>()
                        .cloned()
                        .unwrap_or_else(|| RequestId(String::new()));
                    let unavailable = AppError {
                        status: 503,
                        ..AppError::forbidden("server.not_ready")
                    };
                    tracing::error!(code = err.code, "session lookup failed");
                    return error_response(&unavailable, &request_id);
                }
            }
        }
    }
    next.run(request).await
}

//! The session of a request (reference for ID-01): outermost of the layers around `/api/v1`.

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use identity::api::{SessionToken, cookie, session_actor};
use kernel::Actor;
use platform::AppState;
use platform::http::{error_response, request_id};

/// If the request already has an `Actor`, this layer leaves it alone: only code in this
/// process can put one there.
pub async fn layer(State(state): State<AppState>, mut request: Request, next: Next) -> Response {
    if request.extensions().get::<Actor>().is_none()
        && let Some(token) = cookie(request.headers(), "__Host-vc_session")
    {
        let is_unsafe = !request.method().is_safe();
        match session_actor(&state, &SessionToken(token), is_unsafe).await {
            Ok(Some(actor)) => {
                request.extensions_mut().insert(actor);
            }
            Ok(None) => {}
            Err(error) => return error_response(&error, &request_id(request.extensions())),
        }
    }
    next.run(request).await
}

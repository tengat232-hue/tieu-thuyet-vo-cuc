//! The place for the session (PL-02): outermost of the layers around `/api/v1`.

use axum::extract::Request;
use axum::middleware::Next;
use axum::response::Response;

/// Passes the request on; ID-01 fills it. Until then nobody is logged in.
///
/// If the request already has an `Actor`, this layer leaves it alone, also later: only code
/// in this process can put one there.
pub async fn layer(request: Request, next: Next) -> Response {
    next.run(request).await
}

//! `deletion` part: routes declared only (CN-01); ID-01/02/03 build them.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::delete;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::DeleteMeRequest;

#[utoipa::path(
    delete,
    path = "/api/v1/me",
    request_body = DeleteMeRequest,
    responses((status = 202, description = "Declared, not built"))
)]
pub async fn delete_me(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.deletion"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(delete_me), components(schemas(DeleteMeRequest)))]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/me", delete(delete_me))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "identity",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

//! `audit_list` part: the audit route, declared only (ID-03 builds it).

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::get;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{AuditActorDto, AuditItemDto, AuditPageDto};

#[utoipa::path(
    get,
    path = "/api/v1/admin/audit",
    params(
        ("actor" = Option<String>, Query, description = "Actor id"),
        ("action" = Option<String>, Query, description = "Action"),
        ("target" = Option<String>, Query, description = "Target"),
        ("from" = Option<String>, Query, description = "From time"),
        ("to" = Option<String>, Query, description = "To time"),
        ("cursor" = Option<String>, Query, description = "Cursor")
    ),
    responses((status = 200, description = "Audit rows", body = AuditPageDto))
)]
pub async fn list_audit(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("governance.audit_list"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_audit),
    components(schemas(AuditPageDto, AuditItemDto, AuditActorDto))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/admin/audit", get(list_audit))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "governance",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

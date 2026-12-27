//! `admin_users` part: routes declared only (CN-01); ID-01/02/03 build them.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{get, put};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{AdminUserDto, AdminUserItemDto, AdminUserPageDto, PutRolesRequest};

#[utoipa::path(
    get,
    path = "/api/v1/admin/users",
    params(("q" = Option<String>, Query, description = "Search"), ("cursor" = Option<String>, Query, description = "Cursor")),
    responses((status = 200, description = "Declared, not built", body = AdminUserPageDto))
)]
pub async fn list_users(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.admin_users"), &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/users/{id}",
    params(("id" = String, Path, description = "User id")),
    responses((status = 200, description = "Declared, not built", body = AdminUserDto))
)]
pub async fn get_user(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.admin_users"), &request_id)
}

#[utoipa::path(
    put,
    path = "/api/v1/admin/users/{id}/roles",
    params(("id" = String, Path, description = "User id")),
    request_body = PutRolesRequest,
    responses((status = 204, description = "Declared, not built"))
)]
pub async fn put_roles(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.admin_users"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_users, get_user, put_roles),
    components(schemas(AdminUserDto, AdminUserItemDto, AdminUserPageDto, PutRolesRequest))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/admin/users", get(list_users))
        .route("/admin/users/{id}", get(get_user))
        .route("/admin/users/{id}/roles", put(put_roles))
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

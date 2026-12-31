//! `sanctions` part: sanctions, declared only (CN-03); MO-01 builds it.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{delete, get, post};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{
    CreateSanctionRequest, CreateSanctionResponse, DeleteSanctionRequest, SanctionDto,
    SanctionKindDto, SanctionListDto,
};

#[utoipa::path(
    get,
    path = "/api/v1/admin/users/{id}/sanctions",
    params(("id" = Uuid, Path, description = "id"), ("limit" = Option<u32>, Query, description = "limit")),
    responses((status = 200, description = "The newest 50", body = SanctionListDto))
)]
pub async fn list_sanctions(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("moderation.sanctions"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/users/{id}/sanctions",
    params(("id" = Uuid, Path, description = "id")),
    request_body = CreateSanctionRequest,
    responses((status = 201, description = "The sanction", body = CreateSanctionResponse))
)]
pub async fn create_sanction(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("moderation.sanctions"), &request_id)
}

#[utoipa::path(
    delete,
    path = "/api/v1/admin/sanctions/{id}",
    params(("id" = Uuid, Path, description = "id")),
    request_body = DeleteSanctionRequest,
    responses((status = 204, description = "Revoked"))
)]
pub async fn delete_sanction(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("moderation.sanctions"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_sanctions, create_sanction, delete_sanction),
    components(schemas(
        SanctionListDto,
        SanctionDto,
        SanctionKindDto,
        CreateSanctionRequest,
        CreateSanctionResponse,
        DeleteSanctionRequest
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/admin/users/{id}/sanctions", get(list_sanctions))
        .route("/admin/users/{id}/sanctions", post(create_sanction))
        .route("/admin/sanctions/{id}", delete(delete_sanction))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "moderation",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    /// CN-03 declared routes of this part answer 501 until MO-01 builds
    /// them; it replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = PartTest::new(routes, openapi).await;
        t.declared("GET", "/api/v1/admin/users/{id}/sanctions")
            .await;
        t.declared("POST", "/api/v1/admin/users/{id}/sanctions")
            .await;
        t.declared("DELETE", "/api/v1/admin/sanctions/{id}").await;
    }
}

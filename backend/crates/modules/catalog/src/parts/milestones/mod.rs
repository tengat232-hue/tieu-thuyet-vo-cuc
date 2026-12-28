//! `milestones` part: Story milestones, declared only (CN-02); CT-03 builds them.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{put};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{MilestoneRequestItem};

#[utoipa::path(
    put,
    path = "/api/v1/studio/stories/{id}/milestones",
    params(("id" = Uuid, Path, description = "Id")),
    request_body = Vec<MilestoneRequestItem>,
    responses((status = 204, description = "Saved"))
)]
pub async fn put_milestones(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.milestones"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(put_milestones),
    components(schemas(MilestoneRequestItem))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/studio/stories/{id}/milestones", put(put_milestones))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "catalog",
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

    /// CN-02 declared routes of this part answer 501 until built; a later
    /// module replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = PartTest::new(routes, openapi).await;
        t.declared("PUT", "/api/v1/studio/stories/{id}/milestones").await;
    }
}

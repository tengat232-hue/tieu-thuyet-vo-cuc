//! `publish` part: Publishing a chapter, declared only (CN-02); CT-03 builds it.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::post;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::PublishChapterResponse;

#[utoipa::path(
    post,
    path = "/api/v1/studio/chapters/{id}/publish",
    params(("id" = Uuid, Path, description = "Id"), ("If-Match" = String, Header, description = "The version that was read")),
    responses((status = 200, description = "Published", body = PublishChapterResponse))
)]
pub async fn publish_studio_chapter(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("catalog.publish"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(publish_studio_chapter),
    components(schemas(PublishChapterResponse))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route(
        "/studio/chapters/{id}/publish",
        post(publish_studio_chapter),
    )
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
        t.declared("POST", "/api/v1/studio/chapters/{id}/publish")
            .await;
    }
}

//! `studio_stats` part: Studio statistics, declared only (CN-03); ST-02 builds it.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::get;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{
    ChapterHeatDto, StatsChangeDto, StatsDayDto, StatsNumbersDto, StatsRange, StudioStatsDto,
};

#[utoipa::path(
    get,
    path = "/api/v1/studio/stats",
    params(("storyId" = Option<Uuid>, Query, description = "storyId"), ("range" = Option<StatsRange>, Query, description = "range")),
    responses((status = 200, description = "The statistics", body = StudioStatsDto))
)]
pub async fn studio_stats(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("stats.studio_stats"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(studio_stats),
    components(schemas(
        StudioStatsDto,
        StatsDayDto,
        StatsNumbersDto,
        StatsChangeDto,
        ChapterHeatDto,
        StatsRange
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/studio/stats", get(studio_stats))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "stats",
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

    /// CN-03 declared routes of this part answer 501 until ST-02 builds
    /// them; it replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = PartTest::new(routes, openapi).await;
        t.declared("GET", "/api/v1/studio/stats").await;
    }
}

//! `rankings` part: rankings, declared only (CN-03); ST-01 builds it.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::get;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{RankingItemDto, RankingKindDto, RankingsDto};
use catalog::api::dto::{AuthorDto, CoverDto, ListedStoryDto};

#[utoipa::path(
    get,
    path = "/api/v1/rankings/{kind}",
    params(("kind" = RankingKindDto, Path, description = "kind"), ("limit" = Option<u32>, Query, description = "limit")),
    responses((status = 200, description = "The ranking", body = RankingsDto))
)]
pub async fn rankings(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("discovery.rankings"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(rankings),
    components(schemas(
        RankingsDto,
        RankingItemDto,
        RankingKindDto,
        ListedStoryDto,
        AuthorDto,
        CoverDto
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/rankings/{kind}", get(rankings))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "discovery",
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

    /// CN-03 declared routes of this part answer 501 until ST-01 builds
    /// them; it replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = PartTest::new(routes, openapi).await;
        t.declared("GET", "/api/v1/rankings/{kind}").await;
    }
}

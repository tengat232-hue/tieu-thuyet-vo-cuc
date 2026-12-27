//! `bootstrap` part: routes declared only (CN-01); ID-01/02/03 build them.

use axum::Router;
use platform::{AppState, ModuleDef};

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    utoipa::openapi::OpenApi::default()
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

//! Shared by the acceptance tests of MD-01 in `media`: the parts of this crate behind a
//! small router. This crate may not depend on `server`, and a mutant is judged only by the
//! tests of its own crate. The tests in `server` use the real application.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/MD-01/`.

use axum::{Extension, Router};
use kernel::RequestId;
use platform::{AppState, ModuleDef};

pub fn modules() -> Vec<ModuleDef> {
    let mut modules = vec![media::module()];
    modules.extend_from_slice(media::api::PARTS);
    modules
}

/// Every request has the same number, so two refusals can be compared byte by byte.
pub fn router(state: AppState, modules: &[ModuleDef]) -> Router {
    let mut api = Router::new();
    for module in modules {
        api = (module.routes)(api);
    }
    media::api::files(Router::new().nest("/api/v1", api))
        .layer(Extension(RequestId("md01".to_owned())))
        .with_state(state)
}

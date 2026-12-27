//! Shared by the acceptance tests of MD-01 in `server`: the real application.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/MD-01/`.

use axum::Router;
use platform::{AppState, ModuleDef};

pub fn modules() -> Vec<ModuleDef> {
    server::modules::modules()
}

pub fn router(state: AppState, modules: &[ModuleDef]) -> Router {
    server::http::build_router(state, modules, Router::new())
}

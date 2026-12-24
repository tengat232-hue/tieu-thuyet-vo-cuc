//! Facades of `moderation` and its parts.

use platform::ModuleDef;

/// What belongs to no part.
#[must_use]
pub const fn module() -> ModuleDef {
    ModuleDef {
        name: "moderation",
        routes: |router| router,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

pub const PARTS: &[ModuleDef] = &[];

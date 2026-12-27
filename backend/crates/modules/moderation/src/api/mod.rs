//! Facade of the moderation module: what belongs to no part, and the parts.

use platform::ModuleDef;

/// One definition per part; the contract modules create the parts.
pub const PARTS: &[ModuleDef] = &[];

/// What belongs to no part.
#[must_use]
pub const fn module() -> ModuleDef {
    ModuleDef {
        name: "moderation",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

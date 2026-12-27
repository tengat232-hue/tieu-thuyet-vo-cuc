//! Facade of the discovery module: what belongs to no part, and the parts.

use platform::ModuleDef;

use crate::parts::declared;

/// One definition per part; the contract modules create the parts.
pub const PARTS: &[ModuleDef] = &[declared::declared()];

/// What belongs to no part.
#[must_use]
pub const fn module() -> ModuleDef {
    ModuleDef {
        name: "discovery",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

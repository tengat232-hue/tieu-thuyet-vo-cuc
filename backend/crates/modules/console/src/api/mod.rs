//! Console facades (CN-03): the control room has a home; ST-02 builds
//! it. Routes live in the parts.

use platform::ModuleDef;

pub mod dto;

/// One definition per part (CN-03).
pub const PARTS: &[ModuleDef] = &[crate::parts::control_room::def()];

/// What belongs to no part.
#[must_use]
pub const fn module() -> ModuleDef {
    ModuleDef {
        name: "console",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

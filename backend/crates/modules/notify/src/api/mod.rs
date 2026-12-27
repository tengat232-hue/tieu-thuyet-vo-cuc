//! Facade of the notify module: what belongs to no part, and the parts.

use platform::ModuleDef;

use crate::parts::{declared, deletion};

/// Doors for the acceptance tests.
#[cfg(feature = "testing")]
pub mod testing {
    pub use crate::parts::upsert::{Notice, upsert};
}

/// One definition per part; the contract modules create the parts.
pub const PARTS: &[ModuleDef] = &[declared::declared(), deletion::part()];

/// What belongs to no part.
#[must_use]
pub const fn module() -> ModuleDef {
    ModuleDef {
        name: "notify",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

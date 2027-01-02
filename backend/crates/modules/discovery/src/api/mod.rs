//! Discovery facades (CN-03): rankings and search have a home; ST-01
//! and CT-05 build the features. Routes live in the parts.

use platform::ModuleDef;

pub mod dto;

/// Thin doors for the acceptance pack (CT-05).
#[cfg(feature = "testing")]
pub mod testing {
    pub fn clear_suggestions() {
        crate::parts::suggest::clear();
    }
}

/// One definition per part (CN-03).
pub const PARTS: &[ModuleDef] = &[
    crate::parts::rankings::def(),
    crate::parts::search::def(),
    crate::parts::suggest::def(),
];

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

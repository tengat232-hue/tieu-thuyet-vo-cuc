//! Facade of the moderation module: what belongs to no part, and the parts.

use platform::ModuleDef;

use crate::parts::declared;

pub mod events;

pub use crate::parts::cases::{
    CaseCounts, DecisionAction, DecisionCursor, DecisionSummary, ReasonCode, TargetRef,
    open_case_count, recent_decisions,
};

/// Doors for the acceptance tests.
#[cfg(feature = "testing")]
pub mod testing {
    pub use crate::parts::cases::{CaseKind, ensure_case};
}

/// One definition per part; the contract modules create the parts.
pub const PARTS: &[ModuleDef] = &[declared::declared()];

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

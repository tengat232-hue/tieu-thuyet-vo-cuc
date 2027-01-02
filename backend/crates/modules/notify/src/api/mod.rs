//! Notify facades (CN-03): notifications have a home; NT-01 builds the
//! features. Routes live in the parts.

use kernel::AppError;
use platform::ModuleDef;

pub mod dto;

/// A thin door for the acceptance packs: `upsert`, `Notice` and
/// `next_readers` of the spec, with no logic of their own.
#[cfg(feature = "testing")]
pub mod testing {
    pub use crate::parts::fanout::{NextReaders, Notice, next_readers, upsert};
}

pub(crate) fn db_err(e: sqlx::Error) -> AppError {
    AppError::internal(anyhow::Error::from(e))
}

/// One definition per part (CN-03).
pub const PARTS: &[ModuleDef] = &[
    crate::parts::fanout::def(),
    crate::parts::inbox::def(),
    crate::parts::decisions::def(),
];

/// What belongs to no part: removing a deleted user's notices.
#[must_use]
pub const fn module() -> ModuleDef {
    ModuleDef {
        name: "notify",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: crate::jobs::JOBS,
        subscriptions: crate::jobs::SUBSCRIPTIONS,
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

//! Facade of the community module: what belongs to no part, and the parts.

use platform::ModuleDef;

use crate::parts::{declared, deletion};

pub mod events;

pub use crate::parts::facades::{
    CommentForCase, CommentRef, CommentState, HiddenBy, MyCommunityState, author_followers,
    comment_for_case, comment_refs, my_state, story_followers,
};

/// Doors for the acceptance tests.
#[cfg(feature = "testing")]
pub mod testing {
    pub use crate::parts::deletion::forget_user;
}

/// One definition per part; the contract modules create the parts.
pub const PARTS: &[ModuleDef] = &[declared::declared(), deletion::part()];

/// What belongs to no part.
#[must_use]
pub const fn module() -> ModuleDef {
    ModuleDef {
        name: "community",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

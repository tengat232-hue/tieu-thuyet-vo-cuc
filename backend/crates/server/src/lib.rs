//! The `vocuc` binary crate (M0-06): HTTP pipeline, CLI modes.

pub mod alerts;
pub mod cli;
pub mod community_demo;
pub mod demo_seed;
pub mod error;
pub mod heartbeat;
pub mod http;
pub mod modules;
pub mod session;
pub mod story_state;

/// Migration versions shipped in this binary, computed at compile time from
/// the embedded migration list (PL-01); `/ready` and `check` require all of
/// them applied.
pub use platform::KNOWN_MIGRATIONS;

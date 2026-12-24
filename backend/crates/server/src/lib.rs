//! The `vocuc` binary crate (M0-06): HTTP pipeline, CLI modes.

pub mod cli;
pub mod error;
pub mod http;
pub mod modules;

/// Migration versions shipped in this binary, read from the embedded files at compile
/// time; `/ready` and `check` require all of them applied.
pub const KNOWN_MIGRATIONS: &[i64] = platform::db::VERSIONS;

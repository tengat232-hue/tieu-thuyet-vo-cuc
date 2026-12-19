//! Concrete adapter implementations.
//!
//! - [`postgres`]: production adapter (SQLx + PostgreSQL).
//! - [`sqlite`]: TODO — dev/demo adapter (trait + stub for now).
//! - [`ai_stub`]: AI provider stub (logs + "pending human review").
//! - [`storage_stub`], [`cache_noop`]: placeholders until real impls land.

pub mod ai_stub;
pub mod cache_noop;
pub mod postgres;
pub mod sqlite;
pub mod storage_stub;

pub use ai_stub::StubAiProvider;
pub use cache_noop::NoopCache;
pub use postgres::PostgresAdapter;
pub use sqlite::SqliteAdapter;
pub use storage_stub::StubStorage;

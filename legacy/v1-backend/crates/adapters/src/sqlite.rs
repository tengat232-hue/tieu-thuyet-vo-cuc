//! SQLite adapter — dev/demo.
//!
//! TODO: implement `DbAdapter` for SQLite (same contract as [`crate::PostgresAdapter`]).
//! For now, use `DB_DIALECT=postgres`. The trait in `ttvc-ports` is the seam:
//! a future `SqliteAdapter` only needs to implement it — no service changes.

use ttvc_domain::AppError;

/// Placeholder. Always fails with a clear message until implemented.
pub struct SqliteAdapter;

impl SqliteAdapter {
    pub async fn connect(_url: &str) -> Result<Self, AppError> {
        Err(AppError::NotImplemented(
            "SQLite adapter chưa được implement — hãy dùng DB_DIALECT=postgres".into(),
        ))
    }
}

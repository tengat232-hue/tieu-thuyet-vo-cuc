//! Ports: traits that the `app` layer programs against.
//!
//! Concrete implementations live in `adapters`. The `app` crate must never
//! name a concrete adapter — only these traits.

pub mod ai;
pub mod cache;
pub mod db;
pub mod storage;

pub use ai::{AiProvider, ModerationVerdict};
pub use cache::CacheAdapter;
pub use db::DbAdapter;
pub use storage::StorageAdapter;

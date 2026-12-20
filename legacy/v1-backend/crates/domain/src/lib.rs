//! Domain layer: entities, value objects, business rules, and errors.
//!
//! This crate is intentionally dependency-free apart from small utility
//! crates (`uuid`, `chrono`, `serde`, `thiserror`). It must never import
//! `ports`, `adapters`, `app`, or `api` — dependency flows one way.

pub mod entities;
pub mod error;
pub mod ids;
pub mod values;

pub use entities::*;
pub use error::AppError;
pub use ids::*;
pub use values::*;

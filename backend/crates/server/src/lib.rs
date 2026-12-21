//! Minimal throwaway `server` crate for M0-06 verify branch (DO NOT MERGE).

pub mod error;
pub mod health;
pub mod http;
pub mod modules;

pub use error::error_response;

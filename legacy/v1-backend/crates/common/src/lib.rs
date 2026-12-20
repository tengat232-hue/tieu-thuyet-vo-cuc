//! Shared infrastructure: configuration (100% from environment) and logging setup.
//!
//! Rule: no hardcoded hosts, ports, secrets, or thresholds anywhere in the
//! codebase. Everything comes from [`AppConfig`], loaded from env vars
//! documented in `.env.example`.

pub mod config;
pub mod logging;

pub use config::{AppConfig, ConfigError};

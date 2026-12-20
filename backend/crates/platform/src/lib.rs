//! Platform: configuration from the environment and telemetry (M0-03).

pub mod config;
pub mod telemetry;

pub use config::{Config, ConfigError, Mode, Secret};
pub use telemetry::{init_telemetry, json_subscriber};

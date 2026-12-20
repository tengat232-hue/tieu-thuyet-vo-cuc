//! Platform: configuration from the environment and telemetry (M0-03).

pub mod config;
pub mod db;
pub mod jobs;
pub mod telemetry;
#[cfg(feature = "testing")]
pub mod testing;

pub use config::{Config, ConfigError, Mode, Secret};
pub use db::{Db, MigrateReport, migrate, with_tx};
pub use telemetry::{init_telemetry, json_subscriber};

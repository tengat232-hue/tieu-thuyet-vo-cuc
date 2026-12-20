//! Platform: configuration, telemetry, database. VERIFY BRANCH ONLY.

pub mod config;
pub mod db;
pub mod telemetry;
#[cfg(feature = "testing")]
pub mod testing;

pub use config::{Config, ConfigError, Mode, Secret};
pub use db::{BoxFuture, Db, MigrateReport, migrate, with_tx};
pub use telemetry::{init_telemetry, json_subscriber};

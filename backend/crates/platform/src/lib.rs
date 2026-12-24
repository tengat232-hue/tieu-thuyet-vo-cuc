//! Platform: configuration from the environment and telemetry (M0-03).

pub mod config;
pub mod db;
pub mod events;
pub mod http;
pub mod jobs;
pub mod module;
pub mod ports;
pub mod state;
pub mod telemetry;
#[cfg(feature = "testing")]
pub mod testing;

pub use config::{Config, ConfigError, Mode, Secret};
pub use db::{Db, MigrateReport, migrate, with_tx};
pub use events::{emit, emit_with_id};
pub use module::{
    BackgroundDef, BackgroundTasks, ModuleDef, Registry, RegistryError, SubscriptionDef, not_built,
};
pub use state::{AppState, Ports};
pub use telemetry::{init_telemetry, json_subscriber};

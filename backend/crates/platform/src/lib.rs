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
    BackgroundDef, BackgroundTasks, ModuleDef, Registry, RegistryError, SubscriptionDef,
    not_built,
};
pub use state::{AppState, Ports};
pub use telemetry::{init_telemetry, json_subscriber};

/// The migrations embedded in this binary, computed at compile time from the
/// `sqlx::migrate!` list (PL-01): a new migration file is known to `/ready`
/// and `vocuc check` without any other edit.
pub const KNOWN_MIGRATIONS: &[i64] = &KNOWN_MIGRATION_VERSIONS;

const EMBEDDED_MIGRATIONS: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations");

const KNOWN_MIGRATION_COUNT: usize = match EMBEDDED_MIGRATIONS.migrations {
    std::borrow::Cow::Borrowed(migrations) => migrations.len(),
    std::borrow::Cow::Owned(_) => 0,
};

const KNOWN_MIGRATION_VERSIONS: [i64; KNOWN_MIGRATION_COUNT] = {
    let mut versions = [0; KNOWN_MIGRATION_COUNT];
    if let std::borrow::Cow::Borrowed(migrations) = EMBEDDED_MIGRATIONS.migrations {
        let mut index = 0;
        while index < migrations.len() {
            versions[index] = migrations[index].version;
            index += 1;
        }
    }
    versions
};

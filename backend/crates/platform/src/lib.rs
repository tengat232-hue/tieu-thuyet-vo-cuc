//! Platform: configuration from the environment and telemetry (M0-03).

pub mod aa_padding;
pub mod access;
pub mod cache;
pub mod config;
pub mod db;
pub mod events;
pub mod http;
pub mod idempotency;
pub mod jobs;
pub mod module;
pub mod once;
pub mod ports;
pub mod rate_limit;
pub mod state;
pub mod telemetry;
#[cfg(feature = "testing")]
pub mod testing;

pub use cache::cache;
pub use config::{Config, ConfigError, Mode, Secret};
pub use db::{Db, MigrateReport, migrate, with_tx};
pub use events::{emit, emit_with_id};
pub use module::{
    BackgroundDef, BackgroundTasks, ModuleDef, Registry, RegistryError, SubscriptionDef, not_built,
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn known_migrations_are_the_embedded_files() {
        assert!(KNOWN_MIGRATIONS.contains(&1));
        assert!(KNOWN_MIGRATIONS.contains(&10));
        assert!(
            KNOWN_MIGRATIONS.windows(2).all(|pair| pair[0] < pair[1]),
            "ascending, no duplicates: {KNOWN_MIGRATIONS:?}"
        );
    }

    #[test]
    fn not_built_names_the_part() {
        let error = not_built("identity.login");
        assert_eq!((error.status, error.code), (501, "server.not_built"));
        let cause = format!("{:#}", error.source.expect("source names the part"));
        assert!(cause.contains("identity.login"), "{cause}");
    }

    fn config(database_url: &str) -> Config {
        let map: HashMap<String, String> = [
            ("VOCUC_DATABASE_URL", database_url),
            ("VOCUC_PUBLIC_ORIGIN", "https://example.com"),
        ]
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
        Config::from_map(&map).unwrap()
    }

    #[tokio::test]
    async fn db_connect_rejects_a_bad_url() {
        let error = Db::connect(&config("not a url")).await.unwrap_err();
        assert_eq!(error.status, 500);
    }

    #[cfg(feature = "testing")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn db_ping_transactions_and_migrate() {
        let t = testing::TestDb::new().await;
        t.db.ping().await.unwrap();

        // Commit keeps the row, rollback drops it, the value passes through.
        let value = with_tx(&t.db, |conn| {
            Box::pin(async move {
                sqlx::query("create table public.pl01_probe (n int)")
                    .execute(&mut *conn)
                    .await
                    .map_err(|e| kernel::AppError::internal(e.into()))?;
                Ok(41)
            })
        })
        .await
        .unwrap();
        assert_eq!(value, 41);
        let failed: Result<(), kernel::AppError> = with_tx(&t.db, |conn| {
            Box::pin(async move {
                sqlx::query("insert into public.pl01_probe values (1)")
                    .execute(&mut *conn)
                    .await
                    .map_err(|e| kernel::AppError::internal(e.into()))?;
                Err(kernel::AppError::not_found("probe.missing"))
            })
        })
        .await;
        assert_eq!(failed.unwrap_err().code, "probe.missing");
        let rows: i64 = sqlx::query_scalar("select count(*) from public.pl01_probe")
            .fetch_one(t.db.pool())
            .await
            .unwrap();
        assert_eq!(rows, 0);

        // Migrating an up-to-date database applies nothing.
        let admin = std::env::var("VOCUC_TEST_DATABASE_URL").unwrap();
        let mut url = url::Url::parse(&admin).unwrap();
        url.set_path(&format!("/{}", t.name()));
        let report = migrate(url.as_str()).await.unwrap();
        assert!(report.applied.is_empty(), "{:?}", report.applied);
        assert!(migrate("postgres://vocuc@127.0.0.1:1/nope").await.is_err());
    }
}

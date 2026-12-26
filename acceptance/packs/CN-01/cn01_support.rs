//! Shared by the acceptance tests of CN-01: a database with the roles and rights of
//! production, and a counter for SQL statements.
//!
//! Written by the chief engineer (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/CN-01/`.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` with a role that may create roles and databases.
#![allow(dead_code)]

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use kernel::UserId;
use sqlx::postgres::PgConnectOptions;
use sqlx::{ConnectOptions, Connection, PgConnection};

static NEXT: AtomicU32 = AtomicU32::new(0);

fn admin() -> PgConnectOptions {
    admin_url().parse().expect("valid test database URL")
}

fn admin_url() -> String {
    std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL must be set")
}

fn repo_root() -> PathBuf {
    std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../.."),
        PathBuf::from,
    )
}

pub async fn run(conn: &mut PgConnection, sql: &str) {
    sqlx::raw_sql(sql)
        .execute(conn)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

/// The statement must fail with `permission denied` (42501), not for another reason.
pub async fn refused(conn: &mut PgConnection, sql: &str) {
    match sqlx::raw_sql(sql).execute(conn).await {
        Ok(_) => panic!("must be refused: {sql}"),
        Err(e) => {
            let code = e.as_database_error().and_then(|d| d.code());
            assert_eq!(code.as_deref(), Some("42501"), "{sql}: {e}");
        }
    }
}

/// A database made as on the server: `deploy/postgres/init/01-roles.sql` first, then the
/// migrations as `vocuc_migrator`, who owns the database but is no superuser.
pub struct ProductionDb {
    name: String,
}

impl ProductionDb {
    /// All migrations.
    pub async fn new() -> Self {
        let db = Self::empty().await;
        db.migrate().await;
        db
    }

    /// Only the migrations up to this number, as on a server that was installed earlier.
    pub async fn stopped_at(last: i64) -> Self {
        let db = Self::empty().await;
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../migrations");
        let mut old = sqlx::migrate::Migrator::new(dir).await.expect("migrations");
        old.migrations = Cow::Owned(
            old.migrations
                .iter()
                .filter(|m| m.version <= last)
                .cloned()
                .collect(),
        );
        old.run(&mut db.connect("vocuc_migrator").await)
            .await
            .expect("the old migrations run");
        db
    }

    async fn empty() -> Self {
        let mut root = admin().connect().await.expect("connect");
        run(
            &mut root,
            "do $$ declare r text; begin
             perform pg_advisory_xact_lock(120012); -- tests run at the same time
             foreach r in array array['vocuc_migrator', 'vocuc_app', 'vocuc_readonly'] loop
                 if not exists (select from pg_roles where rolname = r) then
                     execute format('create role %I', r);
                 end if;
             end loop; end $$",
        )
        .await;
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("vocuc_acc_cn_01_{}_{unique}", std::process::id());
        run(
            &mut root,
            &format!("create database {name} owner vocuc_migrator"),
        )
        .await;

        // The rights come from the file of the server itself, not from a copy of it. The
        // roles are made above, because they belong to all databases of the test server.
        let file = repo_root().join("deploy/postgres/init/01-roles.sql");
        let text = std::fs::read_to_string(&file)
            .unwrap_or_else(|e| panic!("read {}: {e}", file.display()));
        let plain: Vec<&str> = text
            .lines()
            .filter(|l| !l.starts_with("--") && !l.starts_with('\\'))
            .collect();
        let mut conn = admin().database(&name).connect().await.expect("connect");
        let mut rights = 0;
        for statement in plain.join("\n").split(';').map(str::trim) {
            let of_server = ["CREATE ROLE", "ALTER ROLE", "ALTER DATABASE"];
            if !statement.is_empty() && !of_server.iter().any(|s| statement.starts_with(s)) {
                run(&mut conn, statement).await;
                rights += 1;
            }
        }
        assert!(rights >= 7, "only {rights} statements in 01-roles.sql");
        Self { name }
    }

    pub async fn migrate(&self) -> Vec<i64> {
        let mut url = url::Url::parse(&admin_url()).expect("valid test database URL");
        url.set_path(&self.name);
        url.query_pairs_mut()
            .append_pair("options", "-c role=vocuc_migrator");
        platform::migrate(url.as_str())
            .await
            .unwrap_or_else(|e| panic!("migrate as vocuc_migrator: {e}: {:?}", e.source))
            .applied
    }

    /// A connection with exactly the rights of this role.
    pub async fn connect(&self, role: &str) -> PgConnection {
        let mut conn = admin()
            .database(&self.name)
            .options([("role", role)])
            .connect()
            .await
            .expect("connect");
        let user: String = sqlx::query_scalar("select current_user::text")
            .fetch_one(&mut conn)
            .await
            .expect("current user");
        assert_eq!(user, role);
        conn
    }

    pub async fn drop(self) {
        let mut root = admin().connect().await.expect("connect");
        run(
            &mut root,
            &format!("drop database {} with (force)", self.name),
        )
        .await;
    }
}

/// An account with only the columns that every account has.
pub async fn user(conn: &mut PgConnection, handle: &str) -> UserId {
    let id = UserId::new();
    sqlx::query(
        "insert into identity.users (id, handle, email, display_name, status)
         values ($1, $2, $3, $4, 'active')",
    )
    .bind(id)
    .bind(handle)
    .bind(format!("{handle}@example.com"))
    .bind(format!("Bạn {handle}"))
    .execute(conn)
    .await
    .unwrap_or_else(|e| panic!("insert {handle}: {e}"));
    id
}

struct Counter(Arc<AtomicUsize>);

impl tracing::Subscriber for Counter {
    fn enabled(&self, meta: &tracing::Metadata<'_>) -> bool {
        meta.target() == "sqlx::query"
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, _: &tracing::Event<'_>) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// Counts the SQL statements of this thread while it lives (sqlx reports each one).
pub struct Statements {
    count: Arc<AtomicUsize>,
    _guard: tracing::subscriber::DefaultGuard,
}

impl Statements {
    /// Proves on the way that it really counts.
    pub async fn count(conn: &mut PgConnection) -> Self {
        let count = Arc::new(AtomicUsize::new(0));
        let guard = tracing::subscriber::set_default(Counter(count.clone()));
        let counter = Self {
            count,
            _guard: guard,
        };
        for _ in 0..2 {
            sqlx::query("select 1").execute(&mut *conn).await.unwrap();
        }
        assert_eq!(counter.taken(), 2, "sqlx no longer reports its statements");
        counter
    }

    /// How many since the last call.
    pub fn taken(&self) -> usize {
        self.count.swap(0, Ordering::SeqCst)
    }
}

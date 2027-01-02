//! Shared by the acceptance tests of M0-04a: databases that belong to a role without
//! superuser rights, small migrations, and an ear for the log.
//!
//! PROTECTED: a module branch must not change this file. CI installs it from
//! `acceptance/packs/M0-04a/`.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` with a role that may create roles and databases.

use std::borrow::Cow;
use std::cell::RefCell;
use std::io;
use std::path::PathBuf;
use std::sync::Once;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use platform::testing::{MigrateLimits, migrate_with};
use serde_json::Value;
use sqlx::migrate::{Migration, MigrationType, Migrator};
use sqlx::postgres::PgConnectOptions;
use sqlx::{ConnectOptions, PgConnection};

/// The password of every test role. It must never be printed.
pub const PASSWORD: &str = "never-print-this-word";

/// The last migration before the one that changes three tables of the catalog.
pub const BEFORE_RELEASE_1: i64 = 14;

/// No wait of a test is longer than this. A run that gives up after 60 s ends before it.
const PATIENCE: Duration = Duration::from_secs(90);

/// Objects for the small migrations. A sequence keeps its value when a transaction is
/// rolled back, so it can tell what refused attempts did.
const SETUP: &str = "
    do $$ begin
        for n in 1..4 loop
            execute format('create sequence tries_%s', n);
            execute format('create sequence pid_%s', n);
            execute format('create sequence at_%s', n);
            execute format('create sequence patience_%s minvalue 0', n);
        end loop;
    end $$;
    create table one (id int);
    create table two (id int);
    create table three (id int);
    create table keyed (id int primary key);
    create table gate (id int);

    create function refuse_times(counter regclass, times bigint, code text) returns void
    language plpgsql as $$ begin
        if nextval(counter) <= times then
            raise exception 'refused on purpose' using errcode = code;
        end if;
    end $$;

    create function refuse_for(counter regclass, ms bigint, code text) returns void
    language plpgsql as $$
    declare
        now_ms bigint := extract(epoch from clock_timestamp()) * 1000;
        first_ms bigint;
        known boolean;
    begin
        execute format('select last_value, is_called from %s', counter) into first_ms, known;
        if not known then
            first_ms := setval(counter, now_ms);
        end if;
        if now_ms - first_ms < ms then
            raise exception 'refused on purpose' using errcode = code;
        end if;
    end $$;";

static NEXT: AtomicU32 = AtomicU32::new(0);

fn admin_url() -> String {
    std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL must be set")
}

fn admin() -> PgConnectOptions {
    admin_url().parse().expect("valid test database URL")
}

/// Nothing in a test waits for ever.
async fn timely<T>(what: &str, work: impl Future<Output = T>) -> T {
    tokio::time::timeout(PATIENCE, work)
        .await
        .unwrap_or_else(|_| panic!("no end after {PATIENCE:?}: {what}"))
}

/// The pause between two looks at the database or the log.
pub async fn tick() {
    // pack-lint: allow-sleep the interval of a poll that has a deadline
    tokio::time::sleep(Duration::from_millis(5)).await;
}

pub async fn run(conn: &mut PgConnection, sql: &str) {
    timely(sql, sqlx::raw_sql(sql).execute(conn))
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

pub async fn number(conn: &mut PgConnection, sql: &str) -> i64 {
    timely(sql, sqlx::query_scalar(sql).fetch_one(conn))
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
}

pub async fn holds(conn: &mut PgConnection, sql: &str) -> bool {
    timely(sql, sqlx::query_scalar(sql).fetch_one(conn))
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
}

/// Ask again and again until the answer is yes.
pub async fn until(conn: &mut PgConnection, sql: &str) {
    let end = Instant::now() + PATIENCE;
    while !holds(conn, sql).await {
        assert!(Instant::now() < end, "never true: {sql}");
        tick().await;
    }
}

/// How often the migration that counts with `tries_<n>` was started.
pub async fn tries(conn: &mut PgConnection, n: u32) -> i64 {
    let sql = format!("select case when is_called then last_value else 0 end from tries_{n}");
    number(conn, &sql).await
}

pub async fn recorded(conn: &mut PgConnection) -> Vec<i64> {
    sqlx::query_scalar("select version from _sqlx_migrations where success order by version")
        .fetch_all(conn)
        .await
        .expect("the list of finished migrations")
}

pub async fn has_table(conn: &mut PgConnection, name: &str) -> bool {
    holds(conn, &format!("select to_regclass('{name}') is not null")).await
}

/// A question for `holds` and `until`: does somebody wait for this lock on this table, for
/// at least so many milliseconds? `table` is written as in SQL, with its quotes.
pub fn waits(table: &str, mode: &str, ms: u32) -> String {
    format!(
        "select exists(select from pg_locks
             where locktype = 'relation' and relation = to_regclass('{table}')
                 and database = (select oid from pg_database where datname = current_database())
                 and mode = '{mode}' and not granted
                 and clock_timestamp() - waitstart >= interval '{ms} ms')"
    )
}

/// Migrations 1, 2, 3, … with these texts.
pub fn plan(texts: &[&'static str]) -> Migrator {
    let migrations = (1..)
        .zip(texts)
        .map(|(version, sql)| {
            let (name, sql) = (Cow::Borrowed("small"), Cow::Borrowed(*sql));
            Migration::new(version, name, MigrationType::Simple, sql, false)
        })
        .collect();
    Migrator {
        migrations: Cow::Owned(migrations),
        ..Migrator::DEFAULT
    }
}

/// The migrations of the product, read from their directory.
pub async fn real_plan() -> Migrator {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    Migrator::new(dir).await.expect("migrations")
}

/// The limits of production, but with short pauses.
pub fn quick(give_up_after: Duration) -> MigrateLimits {
    MigrateLimits {
        pause: Duration::from_millis(50)..=Duration::from_millis(100),
        give_up_after,
        ..MigrateLimits::default()
    }
}

/// What the command line prints for an error: the whole chain of causes.
pub fn chain(error: kernel::AppError) -> String {
    format!("{:#}", anyhow::Error::from(error))
}

/// A run that must succeed; what it applied.
pub async fn succeed(url: &str, plan: &Migrator, limits: &MigrateLimits) -> Vec<i64> {
    match timely("migrate", migrate_with(url, plan, limits)).await {
        Ok(report) => report.applied,
        Err(e) => panic!("the migrations must run: {}", chain(e)),
    }
}

/// A run that must fail; what it says. It never says how to connect.
pub async fn fail(url: &str, plan: &Migrator, limits: &MigrateLimits) -> String {
    match timely("migrate", migrate_with(url, plan, limits)).await {
        Ok(report) => panic!("must fail, but applied {:?}", report.applied),
        Err(e) => {
            let text = chain(e);
            assert!(!text.contains(PASSWORD), "the error shows the password");
            assert!(!text.contains("postgres://"), "{text}");
            text
        }
    }
}

/// One database. It is dropped with the value, also when the test fails.
pub struct Site {
    name: String,
    own_role: bool,
}

impl Site {
    /// An almost empty database that belongs to a new role, which is no superuser.
    pub async fn new() -> Self {
        let site = Self::create(true).await;
        run(&mut site.connect().await, SETUP).await;
        site
    }

    /// The real migrations up to this number, as on a server that was installed earlier.
    pub async fn stopped_at(last: i64) -> Self {
        let site = Self::create(false).await;
        let mut old = real_plan().await;
        old.migrations.to_mut().retain(|m| m.version <= last);
        timely("old migrations", old.run(&mut site.connect().await))
            .await
            .expect("the old migrations run");
        site
    }

    async fn create(own_role: bool) -> Self {
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("vocuc_acc_m0_04a_{}_{unique}", std::process::id());
        let mut root = admin().connect().await.expect("connect");
        let owner = if own_role {
            run(
                &mut root,
                &format!("create role {name} login password '{PASSWORD}'"),
            )
            .await;
            name.as_str()
        } else {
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
            "vocuc_migrator"
        };
        let sql = format!("create database {name} owner {owner}");
        let site = Self { name, own_role };
        run(&mut root, &sql).await;
        // Only now: sqlx logs the statement above that holds the password.
        listen();
        site
    }

    /// For the migrator: its role is no superuser, as in production.
    pub fn url(&self) -> String {
        let mut url = url::Url::parse(&admin_url()).expect("valid test database URL");
        url.set_path(&self.name);
        if self.own_role {
            url.set_username(&self.name).expect("a user name");
            url.set_password(Some(PASSWORD)).expect("a password");
        } else {
            url.query_pairs_mut()
                .append_pair("options", "-c role=vocuc_migrator");
        }
        url.into()
    }

    /// As the role of the migrator.
    pub async fn connect(&self) -> PgConnection {
        let options: PgConnectOptions = self.url().parse().expect("a URL");
        options.connect().await.expect("connect as the migrator")
    }

    /// As the superuser of the test server.
    pub async fn root(&self) -> PgConnection {
        let options = admin().database(&self.name);
        options.connect().await.expect("connect as superuser")
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        let database = format!("drop database if exists {} with (force)", self.name);
        let role = format!("drop role if exists {}", self.name);
        let cleaner = std::thread::spawn(move || {
            let work = async {
                let steps = async {
                    let mut root = admin().connect().await.expect("connect");
                    let _ = sqlx::raw_sql(&database).execute(&mut root).await;
                    let _ = sqlx::raw_sql(&role).execute(&mut root).await;
                };
                tokio::time::timeout(Duration::from_secs(20), steps).await
            };
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime")
                .block_on(work)
        });
        let _ = cleaner.join();
    }
}

thread_local! {
    /// The log of this thread. A test has its own thread, and its runtime has no other.
    static LINES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

struct Ear;

impl io::Write for Ear {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let line = String::from_utf8_lossy(bytes).into_owned();
        LINES.with_borrow_mut(|lines| lines.push(line));
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Start with an empty log. One listener for the whole process: several ones at the same
/// time can lose lines.
fn listen() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let ear = tracing_subscriber::fmt()
            .json()
            .with_max_level(tracing::Level::DEBUG)
            .with_writer(|| Ear)
            .finish();
        tracing::subscriber::set_global_default(ear).expect("the only listener");
    });
    LINES.with_borrow_mut(Vec::clear);
}

/// Everything that was logged, at every level.
pub fn log() -> String {
    LINES.with_borrow(|lines| lines.concat())
}

/// One WARN line about a refused attempt.
#[derive(Debug)]
pub struct Refusal {
    pub version: Option<i64>,
    pub attempt: i64,
    pub sqlstate: String,
    pub pause_ms: i64,
    pub limit_ms: i64,
}

/// The WARN lines of `platform`, in their order.
pub fn refusals() -> Vec<Refusal> {
    let lines: Vec<Value> = log()
        .lines()
        .map(|line| serde_json::from_str(line).expect("a line of JSON"))
        .collect();
    lines
        .iter()
        .filter(|line| line["level"] == "WARN")
        .filter(|line| {
            let target = line["target"].as_str();
            target.is_some_and(|t| t.starts_with("platform"))
        })
        .map(|line| {
            let field = |name: &str| {
                let value = line["fields"][name].as_i64();
                value.unwrap_or_else(|| panic!("no number `{name}`: {line}"))
            };
            Refusal {
                version: line["fields"]["version"].as_i64(),
                attempt: field("attempt"),
                sqlstate: line["fields"]["sqlstate"]
                    .as_str()
                    .unwrap_or_else(|| panic!("no text `sqlstate`: {line}"))
                    .to_owned(),
                pause_ms: field("pause_ms"),
                limit_ms: field("limit_ms"),
            }
        })
        .collect()
}

/// Wait until so many attempts of this test were refused.
pub async fn until_refused(times: usize) {
    let end = Instant::now() + PATIENCE;
    while refusals().len() < times {
        assert!(Instant::now() < end, "only {:?}", refusals());
        tick().await;
    }
}

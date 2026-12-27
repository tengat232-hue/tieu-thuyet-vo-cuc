//! Shared by the acceptance tests of CN-03: a database with the roles and rights of
//! production, people and stories in it, a counter for SQL statements, random numbers.
//!
//! Follows the support file of CN-02 (ADR-048). PROTECTED: a module branch must not change
//! this file. CI installs it from `acceptance/packs/CN-03/`.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` with a role that may create roles and databases.
#![allow(dead_code)]

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kernel::{ChapterId, Event, StoryId, SystemClock, UserId};
use platform::jobs::{WorkerOptions, run_worker_with_registry};
use platform::{Config, Db, ModuleDef, Ports, Registry};
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgConnectOptions;
use sqlx::{ConnectOptions, PgConnection};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

static NEXT: AtomicU32 = AtomicU32::new(0);

fn admin() -> PgConnectOptions {
    admin_url().parse().expect("valid test database URL")
}

fn admin_url() -> String {
    std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL must be set")
}

pub fn repo_root() -> PathBuf {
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

/// The statement must fail with exactly this SQLSTATE. Nothing of it stays.
pub async fn refused(conn: &mut PgConnection, code: &str, sql: &str) {
    match sqlx::raw_sql(sql).execute(conn).await {
        Ok(_) => panic!("must be refused with {code}: {sql}"),
        Err(e) => {
            let seen = e.as_database_error().and_then(|d| d.code());
            assert_eq!(seen.as_deref(), Some(code), "{sql}: {e}");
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
        let name = format!("vocuc_acc_cn_03_{}_{unique}", std::process::id());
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

    fn url(&self, role: &str) -> String {
        let mut url = url::Url::parse(&admin_url()).expect("valid test database URL");
        url.set_path(&self.name);
        url.query_pairs_mut()
            .append_pair("options", &format!("-c role={role}"));
        url.into()
    }

    pub async fn migrate(&self) -> Vec<i64> {
        platform::migrate(&self.url("vocuc_migrator"))
            .await
            .unwrap_or_else(|e| panic!("migrate as vocuc_migrator: {e}: {:?}", e.source))
            .applied
    }

    /// The pool of the program, with the rights of `vocuc_app`.
    pub async fn app(&self) -> Db {
        let settings = HashMap::from([
            ("VOCUC_DATABASE_URL".to_owned(), self.url("vocuc_app")),
            (
                "VOCUC_PUBLIC_ORIGIN".to_owned(),
                "https://thuvienvocuc.example".to_owned(),
            ),
            ("VOCUC_COOKIE_KEY".to_owned(), "01".repeat(32)),
            ("VOCUC_MFA_KEY".to_owned(), "02".repeat(32)),
        ]);
        let config = Config::from_map(&settings).expect("valid test config");
        let db = Db::connect(&config).await.expect("connect the pool");
        let user: String = sqlx::query_scalar("select current_user::text")
            .fetch_one(db.pool())
            .await
            .expect("current user");
        assert_eq!(user, "vocuc_app");
        db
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

/// A visible story with one published chapter.
pub async fn story(conn: &mut PgConnection, author: UserId, slug: &str) -> (StoryId, ChapterId) {
    let (story, chapter, revision) = (StoryId::new(), ChapterId::new(), Uuid::now_v7());
    let sql = format!(
        "insert into catalog.author_profiles (user_id, pen_name)
             values ('{author}', 'Bút {author}') on conflict (user_id) do nothing;
         insert into catalog.stories (id, slug, author_id, title, review_state,
                 published_chapter_count, last_chapter_at)
             values ('{story}', '{slug}', '{author}', 'Kiếm Tôn Vô Cực 🐉 <script>',
                 'approved', 1, '2027-01-15 10:00Z');
         insert into catalog.chapters (id, story_id, number, title, state, published_at,
                 current_revision_id, word_count)
             values ('{chapter}', '{story}', 1, 'Hồi 1', 'published', '2027-01-15 10:00Z',
                 '{revision}', 2);
         insert into catalog.chapter_revisions (id, chapter_id, revision_no, content, word_count,
                 created_by)
             values ('{revision}', '{chapter}', 1, '{{\"version\": 1, \"blocks\": []}}', 2,
                 '{author}')"
    );
    run(conn, &sql).await;
    (story, chapter)
}

/// The event of ID-02, as every module that listens to it receives it.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserDeleted {
    pub user_id: UserId,
}

impl Event for UserDeleted {
    const KIND: &'static str = "identity.user_deleted.v1";
}

/// Sends the event as identity does, and lets the worker of the program do all its jobs.
pub async fn delete_through_worker(db: &Db, modules: &[ModuleDef], user_id: UserId) {
    let registry = Arc::new(Registry::build(modules).expect("the parts fit together"));
    let listening = registry.subscribers(UserDeleted::KIND).len();
    assert_eq!(listening, 1, "one handler for {}", UserDeleted::KIND);
    let mut conn = db.pool().acquire().await.expect("a connection");
    platform::emit(&mut conn, &registry, &SystemClock, &UserDeleted { user_id })
        .await
        .expect("send the event");

    let stop = CancellationToken::new();
    let options = WorkerOptions {
        concurrency: 1,
        poll_interval: Duration::from_millis(10),
        lock_for: Duration::from_secs(120),
    };
    let ports = Arc::new(Ports::default());
    let work = run_worker_with_registry(db.clone(), ports, registry, options, stop.clone());
    let worker = tokio::spawn(work);
    let done = async {
        let mut tick = tokio::time::interval(Duration::from_millis(20));
        loop {
            tick.tick().await;
            let (open, failed): (i64, Option<String>) = sqlx::query_as(
                "select count(*) filter (where finished_at is null), max(last_error)
                 from platform.jobs where payload->>'event' = $1",
            )
            .bind(UserDeleted::KIND)
            .fetch_one(&mut *conn)
            .await
            .expect("read the jobs");
            assert_eq!(failed, None, "the handler failed");
            if open == 0 {
                return;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(20), done)
        .await
        .expect("the handler ends within 20 s");
    stop.cancel();
    worker.await.expect("the worker stops");
}

/// The tables of this schema in which this text still stands, in any column.
pub async fn tables_with(conn: &mut PgConnection, schema: &str, text: &str) -> Vec<String> {
    let tables: Vec<String> = sqlx::query_scalar(
        "select table_name::text from information_schema.tables where table_schema = $1
         order by 1",
    )
    .bind(schema)
    .fetch_all(&mut *conn)
    .await
    .expect("the tables");
    assert!(!tables.is_empty(), "{schema} has no tables");
    let mut found = Vec::new();
    for table in tables {
        let sql = format!("select count(*) from {schema}.{table} t where strpos(t::text, $1) > 0");
        let rows: i64 = sqlx::query_scalar(&sql)
            .bind(text)
            .fetch_one(&mut *conn)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
        if rows > 0 {
            found.push(table);
        }
    }
    found
}

/// Random numbers (SplitMix64). The seed is printed, so that a failure can be repeated.
pub struct Random(u64);

impl Random {
    pub fn new() -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let seed = u64::try_from(now.as_nanos() & u128::from(u64::MAX)).unwrap();
        println!("seed {seed}");
        Self(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// 0 to `end` - 1
    pub fn below(&mut self, end: usize) -> usize {
        usize::try_from(self.next() % end as u64).unwrap()
    }

    pub fn pick<T: Copy>(&mut self, list: &[T]) -> T {
        list[self.below(list.len())]
    }

    pub fn shuffle<T>(&mut self, list: &mut [T]) {
        for last in (1..list.len()).rev() {
            list.swap(last, self.below(last + 1));
        }
    }

    /// Not in the order of time, unlike `UserId::new`.
    pub fn uuid(&mut self) -> Uuid {
        Uuid::from_u64_pair(self.next(), self.next())
    }
}

/// All orders of the places 0 to `n` - 1.
pub fn orders(n: usize) -> Vec<Vec<usize>> {
    if n == 0 {
        return vec![Vec::new()];
    }
    let mut all = Vec::new();
    for shorter in orders(n - 1) {
        for place in 0..n {
            let mut order = shorter.clone();
            order.insert(place, n - 1);
            all.push(order);
        }
    }
    all
}

/// Counts what sqlx reports to `tracing`: one event for each statement.
#[derive(Clone, Default)]
struct Listener(Arc<AtomicUsize>);

impl tracing::Subscriber for Listener {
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

/// Counts the SQL statements of this thread while it lives. For tests with one thread.
pub struct Statements {
    listener: Listener,
    /// While there is only one subscriber in the program, `tracing` asks the thread that
    /// comes first to an event whether anybody listens, and keeps the answer for all. That
    /// may be the thread of another test, which says no. With two it asks the subscribers.
    _second: tracing::Dispatch,
    _guard: tracing::subscriber::DefaultGuard,
}

impl Statements {
    /// Proves on the way that it really counts.
    pub async fn count(conn: &mut PgConnection) -> Self {
        let listener = Listener::default();
        let second = tracing::Dispatch::new(listener.clone());
        let guard = tracing::subscriber::set_default(listener.clone());
        let counter = Self {
            listener,
            _second: second,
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
        self.listener.0.swap(0, Ordering::SeqCst)
    }
}

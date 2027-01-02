//! Shared by the acceptance tests of CM-02 in `catalog`, `community` and `stats`: connections
//! beside the pool, a wait for blocked connections, people and stories, random numbers, and
//! an ear for the log.
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this
//! file. CI installs it from `acceptance/packs/CM-02/`.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kernel::{StoryId, UserId};
use platform::testing::TestDb;
use sqlx::postgres::PgConnectOptions;
use sqlx::{ConnectOptions, PgConnection};
use time::OffsetDateTime;
use time::macros::datetime;
use tracing::field::{Field, Visit};
use uuid::Uuid;

/// 17:00 in Vietnam.
pub const NOW: OffsetDateTime = datetime!(2027-01-15 10:00 UTC);
/// Every wait ends after this time, so a wrong program fails and never hangs.
pub const DEADLINE: Duration = Duration::from_secs(20);

pub async fn run(conn: &mut PgConnection, sql: &str) {
    sqlx::raw_sql(sql)
        .execute(conn)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

pub async fn number(conn: &mut PgConnection, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(conn)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
}

/// Rows as text, in the order of the query.
pub async fn texts(conn: &mut PgConnection, sql: &str) -> Vec<String> {
    sqlx::query_scalar(sql)
        .fetch_all(conn)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
}

/// A connection that does not come from the pool of the program.
pub async fn beside(t: &TestDb) -> PgConnection {
    let url = std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL");
    let options: PgConnectOptions = url.parse().expect("valid test database URL");
    options
        .database(t.name())
        .connect()
        .await
        .expect("a connection beside the pool")
}

/// Waits until this many connections of the database wait for a lock.
pub async fn until_blocked(watcher: &mut PgConnection, wanted: i64) {
    let mut seen = 0;
    let wait = async {
        let mut tick = tokio::time::interval(Duration::from_millis(10));
        loop {
            tick.tick().await;
            seen = number(
                watcher,
                "select count(*) from pg_stat_activity
                 where datname = current_database() and wait_event_type = 'Lock'",
            )
            .await;
            if seen >= wanted {
                return;
            }
        }
    };
    let ended = tokio::time::timeout(DEADLINE, wait).await.is_ok();
    assert!(ended, "{seen} instead of {wanted} connections are blocked");
}

/// The result of this work, or a failure after the deadline.
pub async fn in_time<F: Future>(what: &str, work: F) -> F::Output {
    tokio::time::timeout(DEADLINE, work)
        .await
        .unwrap_or_else(|_| panic!("{what}: not done after {DEADLINE:?}"))
}

/// An account, and the profile of an author if `pen_name` is given.
pub async fn person(conn: &mut PgConnection, handle: &str, pen_name: Option<&str>) -> UserId {
    let id = UserId::new();
    run(
        conn,
        &format!(
            "insert into identity.users (id, handle, email, display_name, status)
             values ('{id}', '{handle}', '{handle}@example.com', 'Bạn {handle}', 'active')"
        ),
    )
    .await;
    if let Some(name) = pen_name {
        run(
            conn,
            &format!(
                "insert into catalog.author_profiles (user_id, pen_name)
                 values ('{id}', '{name}')"
            ),
        )
        .await;
    }
    id
}

/// A story that readers can see, without a row in `story_counters`.
pub async fn story(conn: &mut PgConnection, author: UserId) -> StoryId {
    story_with_id(conn, author, Uuid::now_v7()).await
}

pub async fn story_with_id(conn: &mut PgConnection, author: UserId, id: Uuid) -> StoryId {
    run(
        conn,
        &format!(
            "insert into catalog.stories (id, slug, author_id, title, review_state,
                 published_chapter_count, first_published_at, last_chapter_at)
             values ('{id}', 's-{id}', '{author}', 'Kiếm Tôn Vô Cực', 'approved', 3,
                 '2027-01-10 10:00Z', '2027-01-14 10:00Z')"
        ),
    )
    .await;
    StoryId::from_uuid(id)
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

    pub fn shuffle<T>(&mut self, list: &mut [T]) {
        for last in (1..list.len()).rev() {
            list.swap(last, self.below(last + 1));
        }
    }
}

/// log₂ Σ w · 2^(hours / 12), added up in a plain way around the latest event.
pub fn log_sum(events: &[(f64, f64)]) -> f64 {
    let last = events
        .iter()
        .map(|(hours, _)| *hours)
        .fold(f64::NEG_INFINITY, f64::max);
    if last == f64::NEG_INFINITY {
        return last;
    }
    let sum: f64 = events
        .iter()
        .map(|(hours, weight)| weight * ((hours - last) / 12.0).exp2())
        .sum();
    last / 12.0 + sum.log2()
}

/// Equal up to rounding (relative 10⁻⁹); an empty sum equals only an empty sum.
pub fn close(seen: f64, wanted: f64) -> bool {
    if wanted.is_infinite() || seen.is_infinite() {
        return seen == wanted;
    }
    (seen - wanted).abs() <= 1e-9 * wanted.abs().max(1.0)
}

/// One line of the log: its level and its fields by name.
#[derive(Clone, Debug)]
pub struct Line {
    pub level: tracing::Level,
    pub fields: BTreeMap<String, String>,
}

impl Visit for Line {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.fields
            .insert(field.name().to_owned(), value.to_owned());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        self.fields
            .insert(field.name().to_owned(), format!("{value:?}"));
    }
}

#[derive(Clone, Default)]
struct Listener(Arc<Mutex<Vec<Line>>>);

impl tracing::Subscriber for Listener {
    fn enabled(&self, meta: &tracing::Metadata<'_>) -> bool {
        *meta.level() <= tracing::Level::WARN && !meta.target().starts_with("sqlx")
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        let mut line = Line {
            level: *event.metadata().level(),
            fields: BTreeMap::new(),
        };
        event.record(&mut line);
        self.0.lock().unwrap().push(line);
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// Hears the `WARN` and `ERROR` lines of this thread while it lives. For tests with one thread.
pub struct Ear {
    listener: Listener,
    /// With only one subscriber in the program, `tracing` asks the first thread that comes to
    /// a line and keeps its answer for all. With two it asks every time.
    _second: tracing::Dispatch,
    _guard: tracing::subscriber::DefaultGuard,
}

impl Ear {
    /// Proves on the way that it really hears.
    pub fn listen() -> Self {
        let listener = Listener::default();
        let second = tracing::Dispatch::new(listener.clone());
        let guard = tracing::subscriber::set_default(listener.clone());
        let ear = Self {
            listener,
            _second: second,
            _guard: guard,
        };
        tracing::warn!(probe = "probe", "the test listens");
        assert_eq!(ear.taken().len(), 1, "the log is not heard");
        ear
    }

    /// What was logged since the last call.
    pub fn taken(&self) -> Vec<Line> {
        std::mem::take(&mut *self.listener.0.lock().unwrap())
    }

    /// The lines of this level since the last call as `story counter`, sorted.
    pub fn named(&self, level: tracing::Level, key: &str) -> Vec<String> {
        let mut lines: Vec<String> = self
            .taken()
            .iter()
            .filter(|line| line.level == level)
            .map(|line| {
                let field = |name: &str| line.fields.get(name).cloned().unwrap_or_default();
                format!("{} {}", field(key), field("counter"))
            })
            .collect();
        lines.sort();
        lines
    }
}

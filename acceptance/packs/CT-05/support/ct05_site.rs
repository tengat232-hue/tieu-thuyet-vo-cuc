//! Shared by the discovery tests of CT-05: the two routes on a database of their own, a
//! clock that the test moves, and a counter of SQL statements.
//!
//! PROTECTED: a module branch must not change this file.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, header};
use http_body_util::BodyExt;
use kernel::{FixedClock, RequestId, Timestamp};
use platform::jobs::JobContext;
use platform::testing::TestDb;
use platform::{AppState, Config, ModuleDef, Ports, Registry};
use serde_json::{Value, json};
use sqlx::{Connection, PgConnection};
use time::OffsetDateTime;
use time::macros::datetime;
use tower::ServiceExt;
use uuid::Uuid;

/// Half past the minute: the first second of a window of 30 seconds.
pub const NOW: OffsetDateTime = datetime!(2027-01-15 10:00:30 UTC);
pub const PUBLIC_30: &str = "public, s-maxage=30";

/// The caches belong to the process, so one test runs at a time.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// No two tests ask at the same moment, so none gets an answer that another one cached.
static DAYS: AtomicUsize = AtomicUsize::new(0);

fn modules() -> Vec<ModuleDef> {
    let mut all = vec![catalog::module(), discovery::module()];
    all.extend_from_slice(catalog::api::PARTS);
    all.extend_from_slice(discovery::api::PARTS);
    all
}

#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub status: u16,
    pub cache: String,
    pub retry_after: String,
    pub text: String,
}

impl Answer {
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or_else(|e| panic!("{e}: {self:?}"))
    }
}

// The fields are dropped from top to bottom: the turn ends when the database is gone.
pub struct Site {
    pub app: Router,
    pub clock: Arc<FixedClock>,
    pub t: TestDb,
    registry: Arc<Registry>,
    _turn: tokio::sync::MutexGuard<'static, ()>,
}

impl Site {
    pub async fn new() -> Self {
        let turn = TURN.lock().await;
        catalog::api::testing::clear_caches();
        discovery::api::testing::clear_suggestions();
        let t = TestDb::new().await;
        let clock = Arc::new(FixedClock::new(Timestamp::from_offset(NOW)));
        let days = DAYS.fetch_add(1, Ordering::Relaxed) as u64;
        clock.advance(Duration::from_secs(days * 86_400));
        let settings = [
            ("VOCUC_DATABASE_URL", "postgres://nobody@127.0.0.1:1/none"),
            ("VOCUC_PUBLIC_ORIGIN", "https://thuvienvocuc.example"),
        ];
        let settings = settings.map(|(key, value)| (key.to_owned(), value.to_owned()));
        let settings: HashMap<String, String> = settings.into();
        let all = modules();
        let registry = Arc::new(Registry::build(&all).expect("the parts fit together"));
        let state = AppState {
            db: t.db.clone(),
            ports: Arc::new(Ports::default()),
            config: Arc::new(Config::from_map(&settings).expect("test config")),
            clock: clock.clone(),
            registry: registry.clone(),
        };
        let routes = discovery::api::PARTS
            .iter()
            .fold(Router::new(), |router, part| (part.routes)(router));
        let app = Router::new()
            .nest("/api/v1", routes)
            .layer(axum::Extension(RequestId("acc-ct-05".to_owned())))
            .with_state(state);
        Self {
            app,
            clock,
            t,
            registry,
            _turn: turn,
        }
    }

    /// A connection beside the pool.
    pub async fn own_conn(&self) -> PgConnection {
        let admin = std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL");
        let mut url = url::Url::parse(&admin).expect("valid test database URL");
        url.set_path(self.t.name());
        PgConnection::connect(url.as_str()).await.expect("connect")
    }

    pub fn later(&self, seconds: u64) {
        self.clock.advance(Duration::from_secs(seconds));
    }

    /// `path` without `/api/v1`.
    pub async fn get(&self, path: &str) -> Answer {
        get(self.app.clone(), path.to_owned()).await
    }

    pub async fn ok(&self, path: &str) -> Value {
        let answer = self.get(path).await;
        assert_eq!(answer.status, 200, "{path}: {answer:?}");
        assert_eq!(answer.cache, PUBLIC_30, "{path}");
        answer.json()
    }

    /// The job of the catalog that writes the rows of the search.
    pub async fn refresh(&self) {
        let all = modules();
        let job = all
            .iter()
            .flat_map(|module| module.jobs)
            .find(|job| job.kind == "catalog.refresh_search");
        let context = JobContext {
            db: self.t.db.clone(),
            clock: self.clock.clone(),
            job_id: 1,
            attempt: 1,
            ports: Arc::new(Ports::default()),
            registry: self.registry.clone(),
        };
        let done = (job.expect("the job of the search").handler)(context, json!({})).await;
        assert!(done.is_ok(), "the job of the search failed");
    }

    /// Visible stories: title and reads. The first one has the smallest id.
    pub async fn stories(&self, stories: &[(&str, i64)]) -> Vec<Uuid> {
        let mut conn = self.own_conn().await;
        let author: Uuid = sqlx::query_scalar(
            "insert into catalog.author_profiles (user_id, pen_name) values ($1, 'Mộc Lan')
             on conflict (pen_name) do update set pen_name = excluded.pen_name returning user_id",
        )
        .bind(Uuid::now_v7())
        .fetch_one(&mut conn)
        .await
        .expect("insert author");
        let ids: Vec<Uuid> = stories.iter().map(|_| Uuid::now_v7()).collect();
        let titles: Vec<String> = stories.iter().map(|(title, _)| (*title).into()).collect();
        let reads: Vec<i64> = stories.iter().map(|(_, reads)| *reads).collect();
        sqlx::query(
            "with made as (
                 insert into catalog.stories (id, slug, author_id, title, review_state,
                     published_chapter_count, first_published_at, last_chapter_at)
                 select id, 'truyen-' || id, $4, title, 'approved', 1, $5, $5
                 from unnest($1::uuid[], $2::text[]) t (id, title) returning id)
             insert into catalog.story_counters (story_id, total_reads)
             select made.id, t.reads from made
             join unnest($1::uuid[], $3::bigint[]) t (id, reads) on t.id = made.id",
        )
        .bind(&ids)
        .bind(titles)
        .bind(reads)
        .bind(author)
        .bind(NOW - time::Duration::days(1))
        .execute(&mut conn)
        .await
        .expect("insert stories");
        ids
    }
}

pub async fn get(app: Router, path: String) -> Answer {
    let request = Request::builder()
        .uri(format!("/api/v1{path}"))
        .body(Body::empty())
        .unwrap_or_else(|e| panic!("{path}: {e}"));
    let answer = tokio::time::timeout(Duration::from_secs(30), app.oneshot(request)).await;
    let answer = answer.expect("the answer takes too long");
    let answer = answer.expect("an answer");
    let status = answer.status().as_u16();
    let [cache, retry_after] = [header::CACHE_CONTROL, header::RETRY_AFTER].map(|name| {
        let value = answer.headers().get(name);
        value.map_or_else(String::new, |v| v.to_str().unwrap().to_owned())
    });
    let bytes = answer.into_body().collect().await.unwrap().to_bytes();
    Answer {
        status,
        cache,
        retry_after,
        text: String::from_utf8(bytes.to_vec()).expect("UTF-8"),
    }
}

/// One value of a query string.
pub fn escaped(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}

pub async fn run(conn: &mut PgConnection, sql: &str) {
    sqlx::raw_sql(sql)
        .execute(conn)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

/// How many connections to this database wait for a lock.
pub async fn waiting(conn: &mut PgConnection) -> i64 {
    sqlx::query_scalar(
        "select count(*) from pg_stat_activity
         where datname = current_database() and wait_event_type = 'Lock'",
    )
    .fetch_one(conn)
    .await
    .expect("activity")
}

pub async fn until_waiting(conn: &mut PgConnection, count: i64) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let now = waiting(conn).await;
        if now >= count {
            return;
        }
        assert!(Instant::now() < deadline, "{now} of {count} wait for the lock");
        // pack-lint: allow-sleep asks PostgreSQL again, until the deadline above
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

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

/// Counts the SQL statements of this thread while it lives: sqlx reports each one.
/// For tests on one thread only.
pub struct Statements {
    listener: Listener,
    _guard: tracing::subscriber::DefaultGuard,
}

impl Statements {
    pub fn listen() -> Self {
        let listener = Listener::default();
        Self {
            _guard: tracing::subscriber::set_default(listener.clone()),
            listener,
        }
    }

    /// The number since the last call.
    pub fn taken(&self) -> usize {
        self.listener.0.swap(0, Ordering::SeqCst)
    }
}

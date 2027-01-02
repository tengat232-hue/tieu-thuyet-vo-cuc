//! Shared by the acceptance tests of LB-01: the routes of `library` on a database of
//! their own, with the rights of the application, a clock that the test moves, a gate
//! that makes races certain, and a counter for SQL statements.
//!
//! PROTECTED: a module branch must not change this file.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::Request;
use kernel::{
    Actor, Capability, ChapterId, FixedClock, RequestId, RoleKey, StoryId, Timestamp, UserId,
};
use platform::testing::TestDb;
use platform::{AppState, Config, Db, ModuleDef, Ports, Registry};
use serde_json::{Value, json};
use sqlx::pool::PoolConnection;
use sqlx::{PgPool, Postgres};
use time::OffsetDateTime;
use time::macros::datetime;
use tokio::task::JoinSet;
use tokio::time::{Instant, timeout};
use tower::ServiceExt;
use uuid::Uuid;

pub const NOW: OffsetDateTime = datetime!(2027-01-15 10:00 UTC);
/// Nothing may take longer than this.
pub const LIMIT: Duration = Duration::from_secs(20);
/// The connections of the application, so as many requests can wait at a lock at once.
pub const POOL: usize = 5;

pub const SAVED: (u16, &str) = (204, "");
pub const FOUND: (u16, &str) = (200, "");
pub const INVALID: (u16, &str) = (422, "library.invalid");
pub const NO_STORY: (u16, &str) = (404, "library.story_not_found");

/// Everything that the library declares.
pub fn modules() -> Vec<ModuleDef> {
    let mut all = vec![library::module()];
    all.extend_from_slice(library::api::PARTS);
    all
}

/// `seconds` after the start of the clock, as the API writes it.
pub fn at(seconds: i64) -> Value {
    json!(Timestamp::from_offset(
        NOW + time::Duration::seconds(seconds)
    ))
}

/// Numbers that look random and are the same for the same seed (SplitMix64).
pub struct Dice(pub u64);

impl Dice {
    /// A number from 0 to `below` - 1.
    pub fn roll(&mut self, below: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        usize::try_from(z % below as u64).expect("a small number")
    }

    pub fn shuffle<T>(&mut self, list: &mut [T]) {
        for last in (1..list.len()).rev() {
            let other = self.roll(last + 1);
            list.swap(last, other);
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub status: u16,
    pub text: String,
    pub body: Value,
}

impl Answer {
    /// Status and code; the code is empty when there is no error.
    pub fn seen(&self) -> (u16, &str) {
        let code = self.body["error"]["code"].as_str().unwrap_or_default();
        (self.status, code)
    }

    /// The answer must be 422 and blame exactly these fields.
    pub fn blames(&self, fields: Value) {
        assert_eq!(self.seen(), INVALID, "{fields}: {}", self.text);
        assert_eq!(self.body["error"]["fields"], fields, "{}", self.text);
    }
}

fn reader(id: UserId) -> Actor {
    Actor::User {
        id,
        roles: vec![RoleKey("reader".to_owned())],
        capabilities: [Capability::LibraryManage].into_iter().collect(),
        // A reader without a confirmed address has a shelf too.
        verified: false,
        mfa_at: None,
        is_owner: false,
    }
}

/// One request; `who` is nobody for a guest, `path` comes without `/api/v1`.
pub async fn ask(
    app: Router,
    who: Option<UserId>,
    method: &'static str,
    path: String,
    body: Value,
) -> Answer {
    let actor = who.map_or(Actor::Guest { device: None }, reader);
    let request = Request::builder()
        .method(method)
        .uri(format!("/api/v1{path}"))
        .header("content-type", "application/json")
        .extension(actor)
        .body(if body.is_null() {
            Body::empty()
        } else {
            Body::from(body.to_string())
        })
        .unwrap_or_else(|e| panic!("{path}: {e}"));
    let response = timeout(LIMIT, app.oneshot(request))
        .await
        .unwrap_or_else(|_| panic!("{method} {path} hangs"))
        .expect("an answer");
    let status = response.status().as_u16();
    let bytes = to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("the body");
    Answer {
        status,
        text: String::from_utf8(bytes.to_vec()).expect("UTF-8"),
        body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    }
}

pub struct Story {
    pub id: StoryId,
    pub slug: String,
    pub chapters: Vec<ChapterId>,
}

pub struct Site {
    pub app: Router,
    pub state: AppState,
    pub clock: Arc<FixedClock>,
    /// The view of the test. The application has a pool of its own with fewer rights.
    pub look: PgPool,
    pub author: UserId,
    db: TestDb,
}

impl Site {
    pub async fn new() -> Self {
        let db = TestDb::new().await;
        let look = db.db.pool().clone();
        sqlx::raw_sql(
            "do $$ begin
                 create role vocuc_app;
             -- Roles belong to the server: a test in another database may be first.
             exception when duplicate_object or unique_violation then null;
             end $$;
             grant usage on schema library, catalog, identity, media to vocuc_app;
             grant select, insert, update, delete on all tables in schema library to vocuc_app;
             grant select on all tables in schema catalog, identity, media to vocuc_app",
        )
        .execute(&look)
        .await
        .expect("give the rights");
        let config = Config::from_map(&HashMap::from([
            ("VOCUC_DATABASE_URL".to_owned(), app_url(db.name())),
            ("VOCUC_DB_POOL".to_owned(), POOL.to_string()),
            (
                "VOCUC_PUBLIC_ORIGIN".to_owned(),
                "https://thuvienvocuc.example".to_owned(),
            ),
        ]))
        .expect("valid test config");
        let clock = Arc::new(FixedClock::new(Timestamp::from_offset(NOW)));
        let modules = modules();
        let state = AppState {
            db: Db::connect(&config).await.expect("connect as vocuc_app"),
            ports: Arc::new(Ports::default()),
            config: Arc::new(config),
            clock: clock.clone(),
            registry: Arc::new(Registry::build(&modules).expect("the parts fit together")),
        };
        let routes = modules
            .iter()
            .fold(Router::new(), |router, module| (module.routes)(router));
        let app = Router::new()
            .nest("/api/v1", routes)
            // The same number for all, so two answers can be compared as they are.
            .layer(axum::Extension(RequestId("acc-lb-01".to_owned())))
            .with_state(state.clone());
        let author = UserId::new();
        sqlx::query(
            "with account as (
                 insert into identity.users (id, handle, email, display_name, status)
                 values ($1, 'chi', 'chi@example.com', 'Chi', 'active'))
             insert into catalog.author_profiles (user_id, pen_name) values ($1, 'Mộc Lan')",
        )
        .bind(author.as_uuid())
        .execute(&look)
        .await
        .expect("insert the author");
        Self {
            app,
            state,
            clock,
            look,
            author,
            db,
        }
    }

    /// A pool of `size` connections with the rights of the application.
    pub async fn crowd(&self, size: u32) -> PgPool {
        sqlx::postgres::PgPoolOptions::new()
            .max_connections(size)
            .acquire_timeout(LIMIT)
            .connect(&app_url(self.db.name()))
            .await
            .expect("connect the crowd")
    }

    pub async fn conn(&self) -> PoolConnection<Postgres> {
        self.state.db.acquire().await.expect("a connection")
    }

    pub async fn sql(&self, sql: &str) {
        sqlx::raw_sql(sql)
            .execute(&self.look)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
    }

    pub async fn number(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(&self.look)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"))
    }

    pub async fn send(
        &self,
        who: UserId,
        method: &'static str,
        path: impl Into<String>,
        body: Value,
    ) -> Answer {
        ask(self.app.clone(), Some(who), method, path.into(), body).await
    }

    /// The answer must be 200.
    pub async fn get(&self, who: UserId, path: impl Into<String>) -> Value {
        let path = path.into();
        let answer = self.send(who, "GET", path.clone(), Value::Null).await;
        assert_eq!(answer.status, 200, "{path}: {}", answer.text);
        answer.body
    }

    /// All items of a list with pages of 20. `query` ends with `?` or `&`.
    pub async fn walk(&self, who: UserId, query: &str) -> Vec<Value> {
        let mut items = Vec::new();
        let mut page = self.get(who, query).await;
        loop {
            let more = page["items"].as_array().expect("items").clone();
            let last = page["nextCursor"].is_null();
            assert!(
                more.len() == 20 || last && more.len() < 20,
                "{query}: a page of {} items",
                more.len()
            );
            assert!(!more.is_empty() || items.is_empty(), "{query}: empty page");
            items.extend(more);
            assert!(items.len() <= 3_000, "{query}: the pages never end");
            let Some(cursor) = page["nextCursor"].as_str() else {
                return items;
            };
            page = self.get(who, format!("{query}cursor={cursor}")).await;
        }
    }

    /// Saves the progress; the answer must be 204.
    pub async fn read(&self, who: UserId, story: &Story, chapter: u32, seconds: i64) {
        let answer = self
            .send(
                who,
                "PUT",
                format!("/me/progress/{}", story.id),
                json!({"chapterNumber": chapter, "paragraphId": "p1", "at": at(seconds)}),
            )
            .await;
        assert_eq!(answer.seen(), SAVED, "{}", answer.text);
    }

    /// Changes the shelf; the answer must be 204.
    pub async fn put(&self, who: UserId, story: &Story, flags: Value) {
        let path = format!("/me/library/{}", story.id);
        let answer = self.send(who, "PUT", path, flags).await;
        assert_eq!(answer.seen(), SAVED, "{}", answer.text);
    }

    /// A visible story with this many published chapters, each with the paragraphs `p1`
    /// and `p2`.
    pub async fn story(&self, title: &str, chapters: i32) -> Story {
        let id = StoryId::new();
        let slug = format!("truyen-{id}");
        sqlx::query(
            "insert into catalog.stories (id, slug, author_id, title, review_state,
                 published_chapter_count, last_chapter_at)
             values ($1, $2, $3, $4, 'approved', $5, $6)",
        )
        .bind(id.as_uuid())
        .bind(&slug)
        .bind(self.author.as_uuid())
        .bind(title)
        .bind(chapters)
        .bind(NOW)
        .execute(&self.look)
        .await
        .unwrap_or_else(|e| panic!("insert {title}: {e}"));
        let mut ids = Vec::new();
        for number in 1..=chapters {
            let (chapter, revision) = (ChapterId::new(), Uuid::now_v7());
            sqlx::query(
                "insert into catalog.chapters (id, story_id, number, title, state,
                     published_at, current_revision_id, word_count)
                 values ($1, $2, $3, 'Chương ' || $3, 'published', $4, $5, 2)",
            )
            .bind(chapter.as_uuid())
            .bind(id.as_uuid())
            .bind(number)
            .bind(NOW)
            .bind(revision)
            .execute(&self.look)
            .await
            .expect("insert a chapter");
            sqlx::query(
                "insert into catalog.chapter_revisions
                     (id, chapter_id, revision_no, content, word_count, created_by)
                 values ($1, $2, 1, $3, 2, $4)",
            )
            .bind(revision)
            .bind(chapter.as_uuid())
            .bind(json!({"version": 1, "blocks": [
                {"id": "p1", "type": "paragraph", "text": "Một", "marks": []},
                {"id": "p2", "type": "paragraph", "text": "Hai", "marks": []},
            ]}))
            .bind(self.author.as_uuid())
            .execute(&self.look)
            .await
            .expect("insert a revision");
            ids.push(chapter);
        }
        Story {
            id,
            slug,
            chapters: ids,
        }
    }

    /// Ids that lead nowhere: unknown, hidden, deleted, and without a published chapter.
    pub async fn closed_stories(&self) -> Vec<(&'static str, StoryId)> {
        let mut closed = vec![("unknown", StoryId::new())];
        for (what, change) in [
            ("hidden", "review_state = 'hidden'"),
            ("deleted", "deleted_at = now()"),
            ("draft", "review_state = 'draft'"),
            ("no chapter", "published_chapter_count = 0"),
        ] {
            let story = self.story(what, 1).await;
            self.change(&story, change).await;
            closed.push((what, story.id));
        }
        closed
    }

    pub async fn change(&self, story: &Story, change: &str) {
        let id = story.id;
        self.sql(&format!(
            "update catalog.stories set {change} where id = '{id}'"
        ))
        .await;
    }

    /// Every row of the library as text. Two equal texts: nothing changed.
    pub async fn picture(&self) -> String {
        let mut all = String::new();
        for table in [
            "library_entries",
            "reading_progress",
            "story_reads",
            "bookmarks",
        ] {
            let rows: String = sqlx::query_scalar(&format!(
                "select coalesce(string_agg(t::text, e'\\n' order by t::text), '')
                 from library.{table} t"
            ))
            .fetch_one(&self.look)
            .await
            .expect("read a table");
            all += &format!("{table}:\n{rows}\n");
        }
        all
    }

    /// Returns when this many connections wait for a lock.
    pub async fn waiting(&self, count: i64) {
        let end = Instant::now() + LIMIT;
        let sql = "select count(*) from pg_stat_activity
                   where datname = current_database() and wait_event_type = 'Lock'";
        loop {
            let now = self.number(sql).await;
            if now >= count {
                return;
            }
            assert!(Instant::now() < end, "only {now} of {count} wait");
            tokio::task::yield_now().await;
        }
    }

    /// From now on every insert into `table` waits until the gate opens. What the
    /// statement has read before, it has read: this makes a lost race certain.
    pub async fn close_gate(&self, table: &str) -> Gate {
        self.sql(&format!(
            "create or replace function public.acc_gate() returns trigger
             language plpgsql as $$ begin
                 perform pg_advisory_xact_lock_shared(51, 1);
                 return new;
             end $$;
             create or replace trigger acc_gate before insert on {table}
                 for each row execute function public.acc_gate()"
        ))
        .await;
        let mut conn = self.look.acquire().await.expect("a connection");
        sqlx::query("select pg_advisory_lock(51, 1)")
            .execute(&mut *conn)
            .await
            .expect("close the gate");
        Gate { conn }
    }
}

pub struct Gate {
    conn: PoolConnection<Postgres>,
}

impl Gate {
    pub async fn open(mut self) {
        let open: bool = sqlx::query_scalar("select pg_advisory_unlock(51, 1)")
            .fetch_one(&mut *self.conn)
            .await
            .expect("open the gate");
        assert!(open, "the gate was closed");
    }
}

/// The answers of all requests, sorted by status.
pub async fn finish(running: JoinSet<Answer>) -> Vec<Answer> {
    let mut answers = timeout(LIMIT, running.join_all())
        .await
        .expect("the requests end");
    answers.sort_by_key(|answer| answer.status);
    answers
}

fn app_url(database: &str) -> String {
    let admin =
        std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL must be set");
    let mut url = url::Url::parse(&admin).expect("valid test database URL");
    url.set_path(database);
    url.query_pairs_mut()
        .append_pair("options", "-c role=vocuc_app");
    url.into()
}

/// Counts the statements that sqlx reports on this thread. Needs a runtime with one
/// thread, the default of `tokio::test`.
pub struct Statements {
    count: Arc<AtomicUsize>,
    _guard: tracing::subscriber::DefaultGuard,
}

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

impl Statements {
    /// Proves on the way that it really counts.
    pub async fn count(site: &Site) -> Self {
        let count = Arc::new(AtomicUsize::new(0));
        let guard = tracing::subscriber::set_default(Listener(count.clone()));
        let counter = Self {
            count,
            _guard: guard,
        };
        let mut conn = site.conn().await;
        counter.taken();
        for _ in 0..2 {
            sqlx::query("select 1")
                .execute(&mut *conn)
                .await
                .expect("a statement");
        }
        assert_eq!(counter.taken(), 2, "sqlx no longer reports its statements");
        counter
    }

    /// The statements since the last call.
    pub fn taken(&self) -> usize {
        self.count.swap(0, Ordering::SeqCst)
    }
}

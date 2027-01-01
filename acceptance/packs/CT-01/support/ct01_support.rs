//! Shared by the acceptance tests of CT-01: the public routes of the catalog on a
//! database of their own, a clock that the test moves, and an ear for query plans.
//!
//! PROTECTED: a module branch must not change this file.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, header};
use catalog::api::testing;
use governance::api::{SettingKey, set_setting};
use http_body_util::BodyExt;
use kernel::{
    Block, BlockDocument, BlockType, FixedClock, ParagraphId, RequestId, Timestamp, UserId,
};
use platform::jobs::JobContext;
use platform::testing::TestDb;
use platform::{AppState, Config, Db, ModuleDef, Ports, Registry};
use serde_json::{Value, json};
use sqlx::pool::PoolConnection;
use sqlx::{PgConnection, Postgres};
use time::OffsetDateTime;
use time::macros::datetime;
use tower::ServiceExt;
use uuid::Uuid;

pub const NOW: OffsetDateTime = datetime!(2027-01-15 10:00 UTC);
pub const PUBLIC_60: &str = "public, s-maxage=60, stale-while-revalidate=300";
pub const PUBLIC_30: &str = "public, s-maxage=30";
/// The job that puts the order of the lists in place.
pub const ORDER_JOB: &str = "catalog.refresh_list_order";

/// The settings and the caches belong to the process, so one test runs at a time.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Everything that the catalog declares.
pub fn modules() -> Vec<ModuleDef> {
    let mut all = vec![catalog::module()];
    all.extend_from_slice(catalog::api::PARTS);
    all
}

#[derive(Debug, PartialEq)]
pub struct Answer {
    pub status: u16,
    pub cache: String,
    pub text: String,
}

impl Answer {
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or_else(|e| panic!("{e}: {self:?}"))
    }

    pub fn code(&self) -> String {
        self.json()["error"]["code"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }
}

// The fields are dropped from top to bottom: the turn ends when the database is gone.
pub struct World {
    pub t: TestDb,
    pub clock: Arc<FixedClock>,
    app: Router,
    _turn: tokio::sync::MutexGuard<'static, ()>,
}

fn config(url: &str) -> Config {
    Config::from_map(&HashMap::from([
        ("VOCUC_DATABASE_URL".to_owned(), url.to_owned()),
        (
            "VOCUC_PUBLIC_ORIGIN".to_owned(),
            "https://thuvienvocuc.example".to_owned(),
        ),
    ]))
    .expect("test config")
}

impl World {
    /// Nothing is blocked and no cache holds anything, whatever an earlier test left.
    pub async fn new() -> Self {
        let turn = TURN.lock().await;
        let t = TestDb::new().await;
        let clock = Arc::new(FixedClock::new(Timestamp::from_offset(NOW)));
        let app = router(state(t.db.clone(), clock.clone()));
        let world = Self {
            t,
            clock,
            app,
            _turn: turn,
        };
        world.block(&[]).await;
        testing::clear_caches();
        world
    }

    pub async fn conn(&self) -> PoolConnection<Postgres> {
        self.t.db.pool().acquire().await.expect("a connection")
    }

    pub fn state(&self) -> AppState {
        state(self.t.db.clone(), self.clock.clone())
    }

    /// `path` without `/api/v1`.
    pub async fn get(&self, path: &str) -> Answer {
        get(&self.app, path).await
    }

    /// The answer must be 200.
    pub async fn ok(&self, path: &str) -> Value {
        let answer = self.get(path).await;
        assert_eq!(answer.status, 200, "{path}: {answer:?}");
        answer.json()
    }

    /// Writes the list of blocked tags. This process sees it at once.
    pub async fn block(&self, tags: &[&str]) {
        let key = SettingKey::CatalogBlockedTags;
        set_setting(&mut *self.conn().await, key, &json!(tags), None)
            .await
            .unwrap_or_else(|e| panic!("block {tags:?}: {e}"));
    }

    pub fn later(&self, seconds: u64) {
        self.clock.advance(Duration::from_secs(seconds));
    }

    /// Runs the job that puts the order of the lists in place, as the worker does.
    pub async fn refresh_order(&self) {
        let all = modules();
        let job = all
            .iter()
            .flat_map(|module| module.jobs)
            .find(|job| job.kind == ORDER_JOB)
            .unwrap_or_else(|| panic!("no job {ORDER_JOB}"));
        let context = JobContext {
            db: self.t.db.clone(),
            clock: self.clock.clone(),
            job_id: 1,
            attempt: 1,
            ports: Arc::new(Ports::default()),
            registry: Arc::new(Registry::build(&all).expect("the parts fit together")),
        };
        let done = (job.handler)(context, json!({})).await;
        assert!(done.is_ok(), "{ORDER_JOB} failed");
    }

    /// The same routes on connections that report the plan of every query.
    pub async fn with_plans(&self) -> (Router, Plans) {
        let admin = std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL");
        let mut url = url::Url::parse(&admin).expect("valid test database URL");
        url.set_path(self.t.name());
        url.query_pairs_mut().append_pair(
            "options",
            "-c session_preload_libraries=auto_explain -c auto_explain.log_min_duration=0 \
             -c auto_explain.log_level=notice -c auto_explain.log_format=json \
             -c auto_explain.log_analyze=on -c auto_explain.log_buffers=on \
             -c auto_explain.log_timing=off",
        );
        let plans = Plans::listen();
        let db = Db::connect(&config(url.as_str())).await.expect("connect");
        let stories: i64 = sqlx::query_scalar("select count(*) from catalog.stories")
            .fetch_one(db.pool())
            .await
            .expect("count");
        let cost = plans.taken();
        assert!(cost.blocks > 0 && stories > 0, "no plan is reported");
        (router(state(db, self.clock.clone())), plans)
    }
}

fn state(db: Db, clock: Arc<FixedClock>) -> AppState {
    AppState {
        db,
        ports: Arc::new(Ports::default()),
        // The handlers get their pool from the state; this address is never used.
        config: Arc::new(config("postgres://nobody@127.0.0.1:1/none")),
        clock,
        registry: Arc::new(Registry::build(&modules()).expect("the parts fit together")),
    }
}

fn router(state: AppState) -> Router {
    let routes = modules()
        .iter()
        .fold(Router::new(), |router, module| (module.routes)(router));
    Router::new()
        .nest("/api/v1", routes)
        .layer(axum::Extension(RequestId("acc-ct-01".to_owned())))
        .with_state(state)
}

pub async fn get(app: &Router, path: &str) -> Answer {
    let request = Request::builder()
        .uri(format!("/api/v1{path}"))
        .body(Body::empty())
        .unwrap_or_else(|e| panic!("{path}: {e}"));
    let answer = app.clone().oneshot(request).await.expect("an answer");
    let status = answer.status().as_u16();
    let cache = answer
        .headers()
        .get(header::CACHE_CONTROL)
        .map(|value| value.to_str().unwrap().to_owned())
        .unwrap_or_default();
    let bytes = answer.into_body().collect().await.unwrap().to_bytes();
    Answer {
        status,
        cache,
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

/// An author without an account.
pub async fn author(conn: &mut PgConnection, pen_name: &str) -> UserId {
    let id = UserId::new();
    sqlx::query("insert into catalog.author_profiles (user_id, pen_name) values ($1, $2)")
        .bind(id)
        .bind(pen_name)
        .execute(conn)
        .await
        .expect("insert author");
    id
}

pub struct NewStory<'a> {
    pub slug: &'a str,
    pub state: &'a str,
    /// State of chapter 1, its only chapter.
    pub chapter: &'a str,
    /// Readers could once see it.
    pub was_public: bool,
    pub deleted: bool,
}

impl<'a> NewStory<'a> {
    pub fn public(slug: &'a str) -> Self {
        Self {
            slug,
            state: "approved",
            chapter: "published",
            was_public: true,
            deleted: false,
        }
    }

    pub async fn insert(&self, conn: &mut PgConnection, author: UserId) -> Uuid {
        let (story, chapter, revision) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
        let published = self.chapter == "published";
        sqlx::query(
            "insert into catalog.stories (id, slug, author_id, title, review_state,
                 published_chapter_count, word_count, first_published_at, last_chapter_at,
                 deleted_at)
             values ($1, $2, $3, 'Truyện ' || $2, $4::text::catalog.review_state, $5, 3, $6, $7,
                 $8)",
        )
        .bind(story)
        .bind(self.slug)
        .bind(author)
        .bind(self.state)
        .bind(i32::from(published))
        .bind(self.was_public.then_some(NOW))
        .bind(NOW)
        .bind(self.deleted.then_some(NOW))
        .execute(&mut *conn)
        .await
        .unwrap_or_else(|e| panic!("insert {}: {e}", self.slug));
        sqlx::query(
            "insert into catalog.chapters (id, story_id, number, title, state, published_at,
                 current_revision_id, word_count)
             values ($1, $2, 1, 'Chương đầu', $3::text::catalog.chapter_state, $4, $5, 3)",
        )
        .bind(chapter)
        .bind(story)
        .bind(self.chapter)
        .bind(NOW)
        .bind(revision)
        .execute(&mut *conn)
        .await
        .expect("insert chapter");
        let document = BlockDocument {
            version: 1,
            blocks: vec![Block {
                id: ParagraphId::new("p1"),
                kind: BlockType::Paragraph,
                text: "Trời vừa sáng.".to_owned(),
                marks: Vec::new(),
            }],
        };
        sqlx::query(
            "insert into catalog.chapter_revisions
                 (id, chapter_id, revision_no, content, word_count, created_by)
             values ($1, $2, 1, $3, 3, $4)",
        )
        .bind(revision)
        .bind(chapter)
        .bind(serde_json::to_value(&document).unwrap())
        .bind(author)
        .execute(conn)
        .await
        .expect("insert revision");
        story
    }
}

pub async fn genre(conn: &mut PgConnection, id: i16, parent: Option<i16>, slug: &str, place: i32) {
    sqlx::query(
        "insert into catalog.genres (id, parent_id, slug, name, sort_order)
         values ($1, $2, $3, 'Loại ' || $3, $4)",
    )
    .bind(id)
    .bind(parent)
    .bind(slug)
    .bind(place)
    .execute(conn)
    .await
    .unwrap_or_else(|e| panic!("insert genre {slug}: {e}"));
}

pub async fn in_genres(conn: &mut PgConnection, story: Uuid, genres: &[i16]) {
    sqlx::query(
        "insert into catalog.story_genres (story_id, genre_id) select $1, unnest($2::smallint[])",
    )
    .bind(story)
    .bind(genres)
    .execute(conn)
    .await
    .expect("genres of a story");
}

pub async fn with_tags(conn: &mut PgConnection, story: Uuid, tags: &[Uuid]) {
    sqlx::query("insert into catalog.story_tags (story_id, tag_id) select $1, unnest($2::uuid[])")
        .bind(story)
        .bind(tags)
        .execute(conn)
        .await
        .expect("tags of a story");
}

/// `SplitMix64`: the same numbers for the same seed.
pub struct Random(pub u64);

impl Random {
    /// Another seed for each run. The test prints it.
    pub fn new() -> Self {
        // The last 8 bytes of a UUID version 7 are random.
        Self(Uuid::now_v7().as_u64_pair().1)
    }

    pub fn below(&mut self, end: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        usize::try_from(z % end as u64).unwrap()
    }
}

/// What the queries of a request cost, summed up.
#[derive(Debug, Default)]
pub struct Cost {
    /// 8 KB blocks that PostgreSQL looked at, cached or not.
    pub blocks: u64,
    /// The large tables that were read as a whole.
    pub whole: Vec<String>,
}

#[derive(Clone, Default)]
struct Listener(Arc<Mutex<Vec<String>>>);

impl Listener {
    fn heard(&self) -> MutexGuard<'_, Vec<String>> {
        self.0.lock().unwrap()
    }
}

struct Message(String);

impl tracing::field::Visit for Message {
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        if field.name() == "message" {
            self.0 = value.to_owned();
        }
    }
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
}

impl tracing::Subscriber for Listener {
    fn enabled(&self, meta: &tracing::Metadata<'_>) -> bool {
        meta.target() == "sqlx::postgres::notice"
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        let mut message = Message(String::new());
        event.record(&mut message);
        self.heard().push(message.0);
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// Hears the plans that `auto_explain` sends as notices, while it lives.
pub struct Plans {
    listener: Listener,
    _guard: tracing::subscriber::DefaultGuard,
}

impl Plans {
    fn listen() -> Self {
        let listener = Listener::default();
        Self {
            _guard: tracing::subscriber::set_default(listener.clone()),
            listener,
        }
    }

    /// The cost since the last call.
    pub fn taken(&self) -> Cost {
        let mut cost = Cost::default();
        for message in std::mem::take(&mut *self.listener.heard()) {
            let Some(start) = message.find('{').filter(|_| message.contains("plan:")) else {
                continue;
            };
            let plan: Value = serde_json::from_str(&message[start..])
                .unwrap_or_else(|e| panic!("no JSON plan ({e}): {message}"));
            let root = &plan["Plan"];
            for kind in ["Shared Hit Blocks", "Shared Read Blocks"] {
                cost.blocks += root[kind].as_u64().expect("blocks");
            }
            whole_tables(root, &mut cost.whole);
        }
        cost
    }
}

fn whole_tables(node: &Value, found: &mut Vec<String>) {
    const LARGE: [&str; 5] = [
        "stories",
        "story_counters",
        "story_genres",
        "story_tags",
        "chapters",
    ];
    let table = node["Relation Name"].as_str().unwrap_or_default();
    let kind = node["Node Type"].as_str().expect("a node");
    if kind.contains("Seq Scan") && LARGE.contains(&table) {
        found.push(table.to_owned());
    }
    for child in node["Plans"].as_array().into_iter().flatten() {
        whole_tables(child, found);
    }
}

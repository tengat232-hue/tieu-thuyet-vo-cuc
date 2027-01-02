//! Shared by the catalog tests of CT-05: stories in bulk, the search job, a clock that
//! the test moves, and an ear for query plans.
//!
//! PROTECTED: a module branch must not change this file.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use catalog::api::{Found, SearchQuery, SortOrder, find_stories, testing};
use governance::api::{SettingKey, set_setting};
use kernel::{
    Actor, AppError, Capability, CapabilitySet, Ctx, FixedClock, PageRequest, RequestId, StoryId,
    Timestamp, UserId, normalize_vi,
};
use platform::jobs::JobContext;
use platform::testing::TestDb;
use platform::{Config, Db, ModuleDef, Ports, Registry};
use serde_json::{Value, json};
use sqlx::pool::PoolConnection;
use sqlx::{PgConnection, Postgres};
use time::OffsetDateTime;
use time::macros::datetime;
use uuid::Uuid;

pub const NOW: OffsetDateTime = datetime!(2027-01-15 10:00 UTC);
/// The job that keeps `story_search` right.
pub const SEARCH_JOB: &str = "catalog.refresh_search";

/// The settings and the word list belong to the process, so one test runs at a time.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Everything that the catalog declares.
pub fn modules() -> Vec<ModuleDef> {
    let mut all = vec![catalog::module()];
    all.extend_from_slice(catalog::api::PARTS);
    all
}

/// `NOW` and so many seconds.
pub fn at(seconds: i64) -> Timestamp {
    Timestamp::from_offset(NOW + time::Duration::seconds(seconds))
}

/// The best matches, 50 on a page.
pub fn ask(text: &str) -> SearchQuery {
    SearchQuery {
        text: text.to_owned(),
        genre_slug: None,
        tag_slug: None,
        progress: None,
        length: None,
        sort: SortOrder::Relevance,
        page: PageRequest::new(Some(50)),
    }
}

pub fn ids(found: &Found) -> Vec<Uuid> {
    let cards = found.items.iter().map(|hit| hit.card.id.as_uuid());
    cards.collect()
}

// The fields are dropped from top to bottom: the turn ends when the database is gone.
pub struct World {
    pub t: TestDb,
    _turn: tokio::sync::MutexGuard<'static, ()>,
}

impl World {
    /// No tag is blocked and no word is known, whatever an earlier test left.
    pub async fn new() -> Self {
        let turn = TURN.lock().await;
        let t = TestDb::new().await;
        let world = Self { t, _turn: turn };
        world.block(&[]).await;
        testing::clear_caches();
        world
    }

    pub async fn conn(&self) -> PoolConnection<Postgres> {
        self.t.db.pool().acquire().await.expect("a connection")
    }

    /// Writes the list of blocked tags. This process sees it at once.
    pub async fn block(&self, tags: &[&str]) {
        let key = SettingKey::CatalogBlockedTags;
        set_setting(&mut *self.conn().await, key, &json!(tags), None)
            .await
            .unwrap_or_else(|e| panic!("block {tags:?}: {e}"));
    }

    pub async fn try_at(&self, query: SearchQuery, now: Timestamp) -> Result<Found, AppError> {
        find_stories(&mut *self.conn().await, query, now).await
    }

    /// The best matches at `NOW`.
    pub async fn find(&self, text: &str) -> Found {
        self.try_at(ask(text), at(0))
            .await
            .unwrap_or_else(|e| panic!("{text:?}: {e}"))
    }

    /// One run of the search job, as the worker does it. The answer: did it succeed?
    pub fn search_job(&self) -> impl Future<Output = bool> + Send + use<> {
        let all = modules();
        let handler = all
            .iter()
            .flat_map(|module| module.jobs)
            .find(|job| job.kind == SEARCH_JOB)
            .unwrap_or_else(|| panic!("no job {SEARCH_JOB}"))
            .handler;
        let context = JobContext {
            db: self.t.db.clone(),
            clock: Arc::new(FixedClock::new(at(0))),
            job_id: 1,
            attempt: 1,
            ports: Arc::new(Ports::default()),
            registry: Arc::new(Registry::build(&all).expect("the parts fit together")),
        };
        async move { handler(context, json!({})).await.is_ok() }
    }

    pub async fn refresh(&self) {
        assert!(self.search_job().await, "{SEARCH_JOB} failed");
    }

    /// Connections to the same database that report the plan of every query.
    pub async fn with_plans(&self) -> (Db, Plans) {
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
        let config = Config::from_map(&HashMap::from([
            ("VOCUC_DATABASE_URL".to_owned(), url.to_string()),
            (
                "VOCUC_PUBLIC_ORIGIN".to_owned(),
                "https://thuvienvocuc.example".to_owned(),
            ),
        ]))
        .expect("test config");
        let plans = Plans::listen();
        let db = Db::connect(&config).await.expect("connect");
        sqlx::query("select count(*) from catalog.stories")
            .execute(db.pool())
            .await
            .expect("count");
        assert!(plans.taken().blocks > 0, "no plan is reported");
        (db, plans)
    }
}

/// Somebody who may hide and restore stories.
pub fn moderator() -> Ctx {
    let all = [Capability::StoryHideAny, Capability::ChapterHideAny];
    Ctx {
        actor: Actor::User {
            id: UserId::new(),
            roles: Vec::new(),
            capabilities: all.into_iter().collect::<CapabilitySet>(),
            verified: true,
            mfa_at: Some(at(0)),
            is_owner: false,
        },
        request_id: RequestId("acc-ct-05".to_owned()),
        now: at(0),
    }
}

pub async fn run(conn: &mut PgConnection, sql: &str) {
    sqlx::raw_sql(sql)
        .execute(conn)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

/// The author with this pen name, without an account; made when it is missing.
pub async fn author(conn: &mut PgConnection, pen_name: &str) -> Uuid {
    sqlx::query_scalar(
        "insert into catalog.author_profiles (user_id, pen_name) values ($1, $2)
         on conflict (pen_name) do update set pen_name = excluded.pen_name returning user_id",
    )
    .bind(Uuid::now_v7())
    .bind(pen_name)
    .fetch_one(conn)
    .await
    .expect("insert author")
}

pub async fn tag(conn: &mut PgConnection, name: &str) -> Uuid {
    let made = testing::ensure_tags(conn, &[name]).await;
    made.unwrap_or_else(|e| panic!("tag {name}: {e}"))[0]
}

/// A story as the search sees it.
#[derive(Clone, Debug)]
pub struct Tale {
    pub id: Uuid,
    pub author: Uuid,
    pub pen_name: String,
    pub title: String,
    pub synopsis: String,
    pub state: &'static str,
    pub progress: &'static str,
    pub chapters: i32,
    pub reads: i64,
    pub rating: f64,
    /// Hours from the last chapter to `NOW`.
    pub last: i64,
    /// Hours from the first chapter to `NOW`.
    pub first: i64,
    pub tags: Vec<(Uuid, String)>,
    pub genre: Option<i16>,
}

impl Tale {
    pub fn new(author: Uuid, title: &str) -> Self {
        Self {
            id: Uuid::now_v7(),
            author,
            pen_name: "Mộc Lan".to_owned(),
            title: title.to_owned(),
            synopsis: String::new(),
            state: "approved",
            progress: "ongoing",
            chapters: 1,
            reads: 0,
            rating: 0.0,
            last: 24,
            first: 48,
            tags: Vec::new(),
            genre: None,
        }
    }

    pub fn visible(&self) -> bool {
        self.state == "approved" && self.chapters > 0
    }
}

fn column<T>(tales: &[Tale], value: impl Fn(&Tale) -> T) -> Vec<T> {
    tales.iter().map(value).collect()
}

/// Writes the stories, but no row of the search: that is the business of the job.
pub async fn insert(conn: &mut PgConnection, tales: &[Tale]) {
    for some in tales.chunks(5_000) {
        sqlx::query(
            "insert into catalog.stories (id, slug, author_id, title, synopsis, review_state,
                 progress, published_chapter_count, list_reads, list_rating, last_chapter_at,
                 first_published_at)
             select id, 'truyen-' || id, author, title, synopsis, state::catalog.review_state,
                 progress::catalog.story_progress, chapters, reads, rating,
                 $12 - last * interval '1 hour', $12 - first * interval '1 hour'
             from unnest($1::uuid[], $2::uuid[], $3::text[], $4::text[], $5::text[], $6::text[],
                     $7::int[], $8::bigint[], $9::float8[], $10::bigint[], $11::bigint[])
                 t (id, author, title, synopsis, state, progress, chapters, reads, rating, last,
                     first)",
        )
        .bind(column(some, |t| t.id))
        .bind(column(some, |t| t.author))
        .bind(column(some, |t| t.title.clone()))
        .bind(column(some, |t| t.synopsis.clone()))
        .bind(column(some, |t| t.state.to_owned()))
        .bind(column(some, |t| t.progress.to_owned()))
        .bind(column(some, |t| t.chapters))
        .bind(column(some, |t| t.reads))
        .bind(column(some, |t| t.rating))
        .bind(column(some, |t| t.last))
        .bind(column(some, |t| t.first))
        .bind(NOW)
        .execute(&mut *conn)
        .await
        .expect("insert stories");
        sqlx::query(
            "insert into catalog.story_counters (story_id, total_reads)
             select id, reads from unnest($1::uuid[], $2::bigint[]) t (id, reads) where reads > 0",
        )
        .bind(column(some, |t| t.id))
        .bind(column(some, |t| t.reads))
        .execute(&mut *conn)
        .await
        .expect("insert counters");
        let tags = some
            .iter()
            .flat_map(|t| t.tags.iter().map(|(tag, _)| (t.id, *tag)));
        let (stories, tags): (Vec<Uuid>, Vec<Uuid>) = tags.unzip();
        sqlx::query(
            "insert into catalog.story_tags (story_id, tag_id)
             select * from unnest($1::uuid[], $2::uuid[])",
        )
        .bind(stories)
        .bind(tags)
        .execute(&mut *conn)
        .await
        .expect("insert tags");
        let genres = some
            .iter()
            .filter_map(|t| t.genre.map(|genre| (t.id, genre)));
        let (stories, genres): (Vec<Uuid>, Vec<i16>) = genres.unzip();
        sqlx::query(
            "insert into catalog.story_genres (story_id, genre_id)
             select * from unnest($1::uuid[], $2::smallint[])",
        )
        .bind(stories)
        .bind(genres)
        .execute(&mut *conn)
        .await
        .expect("insert genres");
    }
}

/// A published chapter, which `restore` needs to see: it counts the chapters again.
pub async fn chapter(conn: &mut PgConnection, story: Uuid) {
    sqlx::query(
        "insert into catalog.chapters (id, story_id, number, title, state, published_at,
             current_revision_id, word_count)
         values ($1, $2, 1, 'Chương đầu', 'published', $3, $4, 3)",
    )
    .bind(Uuid::now_v7())
    .bind(story)
    .bind(NOW)
    .bind(Uuid::now_v7())
    .execute(conn)
    .await
    .expect("insert chapter");
}

/// Stories with these titles and nothing special about them, already in the search.
pub async fn shelf(world: &World, titles: &[&str]) -> Vec<Uuid> {
    let mut conn = world.conn().await;
    let who = author(&mut conn, "Mộc Lan").await;
    let tales: Vec<Tale> = titles.iter().map(|title| Tale::new(who, title)).collect();
    insert(&mut conn, &tales).await;
    drop(conn);
    world.refresh().await;
    tales.iter().map(|tale| tale.id).collect()
}

/// Waits until another connection to this database waits for a lock, or `done` says that
/// nobody will.
pub async fn until_waiting(conn: &mut PgConnection, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let waiting: bool = sqlx::query_scalar(
            "select exists (select 1 from pg_stat_activity
                 where datname = current_database() and wait_event_type = 'Lock')",
        )
        .fetch_one(&mut *conn)
        .await
        .expect("activity");
        if waiting || done() {
            return;
        }
        assert!(Instant::now() < deadline, "nobody waits for the lock");
        // pack-lint: allow-sleep asks PostgreSQL again, until the deadline above
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// The words of a text, as the spec defines them, written a second time.
pub fn words(text: &str) -> Vec<String> {
    normalize_vi(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

pub fn repo_file(path: &str) -> String {
    let root = std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        |root| PathBuf::from(root).join("backend"),
    );
    let path = root.join(path);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Vietnamese syllables with accents, one for each spelling without accents, in an order
/// that depends on nothing but `random`.
pub fn syllables(random: &mut Random) -> Vec<String> {
    let text = repo_file("crates/modules/catalog/data/vi_syllables.txt");
    let mut all: Vec<&str> = text.split_whitespace().collect();
    for last in (1..all.len()).rev() {
        all.swap(last, random.below(last + 1));
    }
    let mut seen = BTreeSet::new();
    all.retain(|syllable| seen.insert(normalize_vi(syllable)));
    assert!(all.len() > 500, "only {} syllables", all.len());
    all.into_iter().map(str::to_owned).collect()
}

/// `SplitMix64`: the same numbers for the same seed.
pub struct Random(pub u64);

impl Random {
    /// Another seed for each run. The test prints it.
    pub fn new() -> Self {
        // The last 8 bytes of a UUID version 7 are random.
        let seed = Uuid::now_v7().as_u64_pair().1;
        println!("seed {seed}");
        Self(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, end: usize) -> usize {
        usize::try_from(self.next() % end as u64).unwrap()
    }

    pub fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        &from[self.below(from.len())]
    }

    pub fn id(&mut self) -> Uuid {
        Uuid::from_u64_pair(self.next(), self.next())
    }
}

/// What queries cost, summed up.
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
    const LARGE: [&str; 6] = [
        "stories",
        "story_search",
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

pub fn story(id: Uuid) -> StoryId {
    StoryId::from_uuid(id)
}

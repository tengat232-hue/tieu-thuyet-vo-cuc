//! Shared by the acceptance tests of CT-04: stories in every state, a website that
//! reads the database like the real one, and the real worker.
//!
//! PROTECTED: a module branch must not change this file.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kernel::{
    Actor, CacheTag, Capability, CapabilitySet, ChapterId, Ctx, Event, RequestId, StoryId,
    SystemClock, Timestamp, UserId,
    text::{normalize_vi, slugify},
};
use platform::jobs::{WorkerOptions, run_worker_with_ports};
use platform::ports::{PageRevalidator, PortError, WarmReport};
use platform::testing::TestDb;
use platform::{ModuleDef, Ports, Registry};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::pool::PoolConnection;
use sqlx::{PgConnection, PgPool, Postgres};
use time::OffsetDateTime;
use time::macros::datetime;
use tokio::time::{Instant, timeout};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub const DAY_ONE: OffsetDateTime = datetime!(2027-01-15 10:00 UTC);
/// The job of this module.
pub const REFRESH: &str = "catalog.refresh";
/// Nothing in a test may hang.
pub const LIMIT: Duration = Duration::from_secs(60);
/// The rows of the second refreshes that still wait.
const SECOND_KEY: &str = "^again:.+:[0-9]+$";

/// Everything that the catalog declares.
pub fn modules() -> Vec<ModuleDef> {
    let mut all = vec![catalog::module()];
    all.extend_from_slice(catalog::api::PARTS);
    all
}

/// What one run of a job asks of the website.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Run {
    pub tags: BTreeSet<String>,
    /// Sorted. A path that is asked for twice stands here twice.
    pub paths: Vec<String>,
}

pub fn a_run<T: ToString, P: ToString>(tags: &[T], paths: &[P]) -> Run {
    let mut paths: Vec<String> = paths.iter().map(ToString::to_string).collect();
    paths.sort();
    Run {
        tags: tags.iter().map(ToString::to_string).collect(),
        paths,
    }
}

#[derive(Default)]
struct Shelf {
    calls: Vec<(Option<BTreeSet<String>>, Vec<String>)>,
    /// What readers see: the text of the page, or `None` when it is gone.
    pages: HashMap<String, Option<String>>,
    /// Builds that are held open, with what they have read.
    building: HashMap<String, Option<String>>,
    /// Pages that answer with this status, whatever the database says.
    broken: HashMap<String, u16>,
    /// The website refuses every call.
    down: bool,
    /// How many second refreshes were stored when a call came in.
    planned: Vec<i64>,
    /// Was the pool idle during the call?
    idle: Vec<bool>,
}

/// The website: a request joins a build of the same page that is running already.
pub struct Site {
    pool: PgPool,
    shelf: Mutex<Shelf>,
    /// Look for connections that a handler keeps during a call.
    pub watch_pool: bool,
}

impl Site {
    fn with<T>(&self, f: impl FnOnce(&mut Shelf) -> T) -> T {
        f(&mut self.shelf.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// The status of an address and, when it is 200, what the page shows.
    async fn read(&self, path: &str) -> (u16, Option<String>) {
        if let Some(status) = self.with(|shelf| shelf.broken.get(path).copied()) {
            return (status, None);
        }
        let mut parts = path.trim_start_matches('/').split('/');
        if parts.next() != Some("truyen") {
            return (200, Some("page".to_owned()));
        }
        let slug = parts.next().expect("a slug");
        let number: Option<i32> = parts.next().map(|chapter| {
            let digits = chapter.strip_prefix("chuong-").expect("a chapter");
            digits.parse().expect("a number")
        });
        let row: Option<(bool, bool, String)> = sqlx::query_as(
            "select s.review_state = 'approved' and s.published_chapter_count > 0
                    and s.deleted_at is null
                    and ($2::int is null or coalesce(c.state = 'published', false)),
                    s.slug = $1::citext, coalesce(c.title, s.title)
             from catalog.stories s
             left join catalog.chapters c on c.story_id = s.id and c.number = $2
             where s.slug = $1::citext
                or s.id in (select story_id from catalog.story_slug_history
                            where slug = $1::citext)",
        )
        .bind(slug)
        .bind(number)
        .fetch_optional(&self.pool)
        .await
        .expect("read a page");
        match row {
            Some((true, true, text)) => (200, Some(text)),
            Some((true, false, _)) => (308, None),
            Some((false, _, _)) => (410, None),
            None => (404, None),
        }
    }

    /// A reader opens the page just now, and the build takes long.
    pub async fn hold(&self, path: &str) {
        let (_, text) = self.read(path).await;
        self.with(|shelf| shelf.building.insert(path.to_owned(), text));
    }

    /// The build ends and stores what it has read.
    pub fn release(&self, path: &str) {
        self.with(|shelf| {
            let text = shelf.building.remove(path).expect("a build");
            shelf.pages.insert(path.to_owned(), text);
        });
    }

    /// What readers see at this address; the outer `None`: nobody has built it.
    pub fn page(&self, path: &str) -> Option<Option<String>> {
        self.with(|shelf| shelf.pages.get(path).cloned())
    }

    pub fn answer(&self, path: &str, status: Option<u16>) {
        self.with(|shelf| match status {
            Some(status) => shelf.broken.insert(path.to_owned(), status),
            None => shelf.broken.remove(path),
        });
    }

    /// The website refuses every call, or takes them again.
    pub fn down(&self, down: bool) {
        self.with(|shelf| shelf.down = down);
    }

    /// The runs since the last look, sorted.
    pub fn runs(&self) -> Vec<Run> {
        let mut runs = self.runs_in_order();
        runs.sort();
        runs
    }

    pub fn runs_in_order(&self) -> Vec<Run> {
        let mut runs: Vec<Run> = Vec::new();
        let mut waits_for_pages = false;
        for (tags, paths) in self.with(|shelf| std::mem::take(&mut shelf.calls)) {
            if let Some(tags) = tags {
                if !tags.is_empty() {
                    runs.push(a_run(&Vec::from_iter(tags), &Vec::<String>::new()));
                    waits_for_pages = true;
                }
                continue;
            }
            if !waits_for_pages {
                runs.push(a_run(&Vec::<String>::new(), &Vec::<String>::new()));
            }
            waits_for_pages = false;
            runs.last_mut().expect("a run").paths = a_run(&paths, &paths).paths;
        }
        runs
    }

    /// For each call since the last look: the second refreshes that were stored by then.
    pub fn planned(&self) -> Vec<i64> {
        self.with(|shelf| std::mem::take(&mut shelf.planned))
    }

    pub fn idle(&self) -> Vec<bool> {
        self.with(|shelf| std::mem::take(&mut shelf.idle))
    }

    async fn note(
        &self,
        tags: Option<BTreeSet<String>>,
        paths: &[String],
    ) -> Result<(), PortError> {
        if self.watch_pool {
            let idle = self.becomes_idle().await;
            self.with(|shelf| shelf.idle.push(idle));
        }
        let planned: i64 = sqlx::query_scalar(
            "select count(*) from platform.jobs where dedupe_key ~ $1 and finished_at is null",
        )
        .bind(SECOND_KEY)
        .fetch_one(&self.pool)
        .await
        .expect("count jobs");
        self.with(|shelf| {
            shelf.planned.push(planned);
            if shelf.down {
                return Err(PortError::Unavailable("the website is down".to_owned()));
            }
            shelf.calls.push((tags, paths.to_vec()));
            Ok(())
        })
    }

    /// The test itself borrows a connection now and then, so one idle moment is enough.
    async fn becomes_idle(&self) -> bool {
        let end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < end {
            if self.pool.size() as usize == self.pool.num_idle() {
                return true;
            }
            // pack-lint: allow-sleep polling the pool with a 2 s deadline
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        false
    }
}

#[async_trait::async_trait]
impl PageRevalidator for Site {
    async fn revalidate(&self, tags: &[CacheTag]) -> Result<u32, PortError> {
        let tags: BTreeSet<String> = tags.iter().map(ToString::to_string).collect();
        self.note(Some(tags), &[]).await?;
        Ok(1)
    }

    async fn warm(&self, paths: &[String]) -> Result<WarmReport, PortError> {
        self.note(None, paths).await?;
        let mut report = WarmReport::default();
        for path in paths {
            if self.with(|shelf| shelf.building.contains_key(path)) {
                report.ok += 1;
                continue;
            }
            let (status, text) = self.read(path).await;
            if status == 200 {
                report.ok += 1;
            } else {
                report.failed.push((path.clone(), status));
            }
            if matches!(status, 200 | 404 | 410) {
                self.with(|shelf| shelf.pages.insert(path.clone(), text));
            }
        }
        Ok(report)
    }
}

/// A second refresh that waits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Second {
    pub scope: String,
    /// The number at the end of the key.
    pub second: i64,
    pub run_at: OffsetDateTime,
}

pub struct World {
    pub t: TestDb,
    pub site: Arc<Site>,
    pub registry: Arc<Registry>,
}

impl World {
    pub async fn new() -> Self {
        Self::build(false).await
    }

    /// Notes whether a handler keeps a connection while it calls the website.
    pub async fn watching_the_pool() -> Self {
        Self::build(true).await
    }

    async fn build(watch_pool: bool) -> Self {
        let t = TestDb::new().await;
        // Who waits 20 s for a lock gets an error, so a forgotten transaction ends the test.
        // The setting is for new connections: the open ones are closed.
        let limit = format!("alter database {} set lock_timeout = '20s'", t.name());
        let pool = t.db.pool();
        run(&mut pool.acquire().await.expect("a connection"), &limit).await;
        for _ in 0..pool.size() {
            let open = pool.acquire().await.expect("a connection");
            open.close().await.expect("close");
        }
        let site = Arc::new(Site {
            pool: t.db.pool().clone(),
            shelf: Mutex::default(),
            watch_pool,
        });
        let registry = Arc::new(Registry::build(&modules()).expect("the parts fit together"));
        Self { t, site, registry }
    }

    pub async fn conn(&self) -> PoolConnection<Postgres> {
        self.t.db.pool().acquire().await.expect("a connection")
    }

    pub async fn run(&self, sql: &str) {
        run(&mut *self.conn().await, sql).await;
    }

    pub async fn number(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(self.t.db.pool())
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"))
    }

    pub async fn emit<E: Event>(&self, event: &E) {
        platform::emit(&mut *self.conn().await, &self.registry, &SystemClock, event)
            .await
            .unwrap_or_else(|e| panic!("emit {}: {e:#}", E::KIND));
    }

    /// The real worker runs until no job is due. A job that waits for its time stays.
    pub async fn work(&self) {
        const DUE: &str = "select count(*) from platform.jobs
            where finished_at is null and dead_at is null and run_at <= now()";
        let stop = CancellationToken::new();
        let ports = Ports {
            page_revalidator: Arc::clone(&self.site) as Arc<dyn PageRevalidator>,
            ..Ports::default()
        };
        let options = WorkerOptions {
            concurrency: 1,
            poll_interval: Duration::from_millis(5),
            lock_for: Duration::from_secs(30),
        };
        let worker = tokio::spawn(run_worker_with_ports(
            self.t.db.clone(),
            Arc::new(ports),
            self.registry.job_handlers(),
            options,
            stop.clone(),
        ));
        let end = Instant::now() + LIMIT;
        while self.number(DUE).await > 0 {
            assert!(Instant::now() < end, "the jobs do not come to an end");
            // pack-lint: allow-sleep polling platform.jobs with a deadline
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        stop.cancel();
        let ended = timeout(LIMIT, worker).await;
        ended.expect("the worker stops").expect("no panic");
        // This worker has no handlers of the media module, whose jobs may end dead here.
        let dead = "select count(*) from platform.jobs
            where dead_at is not null and kind not like 'media.%'";
        assert_eq!(self.number(dead).await, 0, "a job is dead");
    }

    /// The second refreshes that wait, the earliest first.
    pub async fn seconds(&self) -> Vec<Second> {
        let rows: Vec<(String, OffsetDateTime, String, bool)> = sqlx::query_as(
            "select dedupe_key, run_at, kind, run_again from platform.jobs
             where dedupe_key ~ $1 and finished_at is null order by run_at, id",
        )
        .bind(SECOND_KEY)
        .fetch_all(self.t.db.pool())
        .await
        .expect("the second refreshes");
        rows.into_iter()
            .map(|(key, run_at, kind, run_again)| {
                assert_eq!((kind.as_str(), run_again), (REFRESH, false), "{key}");
                let (scope, second) = key["again:".len()..].rsplit_once(':').expect("a key");
                let second: i64 = second.parse().expect("a second");
                Second {
                    scope: scope.to_owned(),
                    second,
                    run_at,
                }
            })
            .collect()
    }

    /// The earliest `count` second refreshes are due now.
    pub async fn seconds_are_due(&self, count: i64) {
        sqlx::query(
            "update platform.jobs set run_at = now() where id in
                 (select id from platform.jobs where dedupe_key ~ $1 and finished_at is null
                  order by run_at, id limit $2)",
        )
        .bind(SECOND_KEY)
        .bind(count)
        .execute(self.t.db.pool())
        .await
        .expect("due now");
    }

    /// `seconds` go by: everything that waits was planned that much earlier.
    pub async fn time_goes_by(&self, seconds: i64) {
        for row in self.seconds().await {
            let key = format!("again:{}:{}", row.scope, row.second);
            sqlx::query(
                "update platform.jobs set dedupe_key = $1,
                        run_at = run_at - make_interval(secs => $2)
                 where dedupe_key = $3 and finished_at is null",
            )
            .bind(format!("again:{}:{}", row.scope, row.second - seconds))
            .bind(seconds as f64)
            .bind(key)
            .execute(self.t.db.pool())
            .await
            .expect("time goes by");
        }
    }

    /// The merged jobs that wait.
    pub async fn merged(&self) -> i64 {
        self.number(&format!(
            "select count(*) from platform.jobs where kind = '{REFRESH}'
             and dedupe_key like 'merged:%' and finished_at is null"
        ))
        .await
    }

    /// The first refreshes run, then the second ones. Both must be equal.
    pub async fn both_refreshes(&self, what: &str) -> Vec<Run> {
        self.work().await;
        let first = self.site.runs();
        let waiting = self.seconds().await;
        self.seconds_are_due(i64::MAX).await;
        self.work().await;
        assert_eq!(self.site.runs(), first, "{what}: the second refresh");
        let scopes: BTreeSet<&str> = waiting.iter().map(|row| row.scope.as_str()).collect();
        assert_eq!(scopes.len(), waiting.len(), "{what}: {waiting:?}");
        let after = self.seconds().await;
        assert_eq!(after, [], "{what}: the second refresh plans nothing");
        let open = "select count(*) from platform.jobs where finished_at is null";
        assert_eq!(self.number(open).await, 0, "{what}: a job is left");
        first
    }
}

/// `catalog.story_changed.v1` as INTEGRATION section 6.2 describes it.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryChanged {
    pub story_id: Uuid,
    pub change: String,
    pub chapter_id: Option<Uuid>,
    pub old_genre_ids: Vec<i16>,
    pub old_tag_ids: Vec<Uuid>,
}

impl Event for StoryChanged {
    const KIND: &'static str = "catalog.story_changed.v1";
}

pub async fn run(conn: &mut PgConnection, sql: &str) {
    sqlx::raw_sql(sql)
        .execute(conn)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

fn ctx(capabilities: &[Capability]) -> Ctx {
    Ctx {
        actor: Actor::User {
            id: UserId::new(),
            roles: Vec::new(),
            capabilities: capabilities.iter().copied().collect::<CapabilitySet>(),
            verified: true,
            mfa_at: Some(Timestamp::from_offset(DAY_ONE)),
            is_owner: false,
        },
        request_id: RequestId("acc-ct-04".to_owned()),
        now: Timestamp::from_offset(DAY_ONE),
    }
}

/// Staff with `staff-moderation`: may hide, may not take down.
pub fn ha() -> Ctx {
    ctx(&[
        Capability::StoryReview,
        Capability::StoryHideAny,
        Capability::ChapterHideAny,
        Capability::CommentHideAny,
    ])
}

/// An admin.
pub fn an() -> Ctx {
    ctx(&[
        Capability::StoryReview,
        Capability::StoryHideAny,
        Capability::ChapterHideAny,
        Capability::CommentHideAny,
        Capability::ContentTakedown,
    ])
}

/// An author with an account, whose handle is `handle`.
pub async fn author(conn: &mut PgConnection, handle: &str, pen_name: &str) -> UserId {
    let id = UserId::new();
    sqlx::query(
        "insert into identity.users (id, handle, email, display_name, status)
         values ($1, $2, $2 || '@example.com', $3, 'active')",
    )
    .bind(id.as_uuid())
    .bind(handle)
    .bind(pen_name)
    .execute(&mut *conn)
    .await
    .unwrap_or_else(|e| panic!("insert {handle}: {e}"));
    sqlx::query("insert into catalog.author_profiles (user_id, pen_name) values ($1, $2)")
        .bind(id.as_uuid())
        .bind(pen_name)
        .execute(conn)
        .await
        .expect("insert author");
    id
}

pub struct Story {
    pub id: StoryId,
    pub slug: String,
    pub chapters: Vec<ChapterId>,
}

/// A story in this state with one chapter for each state in `chapters`. Chapter `i` has
/// the number `i` when readers could once see it, `i` words, and was published on day `i`.
pub async fn story(
    conn: &mut PgConnection,
    author: UserId,
    title: &str,
    state: &str,
    chapters: &[&str],
) -> Story {
    let (id, slug) = (StoryId::new(), slugify(title));
    sqlx::query(
        "insert into catalog.stories (id, slug, author_id, title, synopsis, review_state)
         values ($1, $2, $3, $4, 'Tóm tắt của ' || $4, $5::text::catalog.review_state)",
    )
    .bind(id.as_uuid())
    .bind(&slug)
    .bind(author.as_uuid())
    .bind(title)
    .bind(state)
    .execute(&mut *conn)
    .await
    .unwrap_or_else(|e| panic!("insert {title}: {e}"));
    let mut ids = Vec::new();
    for (place, chapter) in (1_i32..).zip(chapters) {
        let (chapter_id, revision) = (ChapterId::new(), Uuid::now_v7());
        let public = matches!(*chapter, "published" | "hidden");
        let day = DAY_ONE + time::Duration::days(i64::from(place));
        let text = format!("Lời của {title}.");
        sqlx::query(
            "insert into catalog.chapters (id, story_id, number, title, state, published_at,
                 scheduled_at, current_revision_id, word_count)
             values ($1, $2, $3, 'Chương ' || $4 || ' của ' || $5,
                 $6::text::catalog.chapter_state, $7, $8, $9, $4)",
        )
        .bind(chapter_id.as_uuid())
        .bind(id.as_uuid())
        .bind(public.then_some(place))
        .bind(place)
        .bind(title)
        .bind(chapter)
        .bind(public.then_some(day))
        .bind((*chapter == "scheduled").then_some(day))
        .bind(revision)
        .execute(&mut *conn)
        .await
        .expect("insert chapter");
        sqlx::query(
            "insert into catalog.chapter_revisions
                 (id, chapter_id, revision_no, content, word_count, created_by)
             values ($1, $2, 1, $3, $4, $5)",
        )
        .bind(revision)
        .bind(chapter_id.as_uuid())
        .bind(serde_json::json!({
            "version": 1,
            "blocks": [{"id": "p1", "type": "paragraph", "text": text, "marks": []}],
        }))
        .bind(place)
        .bind(author.as_uuid())
        .execute(&mut *conn)
        .await
        .expect("insert revision");
        ids.push(chapter_id);
    }
    count_again(conn, id).await;
    Story {
        id,
        slug,
        chapters: ids,
    }
}

/// Puts the counters of the story right, by a full count.
pub async fn count_again(conn: &mut PgConnection, story: StoryId) {
    sqlx::query(
        "update catalog.stories s set published_chapter_count = n.chapters, word_count = n.words,
                last_chapter_at = n.last, first_published_at = coalesce(first_published_at, n.first)
         from (select count(*) as chapters, coalesce(sum(word_count), 0) as words,
                      max(published_at) as last, min(published_at) as first
               from catalog.chapters where story_id = $1 and state = 'published') n
         where s.id = $1",
    )
    .bind(story.as_uuid())
    .execute(conn)
    .await
    .expect("count again");
}

/// The search rows as they have to be: one for each visible story, nothing else.
pub async fn search_rows_must_be(conn: &mut PgConnection) -> Vec<(Uuid, String, String)> {
    let stories: Vec<(Uuid, String, String, String, Vec<String>, OffsetDateTime)> = sqlx::query_as(
        "select s.id, s.title, a.pen_name::text, s.synopsis,
                array(select t.name from catalog.story_tags l join catalog.tags t
                      on t.id = l.tag_id where l.story_id = s.id order by t.slug), s.last_chapter_at
         from catalog.stories s join catalog.author_profiles a on a.user_id = s.author_id
         where s.review_state = 'approved' and s.published_chapter_count > 0
           and s.deleted_at is null order by s.id",
    )
    .fetch_all(&mut *conn)
    .await
    .expect("visible stories");
    let mut rows = Vec::new();
    for (id, title, pen_name, synopsis, tags, last) in stories {
        let doc: String = sqlx::query_scalar(
            "select (setweight(to_tsvector('simple', $1), 'A')
                  || setweight(to_tsvector('simple', $2), 'B')
                  || setweight(to_tsvector('simple', $3), 'C')
                  || setweight(to_tsvector('simple', $4), 'D'))::text",
        )
        .bind(normalize_vi(&title))
        .bind(normalize_vi(&pen_name))
        .bind(normalize_vi(&tags.join(" ")))
        .bind(normalize_vi(&synopsis))
        .fetch_one(&mut *conn)
        .await
        .expect("a document");
        rows.push((
            id,
            doc,
            format!("{} {}", normalize_vi(&title), last.unix_timestamp()),
        ));
    }
    rows
}

pub async fn search_rows(conn: &mut PgConnection) -> Vec<(Uuid, String, String)> {
    let rows: Vec<(Uuid, String, String, OffsetDateTime)> = sqlx::query_as(
        "select story_id, doc::text, title_norm, last_chapter_at from catalog.story_search
         order by story_id",
    )
    .fetch_all(conn)
    .await
    .expect("search rows");
    rows.into_iter()
        .map(|(id, doc, title, last)| (id, doc, format!("{title} {}", last.unix_timestamp())))
        .collect()
}

/// Writes the search rows as they have to be.
pub async fn fill_search(conn: &mut PgConnection) {
    let rows = search_rows_must_be(&mut *conn).await;
    run(conn, "delete from catalog.story_search").await;
    for (id, doc, _) in rows {
        sqlx::query(
            "insert into catalog.story_search (story_id, doc, title_norm, last_chapter_at)
             select id, $2::text::tsvector, $3, last_chapter_at from catalog.stories where id = $1",
        )
        .bind(id)
        .bind(doc)
        .bind(normalize_vi(&title_of(conn, id).await))
        .execute(&mut *conn)
        .await
        .expect("insert search row");
    }
}

async fn title_of(conn: &mut PgConnection, story: Uuid) -> String {
    sqlx::query_scalar("select title from catalog.stories where id = $1")
        .bind(story)
        .fetch_one(conn)
        .await
        .expect("a title")
}

/// Every row that this module may touch, without the time and number of the last change.
/// With `jobs` also the queue.
pub async fn everything(conn: &mut PgConnection, jobs: bool) -> Vec<(String, Value)> {
    const TABLES: [(&str, &str); 9] = [
        ("catalog", "stories"),
        ("catalog", "chapters"),
        ("catalog", "chapter_revisions"),
        ("catalog", "story_search"),
        ("catalog", "story_counters"),
        ("catalog", "story_slug_history"),
        ("catalog", "tags"),
        ("media", "media"),
        ("media", "blocked_hashes"),
    ];
    let mut found = Vec::new();
    let queue = jobs.then_some(("platform", "jobs"));
    for (schema, table) in TABLES.into_iter().chain(queue) {
        let rows: Value = sqlx::query_scalar(&format!(
            "select coalesce(jsonb_agg(r.j order by r.j::text), '[]') from
                 (select to_jsonb(x) - 'updated_at' - 'version' as j from {schema}.{table} x) r"
        ))
        .fetch_one(&mut *conn)
        .await
        .unwrap_or_else(|e| panic!("{table}: {e}"));
        found.push((table.to_owned(), rows));
    }
    found
}

/// A picture with this content.
pub async fn picture(conn: &mut PgConnection, owner: UserId, content: u8) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "insert into media.media (id, owner_id, purpose, state, sha256)
         values ($1, $2, 'cover', 'ready', $3)",
    )
    .bind(id)
    .bind(owner.as_uuid())
    .bind(vec![content; 32])
    .execute(conn)
    .await
    .expect("insert picture");
    id
}

/// Gives the story this cover, as the Studio will.
pub async fn cover(conn: &mut PgConnection, owner: UserId, story: StoryId, picture: Uuid) {
    use media::api::{MediaPurpose, OwnerKind, OwnerRef};
    let to = OwnerRef {
        kind: OwnerKind::Story,
        id: story.as_uuid(),
    };
    let id = kernel::MediaId::from_uuid(picture);
    media::api::attach(&mut *conn, id, owner, MediaPurpose::Cover, to)
        .await
        .expect("attach the cover");
    sqlx::query("update catalog.stories set cover_media_id = $2 where id = $1")
        .bind(story.as_uuid())
        .bind(picture)
        .execute(conn)
        .await
        .expect("cover of a story");
}

pub async fn genres(conn: &mut PgConnection, story: StoryId, ids: &[i16]) {
    for id in ids {
        sqlx::query(
            "insert into catalog.genres (id, slug, name) values ($1, 'loai-' || $1, 'Loại ' || $1)
             on conflict do nothing",
        )
        .bind(id)
        .execute(&mut *conn)
        .await
        .expect("insert genre");
    }
    sqlx::query("delete from catalog.story_genres where story_id = $1")
        .bind(story.as_uuid())
        .execute(&mut *conn)
        .await
        .expect("no genres");
    sqlx::query(
        "insert into catalog.story_genres (story_id, genre_id) select $1, unnest($2::smallint[])",
    )
    .bind(story.as_uuid())
    .bind(ids)
    .execute(conn)
    .await
    .expect("genres of a story");
}

/// A new tag. Its id is a UUID (DATA-MODEL, conventions), as `CacheTag::Tag` wants it.
pub async fn tag(conn: &mut PgConnection, name: &str) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query("insert into catalog.tags (id, slug, name) values ($1, $2, $3)")
        .bind(id)
        .bind(slugify(name))
        .bind(name)
        .execute(conn)
        .await
        .unwrap_or_else(|e| panic!("insert tag {name}: {e}"));
    id
}

pub async fn tags(conn: &mut PgConnection, story: StoryId, ids: &[Uuid]) {
    sqlx::query("delete from catalog.story_tags where story_id = $1")
        .bind(story.as_uuid())
        .execute(&mut *conn)
        .await
        .expect("no tags");
    sqlx::query("insert into catalog.story_tags (story_id, tag_id) select $1, unnest($2::uuid[])")
        .bind(story.as_uuid())
        .bind(ids)
        .execute(conn)
        .await
        .expect("tags of a story");
}

/// The hashes that are blocked, by their first byte.
pub async fn blocked(conn: &mut PgConnection) -> Vec<i32> {
    sqlx::query_scalar("select get_byte(sha256, 0) from media.blocked_hashes order by 1")
        .fetch_all(conn)
        .await
        .expect("blocked hashes")
}

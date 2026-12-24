//! Acceptance tests for M0-18 (`catalog.revalidate_pages` and `run_worker_with_ports`).
//!
//! Written by a test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-18/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]
// `..Ports::default()` stands for the ports that Release 1 adds (PL-01).
#![allow(clippy::needless_update)]

use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use catalog::api::publish_new_chapter;
use kernel::{
    Actor, BlockDocument, CacheTag, ChapterId, Ctx, ParagraphId, RequestId, RoleKey, StoryId,
    Timestamp, UserId,
};
use platform::jobs::{
    JobContext, JobError, JobHandlerDef, NewJob, WorkerOptions, enqueue, run_worker,
    run_worker_with_ports,
};
use platform::ports::{Call, FakeRevalidator, PageRevalidator, PortError, WarmReport};
use platform::testing::TestDb;
use platform::{Db, Ports, Registry};
use serde_json::{Value, json};
use sqlx::PgConnection;
use time::OffsetDateTime;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

static LOG_BUF: OnceLock<Arc<Mutex<Vec<u8>>>> = OnceLock::new();

#[derive(Clone)]
struct BufWriter(Arc<Mutex<Vec<u8>>>);

struct BufGuard(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for BufGuard {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for BufWriter {
    type Writer = BufGuard;

    fn make_writer(&'a self) -> Self::Writer {
        BufGuard(Arc::clone(&self.0))
    }
}

fn log_buffer() -> &'static Arc<Mutex<Vec<u8>>> {
    LOG_BUF.get_or_init(|| {
        let buf = Arc::new(Mutex::new(Vec::new()));
        let sub = tracing_subscriber::fmt()
            .json()
            .with_max_level(tracing::Level::WARN)
            .with_writer(BufWriter(Arc::clone(&buf)))
            .finish();
        let _ = tracing::subscriber::set_global_default(sub);
        buf
    })
}

fn logs_since(mark: usize) -> String {
    let buf = log_buffer()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    String::from_utf8_lossy(&buf[mark.min(buf.len())..]).into_owned()
}

const TEST_TIMEOUT: Duration = Duration::from_secs(30);
const POLL_TIMEOUT: Duration = Duration::from_secs(10);

fn repo_root() -> PathBuf {
    std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../.."),
        PathBuf::from,
    )
}

async fn run_with_timeout<F>(name: &str, fut: F)
where
    F: Future<Output = ()>,
{
    tokio::time::timeout(TEST_TIMEOUT, fut)
        .await
        .unwrap_or_else(|_| panic!("{name} timed out after {TEST_TIMEOUT:?}"));
}

fn ts(secs: i64) -> Timestamp {
    Timestamp::from_offset(OffsetDateTime::from_unix_timestamp(secs).unwrap())
}

fn test_ctx(author: UserId, at: Timestamp) -> Ctx {
    Ctx {
        actor: Actor::User {
            id: author,
            roles: vec![RoleKey("author".to_owned())],
            capabilities: kernel::CapabilitySet::default(),
            verified: true,
            mfa_at: None,
            is_owner: false,
        },
        now: at,
        request_id: RequestId("acc-m0-18-req".to_owned()),
    }
}

fn fast_opts() -> WorkerOptions {
    WorkerOptions {
        concurrency: 1,
        poll_interval: Duration::from_millis(25),
        lock_for: Duration::from_secs(30),
    }
}

async fn seed_visible_story(
    conn: &mut PgConnection,
    story_id: StoryId,
    author_id: UserId,
    slug: &str,
    first_chapter_id: ChapterId,
    first_number: i32,
) {
    let rev_id = Uuid::now_v7();
    let doc = sample_doc("Chương mở đầu.");
    let doc_json = serde_json::to_value(&doc).unwrap();
    sqlx::query("insert into catalog.author_profiles (user_id, pen_name) values ($1, 'Tác Giả')")
        .bind(author_id)
        .execute(&mut *conn)
        .await
        .expect("insert author");
    sqlx::query(
        "insert into catalog.stories ( \
            id, slug, author_id, title, synopsis, review_state, progress, \
            published_chapter_count, word_count, last_chapter_at \
        ) values ( \
            $1, $2, $3, 'Truyện Thử', 'Tóm tắt', 'approved', 'ongoing', 1, 3, now() \
        )",
    )
    .bind(story_id)
    .bind(slug)
    .bind(author_id)
    .execute(&mut *conn)
    .await
    .expect("insert story");
    sqlx::query(
        "insert into catalog.chapters ( \
            id, story_id, number, draft_order, title, state, published_at, word_count \
        ) values ($1, $2, $3, $3, 'Chương 1', 'published', now(), 3)",
    )
    .bind(first_chapter_id.as_uuid())
    .bind(story_id)
    .bind(first_number)
    .execute(&mut *conn)
    .await
    .expect("insert chapter");
    sqlx::query(
        "insert into catalog.chapter_revisions ( \
            id, chapter_id, revision_no, content, word_count, created_by \
        ) values ($1, $2, 1, $3, 3, $4)",
    )
    .bind(rev_id)
    .bind(first_chapter_id.as_uuid())
    .bind(doc_json)
    .bind(author_id)
    .execute(&mut *conn)
    .await
    .expect("insert revision");
    sqlx::query("update catalog.chapters set current_revision_id = $1 where id = $2")
        .bind(rev_id)
        .bind(first_chapter_id.as_uuid())
        .execute(conn)
        .await
        .expect("set revision");
}

#[derive(Debug)]
struct JobState {
    attempts: i32,
    finished: bool,
    dead: bool,
}

async fn wait_for_job_attempt(db: &Db, job_id: i64, min_attempts: i32) -> JobState {
    let deadline = Instant::now() + POLL_TIMEOUT;
    loop {
        // An attempt has ended when the lock is gone. Since M0-05a it is counted when it starts.
        let row: (i32, bool, bool, bool) = sqlx::query_as(
            "select attempts, finished_at is not null, dead_at is not null, locked_until is null \
             from platform.jobs where id = $1",
        )
        .bind(job_id)
        .fetch_one(db.pool())
        .await
        .expect("query job state");
        if row.1 || row.2 || (row.0 >= min_attempts && row.3) {
            return JobState {
                attempts: row.0,
                finished: row.1,
                dead: row.2,
            };
        }
        assert!(
            Instant::now() < deadline,
            "job {job_id} did not settle within {POLL_TIMEOUT:?}: {row:?}"
        );
        // pack-lint: allow-sleep polling platform.jobs with 10s deadline
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

async fn run_one_job(
    db: &Db,
    job_id: i64,
    ports: Arc<Ports>,
    handlers: Vec<JobHandlerDef>,
) -> JobState {
    run_job_until(db, job_id, ports, handlers, 1).await
}

/// Runs a worker until the job finishes, dies or reaches `min_attempts`, then
/// stops the worker and returns the state left in the database.
async fn run_job_until(
    db: &Db,
    job_id: i64,
    ports: Arc<Ports>,
    handlers: Vec<JobHandlerDef>,
    min_attempts: i32,
) -> JobState {
    let token = CancellationToken::new();
    let worker = tokio::spawn(run_worker_with_ports(
        db.clone(),
        ports,
        handlers,
        fast_opts(),
        token.clone(),
    ));
    wait_for_job_attempt(db, job_id, min_attempts).await;
    token.cancel();
    tokio::time::timeout(Duration::from_secs(5), worker)
        .await
        .expect("worker shutdown timed out")
        .expect("worker task joined");
    wait_for_job_attempt(db, job_id, 0).await
}

fn sample_doc(text: &str) -> BlockDocument {
    let mut n = 0usize;
    BlockDocument::from_plain_text(text, || {
        n += 1;
        ParagraphId::new(format!("p{n}"))
    })
}

async fn latest_job_id(db: &Db, kind: &str) -> i64 {
    sqlx::query_scalar("select id from platform.jobs where kind = $1 order by id desc limit 1")
        .bind(kind)
        .fetch_one(db.pool())
        .await
        .expect("latest job id")
}

/// The chapter, its published neighbours (previous, then next), the story and
/// the shared lists. Never `StoryChapters`: that expires every chapter page.
fn expected_tags(
    story_id: StoryId,
    chapter_id: ChapterId,
    neighbours: &[ChapterId],
) -> Vec<CacheTag> {
    let mut tags = vec![CacheTag::Chapter(chapter_id)];
    tags.extend(neighbours.iter().copied().map(CacheTag::Chapter));
    tags.extend([CacheTag::Story(story_id), CacheTag::Home, CacheTag::Latest]);
    tags
}

/// The chapter, its published neighbours (previous, then next), the story, home.
fn expected_paths(slug: &str, number: u32, neighbours: &[u32]) -> Vec<String> {
    let mut paths = vec![format!("/truyen/{slug}/chuong-{number}")];
    paths.extend(
        neighbours
            .iter()
            .map(|n| format!("/truyen/{slug}/chuong-{n}")),
    );
    paths.push(format!("/truyen/{slug}"));
    paths.push("/".to_owned());
    paths
}

/// Inserts a chapter row without content (the handler never reads content).
async fn insert_chapter(db: &Db, story_id: StoryId, number: i32, state: &str) -> ChapterId {
    let id = ChapterId::new();
    sqlx::query(
        "insert into catalog.chapters ( \
            id, story_id, number, draft_order, title, state, published_at, word_count \
        ) values ($1, $2, $3, $3, 'Chương', $4::catalog.chapter_state, now(), 3)",
    )
    .bind(id.as_uuid())
    .bind(story_id)
    .bind(number)
    .bind(state)
    .execute(db.pool())
    .await
    .expect("insert chapter");
    id
}

async fn enqueue_event(
    db: &Db,
    story: StoryId,
    chapter: ChapterId,
    author: UserId,
    number: u32,
) -> i64 {
    let mut conn = db.pool().acquire().await.unwrap();
    enqueue(
        &mut conn,
        NewJob {
            kind: "catalog.revalidate_pages",
            payload: json!({
                "event": "catalog.chapter_published.v1",
                "eventId": Uuid::now_v7(),
                "occurredAt": ts(1_700_000_000),
                "data": {
                    "storyId": story,
                    "chapterId": chapter,
                    "number": number,
                    "authorId": author,
                },
            }),
            dedupe_key: Some(format!("evt-{}", Uuid::now_v7())),
            ..NewJob::default()
        },
    )
    .await
    .unwrap()
    .expect("enqueued")
}

struct Fixture {
    t: TestDb,
    author: UserId,
    story: StoryId,
    ch1: ChapterId,
    ch2: ChapterId,
    registry: Registry,
}

/// A visible story with published chapters 1 and 2.
async fn two_chapter_story(slug: &str) -> Fixture {
    let _ = log_buffer();
    let t = TestDb::new().await;
    let author = UserId::new();
    let story = StoryId::new();
    let mut conn = t.db.pool().acquire().await.unwrap();
    let ch1 = ChapterId::new();
    seed_visible_story(&mut conn, story, author, slug, ch1, 1).await;
    drop(conn);
    let ch2 = insert_chapter(&t.db, story, 2, "published").await;
    let registry = Registry::build(&[catalog::module()]).expect("registry");
    Fixture {
        t,
        author,
        story,
        ch1,
        ch2,
        registry,
    }
}

fn log_mark() -> usize {
    log_buffer()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .len()
}

/// Whether a WARN line written since `mark` lists this path and status.
/// Home is `/`, which every path contains, so its line must name no other page.
fn warned_about(mark: usize, path: &str, status: u16) -> bool {
    logs_since(mark).lines().any(|line| {
        line.contains("\"WARN\"")
            && line.contains(path)
            && line.contains(&status.to_string())
            && (path != "/" || !line.contains("/truyen/"))
    })
}

/// Enqueues the event for chapter 2 and runs one attempt with this warm result.
async fn attempt_with_failures(f: &Fixture, failed: &[(String, u16)]) -> (JobState, Vec<Call>) {
    let job_id = enqueue_event(&f.t.db, f.story, f.ch2, f.author, 2).await;
    let port = Arc::new(ScriptedRevalidator::new(failed));
    let ports = Arc::new(Ports {
        page_revalidator: Arc::clone(&port) as Arc<dyn PageRevalidator>,
        ..Ports::default()
    });
    let state = run_one_job(&f.t.db, job_id, ports, f.registry.job_handlers()).await;
    // Retries are delayed at random; do not let a later worker pick this job up.
    sqlx::query("update platform.jobs set run_at = now() + interval '1 day' where id = $1")
        .bind(job_id)
        .execute(f.t.db.pool())
        .await
        .unwrap();
    let calls = port.calls.lock().unwrap().clone();
    (state, calls)
}

struct FailingRevalidator {
    err: PortError,
    revalidated: AtomicBool,
    warmed: AtomicBool,
}

#[async_trait::async_trait]
impl PageRevalidator for FailingRevalidator {
    async fn revalidate(&self, _tags: &[CacheTag]) -> Result<u32, PortError> {
        self.revalidated.store(true, Ordering::SeqCst);
        Err(self.err.clone())
    }

    async fn warm(&self, _paths: &[String]) -> Result<WarmReport, PortError> {
        self.warmed.store(true, Ordering::SeqCst);
        Ok(WarmReport::default())
    }
}

/// Records calls; every `warm` reports the same failures, so a job retried
/// early (the back-off is random from 0 s) cannot succeed by accident.
struct ScriptedRevalidator {
    calls: Mutex<Vec<Call>>,
    failed: Vec<(String, u16)>,
}

impl ScriptedRevalidator {
    fn new(failed: &[(String, u16)]) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            failed: failed.to_vec(),
        }
    }
}

#[async_trait::async_trait]
impl PageRevalidator for ScriptedRevalidator {
    async fn revalidate(&self, tags: &[CacheTag]) -> Result<u32, PortError> {
        self.calls
            .lock()
            .unwrap()
            .push(Call::Revalidate(tags.to_vec()));
        Ok(u32::try_from(tags.len()).unwrap_or(0))
    }

    async fn warm(&self, paths: &[String]) -> Result<WarmReport, PortError> {
        self.calls.lock().unwrap().push(Call::Warm(paths.to_vec()));
        Ok(WarmReport {
            ok: u32::try_from(paths.len().saturating_sub(self.failed.len())).unwrap_or(0),
            failed: self.failed.clone(),
        })
    }
}

/// Notes, for each port call, whether the pool ever became idle during it.
struct IdlePoolProbe {
    pool: sqlx::PgPool,
    idle: Mutex<Vec<(&'static str, bool)>>,
}

impl IdlePoolProbe {
    /// A connection goes back to the pool shortly after it is dropped, and the test's own
    /// polling borrows one for a moment, so this waits for one idle instant (2 s at most).
    async fn note(&self, call: &'static str) {
        let deadline = Instant::now() + Duration::from_secs(2);
        let idle = loop {
            if self.pool.size() as usize == self.pool.num_idle() {
                break true;
            }
            if Instant::now() > deadline {
                break false;
            }
            // pack-lint: allow-sleep polling the pool with a 2 s deadline
            tokio::time::sleep(Duration::from_millis(1)).await;
        };
        self.idle.lock().unwrap().push((call, idle));
    }
}

#[async_trait::async_trait]
impl PageRevalidator for IdlePoolProbe {
    async fn revalidate(&self, tags: &[CacheTag]) -> Result<u32, PortError> {
        self.note("revalidate").await;
        Ok(u32::try_from(tags.len()).unwrap_or(0))
    }

    async fn warm(&self, paths: &[String]) -> Result<WarmReport, PortError> {
        self.note("warm").await;
        Ok(WarmReport {
            ok: u32::try_from(paths.len()).unwrap_or(0),
            failed: Vec::new(),
        })
    }
}

mod jobs {
    use super::*;

    /// The worker's pool has as many connections as job slots. A handler that keeps one
    /// while it waits for the website stops the scheduler and the other jobs (#189).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn no_connection_held_during_port_calls() {
        run_with_timeout("jobs::no_connection_held_during_port_calls", async {
            let f = two_chapter_story("giu-ket-noi").await;
            let job_id = enqueue_event(&f.t.db, f.story, f.ch2, f.author, 2).await;
            let probe = Arc::new(IdlePoolProbe {
                pool: f.t.db.pool().clone(),
                idle: Mutex::new(Vec::new()),
            });
            let ports = Arc::new(Ports {
                page_revalidator: Arc::clone(&probe) as Arc<dyn PageRevalidator>,
                ..Ports::default()
            });
            let state = run_one_job(&f.t.db, job_id, ports, f.registry.job_handlers()).await;
            assert!(state.finished, "{state:?}");
            assert_eq!(
                *probe.idle.lock().unwrap(),
                [("revalidate", true), ("warm", true)],
                "the handler must release its database connection before it calls the port"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn revalidate_then_warm_order() {
        run_with_timeout("jobs::revalidate_then_warm_order", async {
            let t = TestDb::new().await;
            let author = UserId::new();
            let story = StoryId::new();
            let ch1 = ChapterId::new();
            let slug = "thu-reval-order";
            let mut conn = t.db.pool().acquire().await.unwrap();
            seed_visible_story(&mut conn, story, author, slug, ch1, 1).await;
            drop(conn);

            let registry = Arc::new(Registry::build(&[catalog::module()]).expect("registry"));
            let reg_clone = Arc::clone(&registry);
            let ctx = test_ctx(author, ts(1_700_000_000));
            let doc = sample_doc("Chương hai.");
            let ch2 = platform::with_tx(&t.db, move |c| {
                Box::pin(async move {
                    publish_new_chapter(c, &ctx, &reg_clone, story, "Chương 2", doc).await
                })
            })
            .await
            .expect("publish");

            let job_id = latest_job_id(&t.db, "catalog.revalidate_pages").await;
            let mark_ok = log_buffer()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .len();
            let fake = Arc::new(FakeRevalidator::default());
            let ports = Arc::new(Ports {
                page_revalidator: Arc::clone(&fake) as Arc<dyn PageRevalidator>,
                ..Ports::default()
            });
            let state = run_one_job(&t.db, job_id, ports, registry.job_handlers()).await;
            assert!(state.finished && !state.dead, "state={state:?}");
            let calls = fake.calls.lock().unwrap().clone();
            assert_eq!(
                calls,
                vec![
                    Call::Revalidate(expected_tags(story, ch2.id, &[ch1])),
                    Call::Warm(expected_paths(slug, 2, &[1])),
                ]
            );
            let ok_logs = logs_since(mark_ok);
            for line in ok_logs.lines() {
                if let Ok(v) = serde_json::from_str::<Value>(line) {
                    let target = v["target"].as_str().unwrap_or("");
                    let is_catalog = target == "catalog" || target.starts_with("catalog::");
                    // Other tests log expected warnings in parallel: look at this story only.
                    let mentions_warm =
                        line.contains(slug) && line.to_ascii_lowercase().contains("warm");
                    assert!(
                        !(v["level"] == "WARN" && is_catalog && mentions_warm),
                        "unexpected warm WARN on clean warm: {line}"
                    );
                }
            }
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn idempotent_twice() {
        run_with_timeout("jobs::idempotent_twice", async {
            let t = TestDb::new().await;
            let author = UserId::new();
            let story = StoryId::new();
            let ch1 = ChapterId::new();
            let slug = "thu-idempotent";
            let mut conn = t.db.pool().acquire().await.unwrap();
            seed_visible_story(&mut conn, story, author, slug, ch1, 1).await;
            drop(conn);

            let registry = Arc::new(Registry::build(&[catalog::module()]).expect("registry"));
            let reg_clone = Arc::clone(&registry);
            let ctx = test_ctx(author, ts(1_700_000_000));
            let doc = sample_doc("Nội dung.");
            let ch2 = platform::with_tx(&t.db, move |c| {
                Box::pin(async move {
                    publish_new_chapter(c, &ctx, &reg_clone, story, "Chương 2", doc).await
                })
            })
            .await
            .expect("publish");

            let j1 = latest_job_id(&t.db, "catalog.revalidate_pages").await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let payload: Value =
                sqlx::query_scalar("select payload from platform.jobs where id = $1")
                    .bind(j1)
                    .fetch_one(&mut *conn)
                    .await
                    .unwrap();
            let j2 = enqueue(
                &mut conn,
                NewJob {
                    kind: "catalog.revalidate_pages",
                    payload,
                    dedupe_key: Some(format!("idem-{}", Uuid::now_v7())),
                    ..NewJob::default()
                },
            )
            .await
            .unwrap()
            .expect("enqueued second");
            drop(conn);

            let fake = Arc::new(FakeRevalidator::default());
            let ports = Arc::new(Ports {
                page_revalidator: Arc::clone(&fake) as Arc<dyn PageRevalidator>,
                ..Ports::default()
            });
            let s1 = run_one_job(&t.db, j1, Arc::clone(&ports), registry.job_handlers()).await;
            let s2 = run_one_job(&t.db, j2, ports, registry.job_handlers()).await;
            assert!(s1.finished && !s1.dead);
            assert!(s2.finished && !s2.dead);
            let calls = fake.calls.lock().unwrap().clone();
            let expected = vec![
                Call::Revalidate(expected_tags(story, ch2.id, &[ch1])),
                Call::Warm(expected_paths(slug, 2, &[1])),
            ];
            assert_eq!(calls.len(), 4);
            assert_eq!(&calls[0..2], expected.as_slice());
            assert_eq!(&calls[2..4], expected.as_slice());
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn unavailable_retries() {
        run_with_timeout("jobs::unavailable_retries", async {
            let t = TestDb::new().await;
            let author = UserId::new();
            let story = StoryId::new();
            let ch1 = ChapterId::new();
            let mut conn = t.db.pool().acquire().await.unwrap();
            seed_visible_story(&mut conn, story, author, "thu-unavail", ch1, 1).await;
            drop(conn);

            let registry = Arc::new(Registry::build(&[catalog::module()]).expect("registry"));
            let reg_clone = Arc::clone(&registry);
            let ctx = test_ctx(author, ts(1_700_000_000));
            let doc = sample_doc("Nội dung.");
            platform::with_tx(&t.db, move |c| {
                Box::pin(async move {
                    publish_new_chapter(c, &ctx, &reg_clone, story, "Chương 2", doc).await
                })
            })
            .await
            .expect("publish");

            let job_id = latest_job_id(&t.db, "catalog.revalidate_pages").await;
            let failing = Arc::new(FailingRevalidator {
                err: PortError::Unavailable("connection refused".to_owned()),
                revalidated: AtomicBool::new(false),
                warmed: AtomicBool::new(false),
            });
            let ports = Arc::new(Ports {
                page_revalidator: Arc::clone(&failing) as Arc<dyn PageRevalidator>,
                ..Ports::default()
            });
            let state = run_one_job(&t.db, job_id, ports, registry.job_handlers()).await;
            assert!(state.attempts >= 1);
            assert!(!state.finished && !state.dead, "must retry: {state:?}");
            assert!(failing.revalidated.load(Ordering::SeqCst));
            assert!(!failing.warmed.load(Ordering::SeqCst));
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn rejected_dead_no_warm() {
        run_with_timeout("jobs::rejected_dead_no_warm", async {
            let t = TestDb::new().await;
            let author = UserId::new();
            let story = StoryId::new();
            let ch1 = ChapterId::new();
            let mut conn = t.db.pool().acquire().await.unwrap();
            seed_visible_story(&mut conn, story, author, "thu-reject", ch1, 1).await;
            drop(conn);

            let registry = Arc::new(Registry::build(&[catalog::module()]).expect("registry"));
            let reg_clone = Arc::clone(&registry);
            let ctx = test_ctx(author, ts(1_700_000_000));
            let doc = sample_doc("Nội dung.");
            platform::with_tx(&t.db, move |c| {
                Box::pin(async move {
                    publish_new_chapter(c, &ctx, &reg_clone, story, "Chương 2", doc).await
                })
            })
            .await
            .expect("publish");

            let job_id = latest_job_id(&t.db, "catalog.revalidate_pages").await;
            let failing = Arc::new(FailingRevalidator {
                err: PortError::Rejected(401),
                revalidated: AtomicBool::new(false),
                warmed: AtomicBool::new(false),
            });
            let ports = Arc::new(Ports {
                page_revalidator: Arc::clone(&failing) as Arc<dyn PageRevalidator>,
                ..Ports::default()
            });
            let state = run_one_job(&t.db, job_id, ports, registry.job_handlers()).await;
            assert_eq!(state.attempts, 1);
            assert!(state.dead, "401 rejection must dead-letter: {state:?}");
            assert!(failing.revalidated.load(Ordering::SeqCst));
            assert!(!failing.warmed.load(Ordering::SeqCst));
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn hidden_chapter_warms_gone_page() {
        run_with_timeout("jobs::hidden_chapter_warms_gone_page", async {
            let slug = "thu-hidden";
            let f = two_chapter_story(slug).await;
            sqlx::query("update catalog.chapters set state = 'hidden' where id = $1")
                .bind(f.ch2.as_uuid())
                .execute(f.t.db.pool())
                .await
                .unwrap();
            let chapter_page = format!("/truyen/{slug}/chuong-2");
            let expected = vec![
                Call::Revalidate(expected_tags(f.story, f.ch2, &[f.ch1])),
                Call::Warm(expected_paths(slug, 2, &[1])),
            ];

            // The 404 (or 410) is what replaces the cached page: a success, no warning.
            for status in [404, 410] {
                let mark = log_mark();
                let (state, calls) =
                    attempt_with_failures(&f, &[(chapter_page.clone(), status)]).await;
                assert!(state.finished && !state.dead, "{status}: {state:?}");
                assert_eq!(calls, expected, "{status}");
                assert!(!warned_about(mark, &chapter_page, status), "{status}");
            }

            // Anything else leaves the old copy in the cache. So does a 404 on a
            // page that must still exist.
            for (path, status) in [
                (chapter_page.clone(), 503),
                (format!("/truyen/{slug}/chuong-1"), 404),
                (format!("/truyen/{slug}"), 404),
                ("/".to_owned(), 404),
            ] {
                let mark = log_mark();
                let (state, _) = attempt_with_failures(&f, &[(path.clone(), status)]).await;
                assert!(
                    !state.finished && !state.dead,
                    "{path} {status} must retry: {state:?}"
                );
                assert!(warned_about(mark, &path, status), "{path} {status}");
            }
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn hidden_story_warms_gone_pages() {
        run_with_timeout("jobs::hidden_story_warms_gone_pages", async {
            let slug = "thu-hidden-story";
            let f = two_chapter_story(slug).await;
            sqlx::query("update catalog.stories set review_state = 'hidden' where id = $1")
                .bind(f.story)
                .execute(f.t.db.pool())
                .await
                .unwrap();
            let gone = [
                (format!("/truyen/{slug}/chuong-2"), 404),
                (format!("/truyen/{slug}/chuong-1"), 404),
                (format!("/truyen/{slug}"), 410),
            ];
            let (state, calls) = attempt_with_failures(&f, &gone).await;
            assert!(state.finished && !state.dead, "{state:?}");
            assert_eq!(
                calls,
                vec![
                    Call::Revalidate(expected_tags(f.story, f.ch2, &[f.ch1])),
                    Call::Warm(expected_paths(slug, 2, &[1])),
                ]
            );

            // Home always exists, so its 404 is a failure even among expected ones.
            let mut with_home = gone.to_vec();
            with_home.push(("/".to_owned(), 404));
            let (state, _) = attempt_with_failures(&f, &with_home).await;
            assert!(
                !state.finished && !state.dead,
                "home 404 must retry: {state:?}"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn warm_failure_retries() {
        run_with_timeout("jobs::warm_failure_retries", async {
            let slug = "thu-warm-fail";
            let f = two_chapter_story(slug).await;

            // Every page must exist here, so a 404 is a failure like a 503.
            for path in expected_paths(slug, 2, &[1]) {
                for status in [404, 503] {
                    let mark = log_mark();
                    let (state, _) = attempt_with_failures(&f, &[(path.clone(), status)]).await;
                    assert!(
                        !state.finished && !state.dead,
                        "{path} {status} must retry: {state:?}"
                    );
                    assert!(warned_about(mark, &path, status), "{path} {status}");
                }
            }

            // The retry revalidates and warms everything again, then succeeds.
            let job_id = enqueue_event(&f.t.db, f.story, f.ch2, f.author, 2).await;
            let failing = Arc::new(ScriptedRevalidator::new(&[(
                format!("/truyen/{slug}/chuong-1"),
                502,
            )]));
            let ports = Arc::new(Ports {
                page_revalidator: failing as Arc<dyn PageRevalidator>,
                ..Ports::default()
            });
            let first = run_one_job(&f.t.db, job_id, ports, f.registry.job_handlers()).await;
            assert!(!first.finished && !first.dead, "{first:?}");
            sqlx::query(
                "update platform.jobs set run_at = now() - interval '1 second' where id = $1",
            )
            .bind(job_id)
            .execute(f.t.db.pool())
            .await
            .unwrap();
            let fake = Arc::new(FakeRevalidator::default());
            let ports = Arc::new(Ports {
                page_revalidator: Arc::clone(&fake) as Arc<dyn PageRevalidator>,
                ..Ports::default()
            });
            let second = run_job_until(
                &f.t.db,
                job_id,
                ports,
                f.registry.job_handlers(),
                first.attempts + 1,
            )
            .await;
            assert!(second.finished && !second.dead, "{second:?}");
            assert_eq!(
                *fake.calls.lock().unwrap(),
                vec![
                    Call::Revalidate(expected_tags(f.story, f.ch2, &[f.ch1])),
                    Call::Warm(expected_paths(slug, 2, &[1])),
                ]
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn neighbour_pages_warmed() {
        run_with_timeout("jobs::neighbour_pages_warmed", async {
            let slug = "thu-neighbours";
            let f = two_chapter_story(slug).await;
            // 1 and 2 are published. The nearest published neighbours of 5 are 2 and 8.
            let ch8 = insert_chapter(&f.t.db, f.story, 8, "published").await;
            for (number, state) in [
                (3, "hidden"),
                (4, "draft"),
                (6, "hidden"),
                (7, "deleted"),
                (9, "published"),
            ] {
                insert_chapter(&f.t.db, f.story, number, state).await;
            }
            let ch5 = insert_chapter(&f.t.db, f.story, 5, "published").await;
            // Another story has closer numbers; they must not be picked.
            let other = StoryId::new();
            sqlx::query(
                "insert into catalog.stories ( \
                    id, slug, author_id, title, review_state, published_chapter_count \
                ) values ($1, 'thu-other', $2, 'Khác', 'approved', 2)",
            )
            .bind(other)
            .bind(f.author)
            .execute(f.t.db.pool())
            .await
            .unwrap();
            insert_chapter(&f.t.db, other, 4, "published").await;
            insert_chapter(&f.t.db, other, 6, "published").await;

            let job_id = enqueue_event(&f.t.db, f.story, ch5, f.author, 5).await;
            let fake = Arc::new(FakeRevalidator::default());
            let ports = Arc::new(Ports {
                page_revalidator: Arc::clone(&fake) as Arc<dyn PageRevalidator>,
                ..Ports::default()
            });
            let state = run_one_job(&f.t.db, job_id, ports, f.registry.job_handlers()).await;
            assert!(state.finished && !state.dead, "{state:?}");
            assert_eq!(
                *fake.calls.lock().unwrap(),
                vec![
                    Call::Revalidate(expected_tags(f.story, ch5, &[f.ch2, ch8])),
                    Call::Warm(expected_paths(slug, 5, &[2, 8])),
                ]
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn current_number_used() {
        run_with_timeout("jobs::current_number_used", async {
            let slug = "thu-renumbered";
            let f = two_chapter_story(slug).await;
            sqlx::query("update catalog.chapters set number = 9 where id = $1")
                .bind(f.ch2.as_uuid())
                .execute(f.t.db.pool())
                .await
                .unwrap();
            // The event still says 2. Its neighbours there would be 1 and 5; the
            // neighbours of the current number are 5 and 12.
            let ch5 = insert_chapter(&f.t.db, f.story, 5, "published").await;
            let ch12 = insert_chapter(&f.t.db, f.story, 12, "published").await;
            let (state, calls) = attempt_with_failures(&f, &[]).await;
            assert!(state.finished && !state.dead, "{state:?}");
            assert_eq!(
                calls,
                vec![
                    Call::Revalidate(expected_tags(f.story, f.ch2, &[ch5, ch12])),
                    Call::Warm(expected_paths(slug, 9, &[5, 12])),
                ]
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn purged_rows() {
        run_with_timeout("jobs::purged_rows", async {
            let slug = "thu-purged";
            let f = two_chapter_story(slug).await;
            sqlx::query("delete from catalog.chapters where id = $1")
                .bind(f.ch2.as_uuid())
                .execute(f.t.db.pool())
                .await
                .unwrap();
            // Chapter row gone: the event's number is used and its 404 is expected.
            let (state, calls) =
                attempt_with_failures(&f, &[(format!("/truyen/{slug}/chuong-2"), 404)]).await;
            assert!(state.finished && !state.dead, "{state:?}");
            assert_eq!(
                calls,
                vec![
                    Call::Revalidate(expected_tags(f.story, f.ch2, &[f.ch1])),
                    Call::Warm(expected_paths(slug, 2, &[1])),
                ]
            );

            // Story row gone: the slug is unknown, so only home can be warmed.
            let (story, chapter) = (StoryId::new(), ChapterId::new());
            let job_id = enqueue_event(&f.t.db, story, chapter, f.author, 1).await;
            let fake = Arc::new(FakeRevalidator::default());
            let ports = Arc::new(Ports {
                page_revalidator: Arc::clone(&fake) as Arc<dyn PageRevalidator>,
                ..Ports::default()
            });
            let state = run_one_job(&f.t.db, job_id, ports, f.registry.job_handlers()).await;
            assert!(state.finished && !state.dead, "{state:?}");
            assert_eq!(
                *fake.calls.lock().unwrap(),
                vec![
                    Call::Revalidate(expected_tags(story, chapter, &[])),
                    Call::Warm(vec!["/".to_owned()]),
                ]
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn noop_ok() {
        run_with_timeout("jobs::noop_ok", async {
            let t = TestDb::new().await;
            let author = UserId::new();
            let story = StoryId::new();
            let ch1 = ChapterId::new();
            let mut conn = t.db.pool().acquire().await.unwrap();
            seed_visible_story(&mut conn, story, author, "thu-noop", ch1, 1).await;
            drop(conn);

            let registry = Arc::new(Registry::build(&[catalog::module()]).expect("registry"));
            let reg_clone = Arc::clone(&registry);
            let ctx = test_ctx(author, ts(1_700_000_000));
            let doc = sample_doc("Nội dung.");
            platform::with_tx(&t.db, move |c| {
                Box::pin(async move {
                    publish_new_chapter(c, &ctx, &reg_clone, story, "Chương 2", doc).await
                })
            })
            .await
            .expect("publish");

            let job_id = latest_job_id(&t.db, "catalog.revalidate_pages").await;
            let state = run_one_job(
                &t.db,
                job_id,
                Arc::new(Ports::default()),
                registry.job_handlers(),
            )
            .await;
            assert!(
                state.finished && !state.dead,
                "noop must succeed: {state:?}"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn envelope_from_golden() {
        run_with_timeout("jobs::envelope_from_golden", async {
            let path =
                repo_root().join("backend/contracts/events/catalog.chapter_published.v1.json");
            let golden: Value = serde_json::from_str(
                &std::fs::read_to_string(&path)
                    .unwrap_or_else(|e| panic!("read {}: {e}", path.display())),
            )
            .expect("valid golden JSON");
            let story =
                StoryId::from_uuid(Uuid::parse_str(golden["storyId"].as_str().unwrap()).unwrap());
            let ch = ChapterId::from_uuid(
                Uuid::parse_str(golden["chapterId"].as_str().unwrap()).unwrap(),
            );
            let author =
                UserId::from_uuid(Uuid::parse_str(golden["authorId"].as_str().unwrap()).unwrap());
            let number = u32::try_from(golden["number"].as_u64().unwrap()).unwrap();
            let slug = "golden-story";

            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            seed_visible_story(
                &mut conn,
                story,
                author,
                slug,
                ch,
                i32::try_from(number).unwrap(),
            )
            .await;
            let envelope = json!({
                "event": "catalog.chapter_published.v1",
                "eventId": Uuid::now_v7(),
                "occurredAt": ts(1_700_000_000),
                "data": golden,
            });
            let job_id = enqueue(
                &mut conn,
                NewJob {
                    kind: "catalog.revalidate_pages",
                    payload: envelope,
                    dedupe_key: Some(format!("golden-{}", Uuid::now_v7())),
                    ..NewJob::default()
                },
            )
            .await
            .unwrap()
            .expect("enqueued");
            drop(conn);

            let registry = Registry::build(&[catalog::module()]).expect("registry");
            let fake = Arc::new(FakeRevalidator::default());
            let ports = Arc::new(Ports {
                page_revalidator: Arc::clone(&fake) as Arc<dyn PageRevalidator>,
                ..Ports::default()
            });
            let state = run_one_job(&t.db, job_id, ports, registry.job_handlers()).await;
            assert!(state.finished && !state.dead);
            let calls = fake.calls.lock().unwrap().clone();
            assert_eq!(
                calls,
                vec![
                    Call::Revalidate(expected_tags(story, ch, &[])),
                    Call::Warm(expected_paths(slug, number, &[])),
                ]
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn worker_passes_ports() {
        run_with_timeout("jobs::worker_passes_ports", async {
            let def = catalog::module();
            assert!(
                def.subscriptions.iter().any(|s| {
                    s.event_kind == "catalog.chapter_published.v1"
                        && s.handler_kind == "catalog.revalidate_pages"
                }),
                "missing chapter_published subscription"
            );
            let jdef = def
                .jobs
                .iter()
                .find(|j| j.kind == "catalog.revalidate_pages")
                .expect("missing catalog.revalidate_pages job");
            assert_eq!(jdef.timeout, Duration::from_secs(30));

            let t = TestDb::new().await;
            let probe = |ctx: JobContext,
                         _payload: Value|
             -> std::pin::Pin<
                Box<dyn Future<Output = Result<(), JobError>> + Send>,
            > {
                Box::pin(async move {
                    let count = ctx
                        .ports
                        .page_revalidator
                        .revalidate(&[CacheTag::Home])
                        .await
                        .map_err(|e| JobError::Permanent(e.into()))?;
                    if count == 1 {
                        Ok(())
                    } else {
                        Err(JobError::Permanent(anyhow::anyhow!("got count {count}")))
                    }
                })
            };
            let handlers = vec![JobHandlerDef {
                kind: "test.port_probe",
                handler: probe,
                timeout: Duration::from_secs(5),
            }];
            let mut conn = t.db.pool().acquire().await.unwrap();
            let j1 = enqueue(
                &mut conn,
                NewJob {
                    kind: "test.port_probe",
                    dedupe_key: Some(format!("probe1-{}", Uuid::now_v7())),
                    ..NewJob::default()
                },
            )
            .await
            .unwrap()
            .expect("j1");
            drop(conn);

            // run_worker_with_ports receives FakeRevalidator (returns 1 -> Ok).
            let fake = Arc::new(FakeRevalidator::default());
            let ports = Arc::new(Ports {
                page_revalidator: Arc::clone(&fake) as Arc<dyn PageRevalidator>,
                ..Ports::default()
            });
            let token1 = CancellationToken::new();
            let w1 = tokio::spawn(run_worker_with_ports(
                t.db.clone(),
                ports,
                vec![JobHandlerDef {
                    kind: "test.port_probe",
                    handler: probe,
                    timeout: Duration::from_secs(5),
                }],
                fast_opts(),
                token1.clone(),
            ));
            let s1 = wait_for_job_attempt(&t.db, j1, 1).await;
            token1.cancel();
            let _ = w1.await;
            assert!(
                s1.finished && !s1.dead,
                "with_ports must pass FakeRevalidator: {s1:?}"
            );
            assert_eq!(fake.calls.lock().unwrap().len(), 1);

            // Enqueue j2 only after w1 has stopped so w2 (run_worker) claims it.
            let mut conn = t.db.pool().acquire().await.unwrap();
            let j2 = enqueue(
                &mut conn,
                NewJob {
                    kind: "test.port_probe",
                    dedupe_key: Some(format!("probe2-{}", Uuid::now_v7())),
                    ..NewJob::default()
                },
            )
            .await
            .unwrap()
            .expect("j2");
            drop(conn);

            // run_worker delegates with NoopRevalidator (returns 0 -> Permanent).
            let token2 = CancellationToken::new();
            let w2 = tokio::spawn(run_worker(
                t.db.clone(),
                handlers,
                fast_opts(),
                token2.clone(),
            ));
            let s2 = wait_for_job_attempt(&t.db, j2, 1).await;
            token2.cancel();
            let _ = w2.await;
            assert!(
                s2.dead,
                "run_worker must delegate with NoopRevalidator: {s2:?}"
            );
            assert_eq!(fake.calls.lock().unwrap().len(), 1);
        })
        .await;
    }
}

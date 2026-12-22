//! Acceptance tests for M0-18 (`catalog.revalidate_pages` and `run_worker_with_ports`).
//!
//! Written by a test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-18/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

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

async fn wait_for_job_attempt(db: &Db, job_id: i64) -> JobState {
    let deadline = Instant::now() + POLL_TIMEOUT;
    loop {
        let row: (i32, bool, bool) = sqlx::query_as(
            "select attempts, finished_at is not null, dead_at is not null \
             from platform.jobs where id = $1",
        )
        .bind(job_id)
        .fetch_one(db.pool())
        .await
        .expect("query job state");
        if row.1 || row.2 || row.0 >= 1 {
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
    let token = CancellationToken::new();
    let worker = tokio::spawn(run_worker_with_ports(
        db.clone(),
        ports,
        handlers,
        fast_opts(),
        token.clone(),
    ));
    let state = wait_for_job_attempt(db, job_id).await;
    token.cancel();
    tokio::time::timeout(Duration::from_secs(5), worker)
        .await
        .expect("worker shutdown timed out")
        .expect("worker task joined");
    state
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

fn expected_tags(story_id: StoryId, chapter_id: ChapterId) -> Vec<CacheTag> {
    vec![
        CacheTag::Chapter(chapter_id),
        CacheTag::StoryChapters(story_id),
        CacheTag::Story(story_id),
        CacheTag::Home,
        CacheTag::Latest,
    ]
}

fn expected_paths(slug: &str, number: u32) -> Vec<String> {
    vec![
        format!("/truyen/{slug}/chuong-{number}"),
        format!("/truyen/{slug}"),
        "/".to_owned(),
    ]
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

struct PartialWarmRevalidator {
    calls: Mutex<Vec<Call>>,
}

#[async_trait::async_trait]
impl PageRevalidator for PartialWarmRevalidator {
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
            ok: 2,
            failed: vec![("/__m0_18_warn_probe".to_owned(), 503)],
        })
    }
}

mod jobs {
    use super::*;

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
            });
            let state = run_one_job(&t.db, job_id, ports, registry.job_handlers()).await;
            assert!(state.finished && !state.dead, "state={state:?}");
            let calls = fake.calls.lock().unwrap().clone();
            assert_eq!(
                calls,
                vec![
                    Call::Revalidate(expected_tags(story, ch2.id)),
                    Call::Warm(expected_paths(slug, 2)),
                ]
            );
            let ok_logs = logs_since(mark_ok);
            for line in ok_logs.lines() {
                if let Ok(v) = serde_json::from_str::<Value>(line) {
                    let target = v["target"].as_str().unwrap_or("");
                    let is_catalog = target == "catalog" || target.starts_with("catalog::");
                    let mentions_warm = line.to_ascii_lowercase().contains("warm");
                    assert!(
                        !(v["level"] == "WARN" && is_catalog && mentions_warm),
                        "unexpected warm WARN on clean warm: {line}"
                    );
                }
            }

            // Partial warm failure must still succeed.
            let mut conn = t.db.pool().acquire().await.unwrap();
            let payload: Value =
                sqlx::query_scalar("select payload from platform.jobs where id = $1")
                    .bind(job_id)
                    .fetch_one(&mut *conn)
                    .await
                    .unwrap();
            let j2 = enqueue(
                &mut conn,
                NewJob {
                    kind: "catalog.revalidate_pages",
                    payload,
                    dedupe_key: Some(format!("partial-{}", Uuid::now_v7())),
                    ..NewJob::default()
                },
            )
            .await
            .unwrap()
            .expect("enqueued");
            drop(conn);
            let mark_warn = log_buffer()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .len();
            let partial = Arc::new(PartialWarmRevalidator {
                calls: Mutex::new(Vec::new()),
            });
            let s2 = run_one_job(
                &t.db,
                j2,
                Arc::new(Ports {
                    page_revalidator: Arc::clone(&partial) as Arc<dyn PageRevalidator>,
                }),
                registry.job_handlers(),
            )
            .await;
            assert!(s2.finished && !s2.dead, "partial warm must succeed: {s2:?}");
            let warn_logs = logs_since(mark_warn);
            let saw_warn = warn_logs.lines().any(|line| {
                line.contains("\"WARN\"")
                    && line.contains("/__m0_18_warn_probe")
                    && line.contains("503")
            });
            assert!(
                saw_warn,
                "expected WARN log listing /__m0_18_warn_probe (503), got:\n{warn_logs}"
            );
            assert_eq!(partial.calls.lock().unwrap().len(), 2);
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
            });
            let s1 = run_one_job(&t.db, j1, Arc::clone(&ports), registry.job_handlers()).await;
            let s2 = run_one_job(&t.db, j2, ports, registry.job_handlers()).await;
            assert!(s1.finished && !s1.dead);
            assert!(s2.finished && !s2.dead);
            let calls = fake.calls.lock().unwrap().clone();
            let expected = vec![
                Call::Revalidate(expected_tags(story, ch2.id)),
                Call::Warm(expected_paths(slug, 2)),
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
            });
            let state = run_one_job(&t.db, job_id, ports, registry.job_handlers()).await;
            assert_eq!(state.attempts, 1);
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
    async fn hidden_chapter_no_warm() {
        run_with_timeout("jobs::hidden_chapter_no_warm", async {
            let t = TestDb::new().await;
            let author = UserId::new();
            let story = StoryId::new();
            let ch1 = ChapterId::new();
            let mut conn = t.db.pool().acquire().await.unwrap();
            seed_visible_story(&mut conn, story, author, "thu-hidden", ch1, 1).await;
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

            sqlx::query("update catalog.chapters set state = 'hidden' where id = $1")
                .bind(ch2.id.as_uuid())
                .execute(t.db.pool())
                .await
                .unwrap();

            let job_id = latest_job_id(&t.db, "catalog.revalidate_pages").await;
            let fake = Arc::new(FakeRevalidator::default());
            let ports = Arc::new(Ports {
                page_revalidator: Arc::clone(&fake) as Arc<dyn PageRevalidator>,
            });
            let state = run_one_job(&t.db, job_id, ports, registry.job_handlers()).await;
            assert!(state.finished && !state.dead);
            let calls = fake.calls.lock().unwrap().clone();
            assert_eq!(calls, vec![Call::Revalidate(expected_tags(story, ch2.id))]);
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
            });
            let state = run_one_job(&t.db, job_id, ports, registry.job_handlers()).await;
            assert!(state.finished && !state.dead);
            let calls = fake.calls.lock().unwrap().clone();
            assert_eq!(
                calls,
                vec![
                    Call::Revalidate(expected_tags(story, ch)),
                    Call::Warm(expected_paths(slug, number)),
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
            let s1 = wait_for_job_attempt(&t.db, j1).await;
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
            let s2 = wait_for_job_attempt(&t.db, j2).await;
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

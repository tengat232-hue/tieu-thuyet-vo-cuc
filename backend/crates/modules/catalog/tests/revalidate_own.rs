//! Coder's own tests (M0-18): failures of `catalog.revalidate_pages` that the pack does not cover.
// `..Ports::default()` stands for the ports that Release 1 adds (PL-01).
#![allow(clippy::needless_update)]

use std::io::Write;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use kernel::{CacheTag, ChapterId, StoryId, UserId};
use platform::jobs::{NewJob, WorkerOptions, enqueue, run_worker_with_ports};
use platform::ports::{PageRevalidator, PortError, WarmReport};
use platform::testing::TestDb;
use platform::{Ports, Registry};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

const SLUG: &str = "truyen-thu";

/// Records the warmed paths; `warm` answers with the scripted result.
struct Port {
    revalidate: Result<u32, PortError>,
    warm: Result<WarmReport, PortError>,
    warmed: Mutex<Vec<String>>,
}

impl Port {
    fn warming(warm: Result<WarmReport, PortError>) -> Arc<Self> {
        Arc::new(Self {
            revalidate: Ok(1),
            warm,
            warmed: Mutex::new(Vec::new()),
        })
    }

    fn warmed(&self) -> Vec<String> {
        self.warmed.lock().expect("lock").clone()
    }
}

#[async_trait::async_trait]
impl PageRevalidator for Port {
    async fn revalidate(&self, _tags: &[CacheTag]) -> Result<u32, PortError> {
        self.revalidate.clone()
    }

    async fn warm(&self, paths: &[String]) -> Result<WarmReport, PortError> {
        self.warmed.lock().expect("lock").extend_from_slice(paths);
        self.warm.clone()
    }
}

struct Outcome {
    finished: bool,
    dead: bool,
    last_error: String,
}

/// One attempt of the job with this payload.
async fn attempt(t: &TestDb, port: Arc<Port>, payload: Value) -> Outcome {
    let mut conn = t.db.pool().acquire().await.expect("connection");
    let job = enqueue(
        &mut conn,
        NewJob {
            kind: "catalog.revalidate_pages",
            payload,
            ..NewJob::default()
        },
    )
    .await
    .expect("enqueue")
    .expect("no dedupe key");
    drop(conn);
    let shutdown = CancellationToken::new();
    let worker = tokio::spawn(run_worker_with_ports(
        t.db.clone(),
        Arc::new(Ports {
            page_revalidator: port,
            ..Ports::default()
        }),
        Registry::build(&[catalog::module()])
            .expect("registry")
            .job_handlers(),
        WorkerOptions {
            concurrency: 1,
            poll_interval: Duration::from_millis(10),
            lock_for: Duration::from_secs(30),
        },
        shutdown.clone(),
    ));
    let outcome = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let (finished, dead, last_error, settled): (bool, bool, Option<String>, bool) =
                sqlx::query_as(
                    "select finished_at is not null, dead_at is not null, last_error,
                            finished_at is not null or last_error is not null
                     from platform.jobs where id = $1",
                )
                .bind(job)
                .fetch_one(t.db.pool())
                .await
                .expect("job row");
            if settled {
                return Outcome {
                    finished,
                    dead,
                    last_error: last_error.unwrap_or_default(),
                };
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the attempt ends");
    shutdown.cancel();
    worker.await.expect("worker");
    outcome
}

fn event(story: StoryId, chapter: ChapterId, number: u32) -> Value {
    json!({
        "event": "catalog.chapter_published.v1",
        "data": {
            "storyId": story,
            "chapterId": chapter,
            "number": number,
            "authorId": UserId::new(),
        },
    })
}

/// A visible story whose only chapter has this state and number.
async fn story(t: &TestDb, state: &str, number: Option<i32>) -> (StoryId, ChapterId) {
    let (author, story, chapter) = (UserId::new(), StoryId::new(), ChapterId::new());
    sqlx::query("insert into catalog.author_profiles (user_id, pen_name) values ($1, 'Tác Giả')")
        .bind(author.as_uuid())
        .execute(t.db.pool())
        .await
        .expect("author");
    sqlx::query(
        "insert into catalog.stories
           (id, slug, author_id, title, review_state, published_chapter_count)
         values ($1, $2, $3, 'Truyện Thử', 'approved', 1)",
    )
    .bind(story.as_uuid())
    .bind(SLUG)
    .bind(author.as_uuid())
    .execute(t.db.pool())
    .await
    .expect("story");
    sqlx::query(
        "insert into catalog.chapters (id, story_id, number, title, state)
         values ($1, $2, $3, 'Chương', $4::catalog.chapter_state)",
    )
    .bind(chapter.as_uuid())
    .bind(story.as_uuid())
    .bind(number)
    .bind(state)
    .execute(t.db.pool())
    .await
    .expect("chapter");
    (story, chapter)
}

fn page(path: &str) -> String {
    format!("/truyen/{SLUG}{path}")
}

#[tokio::test]
async fn unreadable_event_goes_dead_without_a_call() {
    let t = TestDb::new().await;
    for payload in [
        json!({}),
        json!({ "data": { "storyId": "không phải uuid" } }),
    ] {
        let port = Port::warming(Ok(WarmReport::default()));
        let end = attempt(&t, Arc::clone(&port), payload).await;
        assert!(end.dead, "{}", end.last_error);
        assert!(end.last_error.contains("unreadable event data"));
        assert_eq!(port.warmed(), [""; 0]);
    }
}

#[tokio::test]
async fn a_failed_warm_call_follows_the_error_mapping() {
    let t = TestDb::new().await;
    let (story, chapter) = story(&t, "published", Some(1)).await;
    let port = Port::warming(Err(PortError::Unavailable("nginx is down".to_owned())));
    let end = attempt(&t, port, event(story, chapter, 1)).await;
    assert!(!end.finished, "retry: {}", end.last_error);
    assert!(end.last_error.contains("nginx is down"));

    let port = Port::warming(Err(PortError::Rejected(422)));
    let end = attempt(&t, port, event(story, chapter, 1)).await;
    assert!(end.dead, "{}", end.last_error);
}

#[tokio::test]
async fn a_database_failure_is_retried_with_its_cause() {
    let t = TestDb::new().await;
    let (story, chapter) = story(&t, "published", Some(1)).await;
    sqlx::query("alter table catalog.stories rename to stories_away")
        .execute(t.db.pool())
        .await
        .expect("rename");
    let port = Port::warming(Ok(WarmReport::default()));
    let end = attempt(&t, Arc::clone(&port), event(story, chapter, 1)).await;
    assert!(!end.finished, "retry: {}", end.last_error);
    assert!(
        end.last_error.contains("catalog.stories"),
        "{}",
        end.last_error
    );
    assert_eq!(port.warmed(), [""; 0]);
}

#[tokio::test]
async fn an_unpublished_chapter_without_number_uses_the_number_of_the_event() {
    let t = TestDb::new().await;
    let (story, chapter) = story(&t, "draft", None).await;
    let port = Port::warming(Ok(WarmReport {
        ok: 2,
        failed: vec![(page("/chuong-7"), 404)],
    }));
    let end = attempt(&t, Arc::clone(&port), event(story, chapter, 7)).await;
    assert!(end.finished && !end.dead, "{}", end.last_error);
    assert_eq!(port.warmed(), [page("/chuong-7"), page(""), "/".to_owned()]);
}

#[tokio::test]
async fn the_error_names_every_stale_page_and_no_expected_one() {
    let t = TestDb::new().await;
    let (story, chapter) = story(&t, "hidden", Some(3)).await;
    let port = Port::warming(Ok(WarmReport {
        ok: 0,
        failed: vec![
            ("/".to_owned(), 0),
            (page(""), 500),
            (page("/chuong-3"), 410),
        ],
    }));
    let end = attempt(&t, port, event(story, chapter, 3)).await;
    assert!(!end.finished, "retry: {}", end.last_error);
    assert_eq!(
        end.last_error,
        format!("could not warm / (0), {} (500)", page(""))
    );
}

static LOG: OnceLock<Arc<Mutex<Vec<u8>>>> = OnceLock::new();

struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("lock").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A job that goes dead leaves old pages in the cache, so its reason must be in the log.
#[tokio::test]
async fn a_rejected_refresh_is_logged_with_its_reason() {
    let log = Arc::clone(LOG.get_or_init(Arc::default));
    let writer = Arc::clone(&log);
    tracing_subscriber::fmt()
        .json()
        .with_writer(move || Log(Arc::clone(&writer)))
        .init();
    let t = TestDb::new().await;
    let (story, chapter) = story(&t, "published", Some(1)).await;
    let port = Arc::new(Port {
        revalidate: Err(PortError::Rejected(401)),
        warm: Ok(WarmReport::default()),
        warmed: Mutex::new(Vec::new()),
    });
    let end = attempt(&t, Arc::clone(&port), event(story, chapter, 1)).await;
    assert!(end.dead);
    assert_eq!(port.warmed(), [""; 0]);
    let text = String::from_utf8(log.lock().expect("lock").clone()).expect("UTF-8");
    let line = text
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("JSON"))
        .find(|line| line["fields"]["error"] == "revalidator rejected request: HTTP 401")
        .expect("a log line with the reason");
    assert_eq!(line["level"], "WARN");
    assert_eq!(line["target"], "catalog::jobs");
}

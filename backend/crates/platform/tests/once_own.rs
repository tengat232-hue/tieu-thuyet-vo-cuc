//! PL-02, the coder's own tests: the daily cleanup of the two tables, and a repeat that
//! asks for an answer of another form.

use std::time::{Duration, Instant};

use kernel::{AppError, UserId};
use platform::idempotency::idempotent;
use platform::jobs::{CLEANUP_JOB_KIND, NewJob, WorkerOptions, enqueue, run_worker};
use platform::testing::TestDb;
use tokio_util::sync::CancellationToken;

async fn count(t: &TestDb, table: &str) -> i64 {
    sqlx::query_scalar(&format!("select count(*) from platform.{table}"))
        .fetch_one(t.db.pool())
        .await
        .unwrap()
}

/// Rows just before their end stay, rows just past it go.
#[tokio::test]
async fn cleanup_removes_only_old_rows() {
    let t = TestDb::new().await;
    for age in ["29 days 23 hours", "30 days 1 hour"] {
        sqlx::query(&format!(
            "insert into platform.handled_events (handler, event_id, handled_at)
             values ('{age}', gen_random_uuid(), now() - interval '{age}')"
        ))
        .execute(t.db.pool())
        .await
        .unwrap();
    }
    for age in ["23 hours", "25 hours"] {
        sqlx::query(&format!(
            "insert into platform.idempotency_keys (user_id, key, request_hash, created_at)
             values (gen_random_uuid(), '{age}', '', now() - interval '{age}')"
        ))
        .execute(t.db.pool())
        .await
        .unwrap();
    }
    let mut conn = t.db.pool().acquire().await.unwrap();
    let job = NewJob {
        kind: CLEANUP_JOB_KIND,
        ..NewJob::default()
    };
    enqueue(&mut conn, job).await.unwrap();
    drop(conn);
    let stop = CancellationToken::new();
    let options = WorkerOptions {
        poll_interval: Duration::from_millis(20),
        ..WorkerOptions::default()
    };
    let worker = tokio::spawn(run_worker(t.db.clone(), Vec::new(), options, stop.clone()));
    let deadline = Instant::now() + Duration::from_secs(10);
    while count(&t, "handled_events").await + count(&t, "idempotency_keys").await > 2 {
        assert!(Instant::now() < deadline, "the old rows are still there");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    stop.cancel();
    worker.await.unwrap();
    let handlers: Vec<String> = sqlx::query_scalar("select handler from platform.handled_events")
        .fetch_all(t.db.pool())
        .await
        .unwrap();
    assert_eq!(handlers, ["29 days 23 hours"]);
    let keys: Vec<String> = sqlx::query_scalar("select key from platform.idempotency_keys")
        .fetch_all(t.db.pool())
        .await
        .unwrap();
    assert_eq!(keys, ["23 hours"]);
}

/// Two routes that share a key and a body: the second one never gets a wrong answer.
#[tokio::test]
async fn a_stored_answer_of_another_form_is_an_error() {
    let t = TestDb::new().await;
    let user = UserId::new();
    let text = idempotent(&t.db, user, Some("k"), b"{}", |_| {
        Box::pin(async { Ok("text".to_owned()) })
    });
    assert_eq!(text.await.unwrap(), "text");
    let number: Result<u8, AppError> = idempotent(&t.db, user, Some("k"), b"{}", |_| {
        Box::pin(async { Ok(1) })
    })
    .await;
    assert_eq!(number.unwrap_err().code, "internal.error");
}

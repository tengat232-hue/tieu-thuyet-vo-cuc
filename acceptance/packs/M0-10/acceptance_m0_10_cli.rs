//! Process acceptance test for M0-10 (`vocuc publish` CLI).
//!
//! Written by a test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-10/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use kernel::{BlockDocument, ChapterId, ParagraphId, RevisionId, StoryId, UserId};
use platform::testing::TestDb;
use serde_json::Value;
use sqlx::PgConnection;
use url::Url;
use uuid::Uuid;

const TEST_TIMEOUT: Duration = Duration::from_secs(30);
const CLI_TIMEOUT: Duration = Duration::from_secs(20);

fn admin_url() -> String {
    std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL must be set")
}

fn url_with_db(base: &str, db_name: &str) -> String {
    let mut u = Url::parse(base).expect("valid postgres URL");
    u.set_path(&format!("/{db_name}"));
    u.to_string()
}

fn run_cli(args: &[&str], db_url: &str) -> (ExitStatus, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_vocuc"))
        .args(args)
        .env("VOCUC_DATABASE_URL", db_url)
        .env("VOCUC_PUBLIC_ORIGIN", "http://localhost:3000")
        .env("VOCUC_LOG_LEVEL", "error")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn vocuc publish");
    let deadline = Instant::now() + CLI_TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait().expect("poll vocuc") {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("vocuc {args:?} timed out after {CLI_TIMEOUT:?}");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut stdout = String::new();
    let mut stderr = String::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut stdout)
        .unwrap();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    (status, stdout, stderr)
}

async fn seed_story_with_ch1(
    conn: &mut PgConnection,
    story_id: StoryId,
    slug: &str,
    author_id: UserId,
    state: &str,
) {
    let ch_id = ChapterId::new();
    let rev_id = RevisionId::new();
    sqlx::query("insert into catalog.author_profiles (user_id, pen_name) values ($1, $2)")
        .bind(author_id.as_uuid())
        .bind(format!("author-{slug}"))
        .execute(&mut *conn)
        .await
        .expect("seed author");
    sqlx::query(
        "insert into catalog.stories \
         (id, slug, author_id, title, review_state, published_chapter_count, \
          word_count, first_published_at, last_chapter_at) \
         values ($1, $2, $3, 'Truyện CLI', $4::catalog.review_state, 1, 5, now(), now())",
    )
    .bind(story_id.as_uuid())
    .bind(slug)
    .bind(author_id.as_uuid())
    .bind(state)
    .execute(&mut *conn)
    .await
    .expect("seed story");
    let doc = serde_json::json!({
        "version": 1,
        "blocks": [{ "id": "p1", "type": "paragraph", "text": "Chương một mở đầu truyện." }]
    });
    sqlx::query(
        "insert into catalog.chapters \
         (id, story_id, number, draft_order, title, state, published_at, word_count) \
         values ($1, $2, 1, 1, 'Chương 1', 'published'::catalog.chapter_state, now(), 5)",
    )
    .bind(ch_id.as_uuid())
    .bind(story_id.as_uuid())
    .execute(&mut *conn)
    .await
    .expect("seed ch1");
    sqlx::query(
        "insert into catalog.chapter_revisions \
         (id, chapter_id, revision_no, content, word_count, created_by) \
         values ($1, $2, 1, $3, 5, $4)",
    )
    .bind(rev_id.as_uuid())
    .bind(ch_id.as_uuid())
    .bind(&doc)
    .bind(author_id.as_uuid())
    .execute(&mut *conn)
    .await
    .expect("seed rev1");
    sqlx::query("update catalog.chapters set current_revision_id = $2 where id = $1")
        .bind(ch_id.as_uuid())
        .bind(rev_id.as_uuid())
        .execute(conn)
        .await
        .expect("link rev1");
}

mod cli {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn publish_prints_ids() {
        tokio::time::timeout(TEST_TIMEOUT, async {
            let t = TestDb::new().await;
            let visible_story = StoryId::new();
            let hidden_story = StoryId::new();
            let author_vis = UserId::new();
            let author_hid = UserId::new();
            {
                let mut conn = t.db.pool().acquire().await.unwrap();
                seed_story_with_ch1(
                    &mut conn,
                    visible_story,
                    "cli-visible",
                    author_vis,
                    "approved",
                )
                .await;
                seed_story_with_ch1(&mut conn, hidden_story, "cli-hidden", author_hid, "hidden")
                    .await;
            }

            let text = "Đoạn đầu tiếng Việt.\n\nĐoạn thứ hai kết thúc.\n";
            let tmp_path: PathBuf =
                std::env::temp_dir().join(format!("vocuc-m0-10-{}.txt", Uuid::now_v7()));
            std::fs::write(&tmp_path, text).expect("write temp chapter file");
            let file_arg = tmp_path.to_str().expect("utf-8 temp path").to_owned();
            let db_url = url_with_db(&admin_url(), t.name());

            let (status, stdout, stderr) = run_cli(
                &[
                    "publish",
                    "--story",
                    "cli-visible",
                    "--title",
                    "Chương CLI",
                    "--file",
                    &file_arg,
                ],
                &db_url,
            );
            assert!(
                status.success(),
                "vocuc publish failed: status={status} stdout={stdout:?} stderr={stderr:?}"
            );
            let parsed: Value = serde_json::from_str(stdout.trim())
                .unwrap_or_else(|e| panic!("stdout must be JSON: {e}: {stdout:?}"));
            let chapter_id_str = parsed["chapterId"].as_str().expect("chapterId string");
            let event_id_str = parsed["eventId"].as_str().expect("eventId string");
            let chapter_uuid = Uuid::parse_str(chapter_id_str).expect("valid chapterId UUID");
            assert!(Uuid::parse_str(event_id_str).is_ok(), "valid eventId UUID");
            assert_eq!(parsed["number"].as_u64(), Some(2));

            let mut n = 0_u32;
            let expected_doc = BlockDocument::from_plain_text(text, || {
                n += 1;
                ParagraphId::new(format!("p{n}"))
            });
            let mut conn = t.db.pool().acquire().await.unwrap();
            let (title, number, state, content): (String, i32, String, Value) = sqlx::query_as(
                "select c.title, c.number, c.state::text, r.content \
                 from catalog.chapters c \
                 join catalog.chapter_revisions r on r.id = c.current_revision_id \
                 where c.id = $1",
            )
            .bind(chapter_uuid)
            .fetch_one(&mut *conn)
            .await
            .expect("published chapter in db");
            assert_eq!(title, "Chương CLI");
            assert_eq!(number, 2);
            assert_eq!(state, "published");
            let saved_doc: BlockDocument = serde_json::from_value(content).expect("BlockDocument");
            saved_doc.validate().expect("valid saved document");
            let saved_texts: Vec<&str> = saved_doc.blocks.iter().map(|b| b.text.as_str()).collect();
            let expected_texts: Vec<&str> = expected_doc
                .blocks
                .iter()
                .map(|b| b.text.as_str())
                .collect();
            assert_eq!(saved_texts, expected_texts);

            // Hidden story must be refused with non-zero exit code.
            let (hid_status, _, _) = run_cli(
                &[
                    "publish",
                    "--story",
                    "cli-hidden",
                    "--title",
                    "Refused",
                    "--file",
                    &file_arg,
                ],
                &db_url,
            );
            let _ = std::fs::remove_file(&tmp_path);
            assert!(!hid_status.success(), "hidden story must be refused");
            let hid_count: i64 =
                sqlx::query_scalar("select count(*) from catalog.chapters where story_id = $1")
                    .bind(hidden_story.as_uuid())
                    .fetch_one(&mut *conn)
                    .await
                    .unwrap();
            assert_eq!(hid_count, 1);
        })
        .await
        .unwrap_or_else(|_| panic!("cli::publish_prints_ids: timed out after {TEST_TIMEOUT:?}"));
    }
}

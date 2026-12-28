//! Acceptance tests for M0-26 (catalog: M0 schema, repositories, read facades).
//!
//! Written by a test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-26/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
//! Integration tests never skip: a missing variable fails the test.
//!
//! Required in `backend/crates/modules/catalog/Cargo.toml` [dev-dependencies]:
//! kernel, `platform = { path = "../../platform", features = ["testing"] }`,
//! serde_json, sqlx (features: migrate, json), tokio (features: macros, rt,
//! rt-multi-thread, net, io-util, sync, time), url.
#![allow(clippy::pedantic)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use catalog::api::{
    StoryProgress, chapter_refs, public_chapter, public_paths, public_story_by_slug, story_refs,
};
use kernel::{Block, BlockDocument, BlockType, ChapterId, Mark, MarkSpan, ParagraphId};
use kernel::{RevisionId, StoryId, Timestamp, UserId};
use platform::testing::TestDb;
use platform::{ModuleDef, Registry, migrate};
use serde_json::Value;
use sqlx::postgres::{PgConnectOptions, PgSslMode};
use sqlx::{Connection, PgConnection};
use time::OffsetDateTime;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use url::Url;

const TEST_TIMEOUT: Duration = Duration::from_secs(30);

fn admin_url() -> String {
    std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL must be set")
}

fn url_with_db(base: &str, db_name: &str) -> String {
    let mut u = Url::parse(base).expect("valid postgres URL");
    u.set_path(&format!("/{db_name}"));
    u.to_string()
}

fn connect_opts(db_name: &str) -> PgConnectOptions {
    admin_url()
        .parse::<PgConnectOptions>()
        .expect("valid test database URL")
        .database(db_name)
        .ssl_mode(PgSslMode::Disable)
}

async fn run_with_timeout<F>(name: &str, fut: F)
where
    F: std::future::Future<Output = ()>,
{
    tokio::time::timeout(TEST_TIMEOUT, fut)
        .await
        .unwrap_or_else(|_| panic!("{name} timed out after {TEST_TIMEOUT:?}"));
}

fn ts(unix_secs: i64) -> Timestamp {
    Timestamp::from_offset(OffsetDateTime::from_unix_timestamp(unix_secs).unwrap())
}

fn sample_doc(text: &str) -> BlockDocument {
    BlockDocument {
        version: 1,
        blocks: vec![Block {
            id: ParagraphId::new("p1"),
            kind: BlockType::Paragraph,
            text: text.to_owned(),
            marks: vec![MarkSpan {
                mark: Mark::Bold,
                start: 0,
                end: 2,
            }],
        }],
    }
}

async fn insert_author(conn: &mut PgConnection, user_id: UserId, pen_name: &str) {
    sqlx::query("insert into catalog.author_profiles (user_id, pen_name) values ($1, $2)")
        .bind(user_id)
        .bind(pen_name)
        .execute(conn)
        .await
        .expect("insert author profile");
}

#[allow(clippy::too_many_arguments)]
async fn insert_story(
    conn: &mut PgConnection,
    id: StoryId,
    slug: &str,
    author_id: UserId,
    title: &str,
    synopsis: &str,
    review_state: &str,
    progress: &str,
    published_chapter_count: i32,
    word_count: i64,
    last_chapter_at: Option<Timestamp>,
    deleted_at: Option<Timestamp>,
) {
    sqlx::query(
        "insert into catalog.stories ( \
            id, slug, author_id, title, synopsis, review_state, progress, \
            published_chapter_count, word_count, last_chapter_at, deleted_at \
        ) values ( \
            $1, $2, $3, $4, $5, $6::catalog.review_state, $7::catalog.story_progress, \
            $8, $9, $10, $11 \
        )",
    )
    .bind(id)
    .bind(slug)
    .bind(author_id)
    .bind(title)
    .bind(synopsis)
    .bind(review_state)
    .bind(progress)
    .bind(published_chapter_count)
    .bind(word_count)
    .bind(last_chapter_at.map(|t| t.as_offset()))
    .bind(deleted_at.map(|t| t.as_offset()))
    .execute(conn)
    .await
    .expect("insert story");
}

#[allow(clippy::too_many_arguments)]
async fn insert_chapter(
    conn: &mut PgConnection,
    id: ChapterId,
    story_id: StoryId,
    number: Option<i32>,
    title: &str,
    state: &str,
    published_at: Option<Timestamp>,
    word_count: i32,
    author_id: UserId,
    doc: &BlockDocument,
) -> RevisionId {
    let rev_id = RevisionId::new();
    sqlx::query(
        "insert into catalog.chapters ( \
            id, story_id, number, draft_order, title, state, \
            published_at, current_revision_id, word_count \
        ) values ( \
            $1, $2, $3, coalesce($3, 1), $4, $5::catalog.chapter_state, \
            $6, $7, $8 \
        )",
    )
    .bind(id)
    .bind(story_id)
    .bind(number)
    .bind(title)
    .bind(state)
    .bind(published_at.map(|t| t.as_offset()))
    .bind(rev_id)
    .bind(word_count)
    .execute(&mut *conn)
    .await
    .expect("insert chapter");

    let content_json = serde_json::to_value(doc).expect("serialize BlockDocument");
    sqlx::query(
        "insert into catalog.chapter_revisions ( \
            id, chapter_id, revision_no, content, word_count, created_by \
        ) values ($1, $2, 1, $3, $4, $5)",
    )
    .bind(rev_id)
    .bind(id)
    .bind(content_json)
    .bind(word_count)
    .bind(author_id)
    .execute(&mut *conn)
    .await
    .expect("insert chapter revision");
    rev_id
}

async fn insert_extra_revision(
    conn: &mut PgConnection,
    chapter_id: ChapterId,
    revision_no: i32,
    doc: &BlockDocument,
    word_count: i32,
    author_id: UserId,
) -> RevisionId {
    let rev_id = RevisionId::new();
    let content_json = serde_json::to_value(doc).expect("serialize BlockDocument");
    sqlx::query(
        "insert into catalog.chapter_revisions ( \
            id, chapter_id, revision_no, content, word_count, created_by \
        ) values ($1, $2, $3, $4, $5, $6)",
    )
    .bind(rev_id)
    .bind(chapter_id)
    .bind(revision_no)
    .bind(content_json)
    .bind(word_count)
    .bind(author_id)
    .execute(conn)
    .await
    .expect("insert extra revision");
    rev_id
}

struct TempDbGuard {
    name: String,
    admin: String,
}

impl Drop for TempDbGuard {
    fn drop(&mut self) {
        let name = self.name.clone();
        let admin = self.admin.clone();
        let _ = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("drop runtime");
            rt.block_on(async move {
                if let Ok(Ok(mut conn)) =
                    tokio::time::timeout(Duration::from_secs(5), PgConnection::connect(&admin))
                        .await
                {
                    let _ = tokio::time::timeout(
                        Duration::from_secs(5),
                        sqlx::query(&format!("drop database if exists {name} with (force)"))
                            .execute(&mut conn),
                    )
                    .await;
                    let _ = conn.close().await;
                }
            });
        })
        .join();
    }
}

struct TaskGuard(tokio::task::JoinHandle<()>);

impl Drop for TaskGuard {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Counts PostgreSQL v3 Query ('Q') and Execute ('E') client messages.
async fn spawn_pg_query_counter(upstream_addr: String) -> (u16, Arc<AtomicUsize>, TaskGuard) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind proxy");
    let port = listener.local_addr().expect("proxy addr").port();
    let count = Arc::new(AtomicUsize::new(0));
    let count_c = Arc::clone(&count);
    let handle = tokio::spawn(async move {
        let Ok((client, _)) = listener.accept().await else {
            return;
        };
        let Ok(upstream) = TcpStream::connect(&upstream_addr).await else {
            return;
        };
        let (mut cr, mut cw) = client.into_split();
        let (mut ur, mut uw) = upstream.into_split();
        let c2u = async move {
            let mut buf = Vec::<u8>::with_capacity(4096);
            let mut tmp = [0u8; 4096];
            let mut startup_done = false;
            while let Ok(n) = cr.read(&mut tmp).await {
                if n == 0 {
                    break;
                }
                if uw.write_all(&tmp[..n]).await.is_err() {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
                if !startup_done {
                    if buf.len() < 4 {
                        continue;
                    }
                    let msg_len = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
                    if buf.len() < msg_len {
                        continue;
                    }
                    buf.drain(..msg_len);
                    startup_done = true;
                }
                loop {
                    if buf.len() < 5 {
                        break;
                    }
                    let msg_type = buf[0];
                    let msg_len = u32::from_be_bytes([buf[1], buf[2], buf[3], buf[4]]) as usize;
                    if msg_len < 4 || buf.len() < 1 + msg_len {
                        break;
                    }
                    if msg_type == b'Q' || msg_type == b'E' {
                        count_c.fetch_add(1, Ordering::SeqCst);
                    }
                    buf.drain(..1 + msg_len);
                }
            }
        };
        let u2c = async move {
            let _ = tokio::io::copy(&mut ur, &mut cw).await;
        };
        let _ = tokio::join!(c2u, u2c);
    });
    (port, count, TaskGuard(handle))
}

mod api {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn visible_story_found() {
        run_with_timeout("api::visible_story_found", async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let author = UserId::new();
            let story_id = StoryId::new();
            let ch1_id = ChapterId::new();
            let ch2_id = ChapterId::new();
            let t1 = ts(1_700_000_000);
            let t2 = ts(1_700_003_600);
            let doc1 = sample_doc("Chương một đầy kịch tính trên con đường tu tiên.");
            let doc2 = sample_doc("Chương hai mở ra bí cảnh cổ xưa.");

            insert_author(&mut conn, author, "Vô Cực Tác Giả").await;
            insert_story(
                &mut conn,
                story_id,
                "kiem-ton-vo-cuc",
                author,
                "Kiếm Tôn Vô Cực",
                "Một hành trình tu tiên không hồi kết.",
                "approved",
                "completed",
                2,
                123_456,
                Some(t2),
                None,
            )
            .await;
            insert_chapter(
                &mut conn,
                ch2_id,
                story_id,
                Some(2),
                "Chương 2: Bí cảnh",
                "published",
                Some(t2),
                321,
                author,
                &doc2,
            )
            .await;
            insert_chapter(
                &mut conn,
                ch1_id,
                story_id,
                Some(1),
                "Chương 1: Khởi đầu",
                "published",
                Some(t1),
                123,
                author,
                &doc1,
            )
            .await;

            // Case-insensitive slug match (citext).
            let story = public_story_by_slug(&mut conn, "KIEM-TON-VO-CUC")
                .await
                .expect("query succeeds")
                .expect("visible story returned");
            assert_eq!(story.id, story_id);
            assert_eq!(story.slug, "kiem-ton-vo-cuc");
            assert_eq!(story.title, "Kiếm Tôn Vô Cực");
            assert_eq!(story.synopsis, "Một hành trình tu tiên không hồi kết.");
            assert_eq!(story.author.user_id, author);
            assert_eq!(story.author.pen_name, "Vô Cực Tác Giả");
            assert_eq!(story.progress, StoryProgress::Completed);
            assert_eq!(story.published_chapter_count, 2);
            assert_eq!(story.word_count, 123_456);
            assert_eq!(story.last_chapter_at, t2);
            assert_eq!(story.chapters.len(), 2);
            assert_eq!(story.chapters[0].number, 1);
            assert_eq!(story.chapters[0].title, "Chương 1: Khởi đầu");
            assert_eq!(story.chapters[0].published_at, t1);
            assert_eq!(story.chapters[1].number, 2);
            assert_eq!(story.chapters[1].title, "Chương 2: Bí cảnh");
            assert_eq!(story.chapters[1].published_at, t2);

            let ch = public_chapter(&mut conn, story_id, 1)
                .await
                .expect("chapter query succeeds")
                .expect("published chapter returned");
            assert_eq!(ch.id, ch1_id);
            assert_eq!(ch.story_id, story_id);
            assert_eq!(ch.story_slug, "kiem-ton-vo-cuc");
            assert_eq!(ch.story_title, "Kiếm Tôn Vô Cực");
            assert_eq!(ch.number, 1);
            assert_eq!(ch.title, "Chương 1: Khởi đầu");
            assert_eq!(ch.published_at, t1);
            assert_eq!(ch.word_count, 123);
            assert_eq!(ch.content, doc1);
            assert_eq!(ch.prev, None);
            assert_eq!(ch.next, Some(2));
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn hidden_story_none() {
        run_with_timeout("api::hidden_story_none", async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let author = UserId::new();
            insert_author(&mut conn, author, "Tác Giả Ẩn").await;
            let now = ts(1_700_010_000);
            let doc = sample_doc("Nội dung không được hiển thị.");

            for (slug, state, deleted_at) in [
                ("story-hidden", "hidden", None),
                ("story-rejected", "rejected", None),
                ("story-deleted-state", "deleted", None),
                ("story-soft-deleted", "approved", Some(now)),
            ] {
                let sid = StoryId::new();
                insert_story(
                    &mut conn,
                    sid,
                    slug,
                    author,
                    slug,
                    "synopsis",
                    state,
                    "ongoing",
                    1,
                    100,
                    Some(now),
                    deleted_at,
                )
                .await;
                insert_chapter(
                    &mut conn,
                    ChapterId::new(),
                    sid,
                    Some(1),
                    "Ch 1",
                    "published",
                    Some(now),
                    100,
                    author,
                    &doc,
                )
                .await;

                assert_eq!(
                    public_story_by_slug(&mut conn, slug).await.unwrap(),
                    None,
                    "{slug} must not be returned by public_story_by_slug"
                );
                assert_eq!(
                    public_chapter(&mut conn, sid, 1).await.unwrap(),
                    None,
                    "{slug} chapter must not be returned by public_chapter"
                );
            }
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn pending_story_none() {
        run_with_timeout("api::pending_story_none", async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let author = UserId::new();
            insert_author(&mut conn, author, "Tác Giả Chờ").await;
            let now = ts(1_700_020_000);
            let doc = sample_doc("Nội dung đang chờ duyệt.");

            for (slug, state) in [
                ("story-draft", "draft"),
                ("story-pending", "pending_review"),
            ] {
                let sid = StoryId::new();
                insert_story(
                    &mut conn,
                    sid,
                    slug,
                    author,
                    slug,
                    "synopsis",
                    state,
                    "hiatus",
                    1,
                    100,
                    Some(now),
                    None,
                )
                .await;
                insert_chapter(
                    &mut conn,
                    ChapterId::new(),
                    sid,
                    Some(1),
                    "Ch 1",
                    "published",
                    Some(now),
                    100,
                    author,
                    &doc,
                )
                .await;

                assert_eq!(
                    public_story_by_slug(&mut conn, slug).await.unwrap(),
                    None,
                    "{slug} must return None"
                );
                assert_eq!(
                    public_chapter(&mut conn, sid, 1).await.unwrap(),
                    None,
                    "{slug} chapter must return None"
                );
            }
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn story_without_chapters_none() {
        run_with_timeout("api::story_without_chapters_none", async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let author = UserId::new();
            let sid = StoryId::new();
            let now = ts(1_700_030_000);
            insert_author(&mut conn, author, "Tác Giả Trống").await;
            insert_story(
                &mut conn,
                sid,
                "story-empty",
                author,
                "Truyện Chưa Có Chương",
                "synopsis",
                "approved",
                "ongoing",
                0,
                0,
                None,
                None,
            )
            .await;
            insert_chapter(
                &mut conn,
                ChapterId::new(),
                sid,
                None,
                "Bản nháp chưa đăng",
                "draft",
                None,
                50,
                author,
                &sample_doc("Bản nháp."),
            )
            .await;
            insert_chapter(
                &mut conn,
                ChapterId::new(),
                sid,
                Some(1),
                "Chương 1 nhưng count = 0",
                "published",
                Some(now),
                50,
                author,
                &sample_doc("Chưa có bộ đếm."),
            )
            .await;

            assert_eq!(
                public_story_by_slug(&mut conn, "story-empty")
                    .await
                    .unwrap(),
                None
            );
            assert_eq!(public_chapter(&mut conn, sid, 1).await.unwrap(), None);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn draft_chapter_none() {
        run_with_timeout("api::draft_chapter_none", async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let author = UserId::new();
            let sid = StoryId::new();
            let now = ts(1_700_040_000);
            let old_doc = sample_doc("Phiên bản cũ không được trả.");
            let current_doc = sample_doc("Phiên bản hiện tại mới nhất.");
            insert_author(&mut conn, author, "Tác Giả Nháp").await;
            insert_story(
                &mut conn,
                sid,
                "draft-ch-story",
                author,
                "Truyện Nháp",
                "synopsis",
                "approved",
                "ongoing",
                1,
                100,
                Some(now),
                None,
            )
            .await;

            // Chapter 1: published with two revisions; current_revision_id points to rev 2.
            let ch1_id = ChapterId::new();
            insert_chapter(
                &mut conn,
                ch1_id,
                sid,
                Some(1),
                "Chương 1",
                "published",
                Some(now),
                100,
                author,
                &old_doc,
            )
            .await;
            let rev2 = insert_extra_revision(&mut conn, ch1_id, 2, &current_doc, 100, author).await;
            sqlx::query("update catalog.chapters set current_revision_id = $1 where id = $2")
                .bind(rev2)
                .bind(ch1_id)
                .execute(&mut *conn)
                .await
                .unwrap();

            // Unpublished states.
            for (num, state) in [
                (2, "draft"),
                (3, "scheduled"),
                (4, "hidden"),
                (5, "deleted"),
            ] {
                insert_chapter(
                    &mut conn,
                    ChapterId::new(),
                    sid,
                    Some(num),
                    &format!("Ch {num} {state}"),
                    state,
                    (state == "scheduled").then_some(now),
                    50,
                    author,
                    &old_doc,
                )
                .await;
                assert_eq!(
                    public_chapter(&mut conn, sid, num as u32).await.unwrap(),
                    None,
                    "chapter state {state} must return None"
                );
            }
            assert_eq!(public_chapter(&mut conn, sid, 99).await.unwrap(), None);

            let ch1 = public_chapter(&mut conn, sid, 1)
                .await
                .unwrap()
                .expect("published ch 1 found");
            assert_eq!(ch1.content, current_doc);

            let story = public_story_by_slug(&mut conn, "draft-ch-story")
                .await
                .unwrap()
                .expect("story found");
            assert_eq!(story.chapters.len(), 1);
            assert_eq!(story.chapters[0].number, 1);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn prev_next_skip_unpublished() {
        run_with_timeout("api::prev_next_skip_unpublished", async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let author = UserId::new();
            let sid = StoryId::new();
            let now = ts(1_700_050_000);
            let doc = sample_doc("Nội dung chương.");
            insert_author(&mut conn, author, "Tác Giả Nav").await;
            insert_story(
                &mut conn,
                sid,
                "nav-story",
                author,
                "Truyện Nav",
                "synopsis",
                "approved",
                "ongoing",
                3,
                300,
                Some(now),
                None,
            )
            .await;

            for (num, state) in [
                (1, "published"),
                (2, "draft"),
                (3, "published"),
                (4, "hidden"),
                (5, "scheduled"),
                (6, "deleted"),
                (7, "published"),
            ] {
                insert_chapter(
                    &mut conn,
                    ChapterId::new(),
                    sid,
                    Some(num),
                    &format!("Ch {num}"),
                    state,
                    Some(now),
                    100,
                    author,
                    &doc,
                )
                .await;
            }

            let c1 = public_chapter(&mut conn, sid, 1).await.unwrap().unwrap();
            assert_eq!((c1.prev, c1.next), (None, Some(3)));
            let c3 = public_chapter(&mut conn, sid, 3).await.unwrap().unwrap();
            assert_eq!((c3.prev, c3.next), (Some(1), Some(7)));
            let c7 = public_chapter(&mut conn, sid, 7).await.unwrap().unwrap();
            assert_eq!((c7.prev, c7.next), (Some(3), None));

            // Single published chapter has no prev or next.
            let solo = StoryId::new();
            insert_story(
                &mut conn,
                solo,
                "solo-story",
                author,
                "Solo",
                "synopsis",
                "approved",
                "ongoing",
                1,
                100,
                Some(now),
                None,
            )
            .await;
            insert_chapter(
                &mut conn,
                ChapterId::new(),
                solo,
                Some(10),
                "Solo 10",
                "published",
                Some(now),
                100,
                author,
                &doc,
            )
            .await;
            let cs = public_chapter(&mut conn, solo, 10).await.unwrap().unwrap();
            assert_eq!((cs.prev, cs.next), (None, None));
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn chapter_list_capped_200() {
        run_with_timeout("api::chapter_list_capped_200", async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let author = UserId::new();
            let sid = StoryId::new();
            let now = ts(1_700_060_000);
            insert_author(&mut conn, author, "Tác Giả Dài").await;
            insert_story(
                &mut conn,
                sid,
                "long-story",
                author,
                "Truyện Dài",
                "synopsis",
                "approved",
                "ongoing",
                205,
                20_500,
                Some(now),
                None,
            )
            .await;

            // Insert in reverse order to ensure ORDER BY number ASC is enforced.
            sqlx::query(
                "insert into catalog.chapters ( \
                    id, story_id, number, draft_order, title, state, published_at, word_count \
                ) select \
                    gen_random_uuid(), $1, n, n, 'Chương ' || n, \
                    'published'::catalog.chapter_state, $2, 100 \
                from generate_series(205, 1, -1) as n",
            )
            .bind(sid)
            .bind(now.as_offset())
            .execute(&mut *conn)
            .await
            .expect("bulk insert chapters");

            let story = public_story_by_slug(&mut conn, "long-story")
                .await
                .unwrap()
                .expect("story found");
            assert_eq!(story.published_chapter_count, 205);
            assert_eq!(story.chapters.len(), 200);
            let numbers: Vec<u32> = story.chapters.iter().map(|c| c.number).collect();
            let expected: Vec<u32> = (1..=200).collect();
            assert_eq!(numbers, expected);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn refs_batch_and_visibility() {
        run_with_timeout("api::refs_batch_and_visibility", async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let author = UserId::new();
            let now = ts(1_700_070_000);
            let doc = sample_doc("Nội dung ref.");
            insert_author(&mut conn, author, "Tác Giả Ref").await;

            // Empty input returns empty without error.
            assert!(story_refs(&mut conn, &[]).await.unwrap().is_empty());
            assert!(chapter_refs(&mut conn, &[]).await.unwrap().is_empty());

            let s_vis = StoryId::new();
            let s_hidden = StoryId::new();
            let s_pending = StoryId::new();
            let s_deleted = StoryId::new();
            let s_empty = StoryId::new();
            let s_missing = StoryId::new();

            insert_story(
                &mut conn,
                s_vis,
                "ref-vis",
                author,
                "Visible",
                "",
                "approved",
                "ongoing",
                1,
                100,
                Some(now),
                None,
            )
            .await;
            insert_story(
                &mut conn,
                s_hidden,
                "ref-hidden",
                author,
                "Hidden",
                "",
                "hidden",
                "ongoing",
                1,
                100,
                Some(now),
                None,
            )
            .await;
            insert_story(
                &mut conn,
                s_pending,
                "ref-pending",
                author,
                "Pending",
                "",
                "pending_review",
                "ongoing",
                1,
                100,
                Some(now),
                None,
            )
            .await;
            insert_story(
                &mut conn,
                s_deleted,
                "ref-deleted",
                author,
                "Deleted",
                "",
                "approved",
                "ongoing",
                1,
                100,
                Some(now),
                Some(now),
            )
            .await;
            insert_story(
                &mut conn,
                s_empty,
                "ref-empty",
                author,
                "Empty",
                "",
                "approved",
                "ongoing",
                0,
                0,
                None,
                None,
            )
            .await;

            let srefs = story_refs(
                &mut conn,
                &[s_vis, s_hidden, s_pending, s_deleted, s_empty, s_missing],
            )
            .await
            .unwrap();
            assert_eq!(srefs.len(), 5);
            let find_s = |id: StoryId| srefs.iter().find(|r| r.id == id).unwrap();
            assert_eq!(find_s(s_vis).slug, "ref-vis");
            assert_eq!(find_s(s_vis).title, "Visible");
            assert_eq!(find_s(s_vis).author_id, author);
            assert!(find_s(s_vis).visible);
            assert!(!find_s(s_hidden).visible);
            assert!(!find_s(s_pending).visible);
            assert!(!find_s(s_deleted).visible);
            assert!(!find_s(s_empty).visible);
            assert!(srefs.iter().all(|r| r.id != s_missing));

            let c_vis = ChapterId::new();
            let c_draft = ChapterId::new();
            let c_hidden = ChapterId::new();
            let c_in_hidden_story = ChapterId::new();
            let c_in_deleted_story = ChapterId::new();
            let c_missing = ChapterId::new();
            insert_chapter(
                &mut conn,
                c_vis,
                s_vis,
                Some(1),
                "Published",
                "published",
                Some(now),
                100,
                author,
                &doc,
            )
            .await;
            insert_chapter(
                &mut conn, c_draft, s_vis, None, "Draft", "draft", None, 100, author, &doc,
            )
            .await;
            insert_chapter(
                &mut conn,
                c_hidden,
                s_vis,
                Some(2),
                "Hidden",
                "hidden",
                Some(now),
                100,
                author,
                &doc,
            )
            .await;
            insert_chapter(
                &mut conn,
                c_in_hidden_story,
                s_hidden,
                Some(1),
                "InHiddenStory",
                "published",
                Some(now),
                100,
                author,
                &doc,
            )
            .await;
            insert_chapter(
                &mut conn,
                c_in_deleted_story,
                s_deleted,
                Some(1),
                "InDeletedStory",
                "published",
                Some(now),
                100,
                author,
                &doc,
            )
            .await;

            let crefs = chapter_refs(
                &mut conn,
                &[
                    c_vis,
                    c_draft,
                    c_hidden,
                    c_in_hidden_story,
                    c_in_deleted_story,
                    c_missing,
                ],
            )
            .await
            .unwrap();
            assert_eq!(crefs.len(), 5);
            let find_c = |id: ChapterId| crefs.iter().find(|r| r.id == id).unwrap();
            assert_eq!(find_c(c_vis).story_id, s_vis);
            assert_eq!(find_c(c_vis).number, Some(1));
            assert!(find_c(c_vis).visible);
            assert_eq!(find_c(c_draft).number, None);
            assert!(!find_c(c_draft).visible);
            assert_eq!(find_c(c_hidden).number, Some(2));
            assert!(!find_c(c_hidden).visible);
            assert!(!find_c(c_in_hidden_story).visible);
            assert!(!find_c(c_in_deleted_story).visible);
            assert!(crefs.iter().all(|r| r.id != c_missing));
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn refs_reject_over_500() {
        run_with_timeout("api::refs_reject_over_500", async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();

            let s500: Vec<StoryId> = (0..500).map(|_| StoryId::new()).collect();
            assert!(story_refs(&mut conn, &s500).await.unwrap().is_empty());

            let s501: Vec<StoryId> = (0..501).map(|_| StoryId::new()).collect();
            let serr = story_refs(&mut conn, &s501)
                .await
                .expect_err("501 story ids must be rejected");
            assert_eq!(serr.status, 422);
            assert!(
                serr.fields.as_ref().is_some_and(|f| f.contains_key("ids")),
                "expected 'ids' field in error: {serr:?}"
            );

            let c500: Vec<ChapterId> = (0..500).map(|_| ChapterId::new()).collect();
            assert!(chapter_refs(&mut conn, &c500).await.unwrap().is_empty());

            let c501: Vec<ChapterId> = (0..501).map(|_| ChapterId::new()).collect();
            let cerr = chapter_refs(&mut conn, &c501)
                .await
                .expect_err("501 chapter ids must be rejected");
            assert_eq!(cerr.status, 422);
            assert!(
                cerr.fields.as_ref().is_some_and(|f| f.contains_key("ids")),
                "expected 'ids' field in error: {cerr:?}"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn query_counts() {
        run_with_timeout("api::query_counts", async {
            let t = TestDb::new().await;
            let mut setup = t.db.pool().acquire().await.unwrap();
            let author = UserId::new();
            let sid = StoryId::new();
            let c1 = ChapterId::new();
            let c2 = ChapterId::new();
            let now = ts(1_700_080_000);
            let doc = sample_doc("Nội dung đếm query.");
            insert_author(&mut setup, author, "Tác Giả Query").await;
            insert_story(
                &mut setup,
                sid,
                "query-count-story",
                author,
                "Query Count",
                "synopsis",
                "approved",
                "ongoing",
                2,
                200,
                Some(now),
                None,
            )
            .await;
            insert_chapter(
                &mut setup,
                c1,
                sid,
                Some(1),
                "Ch 1",
                "published",
                Some(now),
                100,
                author,
                &doc,
            )
            .await;
            insert_chapter(
                &mut setup,
                c2,
                sid,
                Some(2),
                "Ch 2",
                "published",
                Some(now),
                100,
                author,
                &doc,
            )
            .await;
            drop(setup);

            let parsed = Url::parse(&admin_url()).expect("valid admin URL");
            let host = parsed.host_str().expect("pg host");
            let pg_port = parsed.port().unwrap_or(5432);
            let upstream = format!("{host}:{pg_port}");
            let (proxy_port, counter, _proxy_guard) = spawn_pg_query_counter(upstream).await;

            let opts = connect_opts(t.name()).host("127.0.0.1").port(proxy_port);
            let mut conn = PgConnection::connect_with(&opts)
                .await
                .expect("connect through counting proxy");

            // Warm up sqlx's per-connection pg_type/enum OID caches before counting queries.
            let _ = public_story_by_slug(&mut conn, "query-count-story")
                .await
                .unwrap();
            let _ = public_chapter(&mut conn, sid, 1).await.unwrap();
            let _ = story_refs(&mut conn, &[sid]).await.unwrap();
            let _ = chapter_refs(&mut conn, &[c1]).await.unwrap();

            counter.store(0, Ordering::SeqCst);
            assert!(
                public_story_by_slug(&mut conn, "query-count-story")
                    .await
                    .unwrap()
                    .is_some()
            );
            let q_story = counter.load(Ordering::SeqCst);
            assert!(
                (1..=2).contains(&q_story),
                "public_story_by_slug must execute <= 2 queries, got {q_story}"
            );

            counter.store(0, Ordering::SeqCst);
            assert!(
                public_story_by_slug(&mut conn, "missing-slug")
                    .await
                    .unwrap()
                    .is_none()
            );
            let q_story_miss = counter.load(Ordering::SeqCst);
            assert!(
                (1..=2).contains(&q_story_miss),
                "public_story_by_slug (miss) must execute <= 2 queries, got {q_story_miss}"
            );

            counter.store(0, Ordering::SeqCst);
            assert!(public_chapter(&mut conn, sid, 1).await.unwrap().is_some());
            let q_ch = counter.load(Ordering::SeqCst);
            assert_eq!(q_ch, 1, "public_chapter must execute 1 query, got {q_ch}");

            counter.store(0, Ordering::SeqCst);
            assert!(public_chapter(&mut conn, sid, 99).await.unwrap().is_none());
            let q_ch_miss = counter.load(Ordering::SeqCst);
            assert_eq!(
                q_ch_miss, 1,
                "public_chapter (miss) must execute 1 query, got {q_ch_miss}"
            );

            counter.store(0, Ordering::SeqCst);
            assert_eq!(
                story_refs(&mut conn, &[sid, StoryId::new()])
                    .await
                    .unwrap()
                    .len(),
                1
            );
            let q_srefs = counter.load(Ordering::SeqCst);
            assert_eq!(q_srefs, 1, "story_refs must execute 1 query, got {q_srefs}");

            counter.store(0, Ordering::SeqCst);
            assert_eq!(
                chapter_refs(&mut conn, &[c1, c2, ChapterId::new()])
                    .await
                    .unwrap()
                    .len(),
                2
            );
            let q_crefs = counter.load(Ordering::SeqCst);
            assert_eq!(
                q_crefs, 1,
                "chapter_refs must execute 1 query, got {q_crefs}"
            );
        })
        .await;
    }

    #[test]
    fn public_paths_format() {
        assert_eq!(
            public_paths("kiem-ton", None),
            vec!["/truyen/kiem-ton".to_owned()]
        );
        assert_eq!(
            public_paths("kiem-ton", Some(5)),
            vec![
                "/truyen/kiem-ton".to_owned(),
                "/truyen/kiem-ton/chuong-5".to_owned(),
            ]
        );
        assert_eq!(
            public_paths("truyen-dai", Some(123)),
            vec![
                "/truyen/truyen-dai".to_owned(),
                "/truyen/truyen-dai/chuong-123".to_owned(),
            ]
        );
    }

    #[test]
    fn module_definition() {
        const CATALOG_MOD: ModuleDef = catalog::module();
        assert_eq!(CATALOG_MOD.name, "catalog");
        // M0-18 adds catalog.revalidate_pages job and subscription; do not assert empty.
        assert!(CATALOG_MOD.schedules.is_empty());
        for code in ["catalog.story_not_found", "catalog.chapter_not_found"] {
            assert!(
                CATALOG_MOD.error_codes.contains(&code),
                "missing catalog error code {code}: {:?}",
                CATALOG_MOD.error_codes
            );
        }
        let reg = Registry::build(&[CATALOG_MOD]).expect("catalog module registers cleanly");
        let reg_codes = reg.error_codes();
        for code in ["catalog.story_not_found", "catalog.chapter_not_found"] {
            assert!(
                reg_codes.contains(&code),
                "registry missing catalog error code {code}: {reg_codes:?}"
            );
        }
    }
}

mod migration {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn up_on_empty_db() {
        run_with_timeout("migration::up_on_empty_db", async {
            let admin = admin_url();
            let nanos = Timestamp::now().as_offset().unix_timestamp_nanos() % 1_000_000;
            let db_name = format!("vocuc_cat_empty_{}_{nanos}", std::process::id());
            let mut conn = PgConnection::connect(&admin).await.unwrap();
            sqlx::query(&format!("create database {db_name}"))
                .execute(&mut conn)
                .await
                .unwrap();
            conn.close().await.unwrap();
            let _guard = TempDbGuard {
                name: db_name.clone(),
                admin: admin.clone(),
            };
            let db_url = url_with_db(&admin, &db_name);

            let first = migrate(&db_url).await.expect("migrate empty db");
            assert!(
                first.applied.contains(&3),
                "expected migration 3 applied, got {:?}",
                first.applied
            );
            let second = migrate(&db_url).await.expect("migrate idempotent");
            assert!(second.applied.is_empty(), "second migrate must be no-op");

            let mut check = PgConnection::connect(&db_url).await.unwrap();
            let tables: Vec<String> = sqlx::query_scalar(
                "select table_name from information_schema.tables \
                 where table_schema = 'catalog' order by table_name",
            )
            .fetch_all(&mut check)
            .await
            .unwrap();
            // Exactly the tables of M0; from migration 0015 on, exactly those of CN-02.
            let mut expected = vec![
                "author_profiles",
                "chapter_revisions",
                "chapters",
                "stories",
            ];
            if first.applied.contains(&15) {
                expected.extend([
                    "chapter_drafts",
                    "genres",
                    "story_counters",
                    "story_genres",
                    "story_milestones",
                    "story_search",
                    "story_slug_history",
                    "story_tags",
                    "tags",
                ]);
                expected.sort_unstable();
            }
            assert_eq!(tables, expected);

            // author_profiles.user_id must not have a FK to identity yet.
            let author_fks: i64 = sqlx::query_scalar(
                "select count(*) from pg_constraint c \
                 join pg_class t on t.oid = c.conrelid \
                 join pg_namespace n on n.oid = t.relnamespace \
                 where n.nspname = 'catalog' and t.relname = 'author_profiles' \
                   and c.contype = 'f'",
            )
            .fetch_one(&mut check)
            .await
            .unwrap();
            assert_eq!(author_fks, 0, "author_profiles must have no FK in M0-26");
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn indexes_exist() {
        run_with_timeout("migration::indexes_exist", async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();

            let defs_for = |table: &str| {
                let pool = t.db.pool().clone();
                let table = table.to_owned();
                async move {
                    sqlx::query_scalar::<_, String>(
                        "select pg_get_indexdef(i.indexrelid) \
                         from pg_index i \
                         join pg_class t on t.oid = i.indrelid \
                         join pg_namespace n on n.oid = t.relnamespace \
                         where n.nspname = 'catalog' and t.relname = $1",
                    )
                    .bind(table)
                    .fetch_all(&pool)
                    .await
                    .unwrap()
                    .into_iter()
                    .map(|s| s.to_lowercase())
                    .collect::<Vec<_>>()
                }
            };

            let story_idx = defs_for("stories").await;
            assert!(
                story_idx
                    .iter()
                    .any(|d| d.contains("unique") && d.contains("(slug)")),
                "missing unique index on stories(slug): {story_idx:?}"
            );
            assert!(
                story_idx
                    .iter()
                    .any(|d| d.contains("(author_id)") && !d.contains("where")),
                "missing index on stories(author_id): {story_idx:?}"
            );
            assert!(
                story_idx.iter().any(|d| {
                    d.contains("last_chapter_at desc")
                        && d.contains("where")
                        && d.contains("approved")
                        && d.contains("published_chapter_count > 0")
                        && d.contains("deleted_at is null")
                }),
                "missing partial visible index on stories(last_chapter_at desc): {story_idx:?}"
            );

            let chapter_idx = defs_for("chapters").await;
            assert!(
                chapter_idx
                    .iter()
                    .any(|d| d.contains("unique") && d.contains("(story_id, number)")),
                "missing unique index on chapters(story_id, number): {chapter_idx:?}"
            );
            assert!(
                chapter_idx.iter().any(|d| {
                    d.contains("(story_id, number)")
                        && d.contains("include (title, published_at, word_count)")
                        && d.contains("where")
                        && d.contains("published")
                }),
                "missing partial TOC INCLUDE index on chapters: {chapter_idx:?}"
            );
            assert!(
                chapter_idx.iter().any(|d| {
                    d.contains("(scheduled_at)") && d.contains("where") && d.contains("scheduled")
                }),
                "missing partial scheduled index on chapters(scheduled_at): {chapter_idx:?}"
            );

            let rev_idx = defs_for("chapter_revisions").await;
            assert!(
                rev_idx
                    .iter()
                    .any(|d| d.contains("unique") && d.contains("(chapter_id, revision_no)")),
                "missing unique index on chapter_revisions(chapter_id, revision_no): {rev_idx:?}"
            );

            let author_idx = defs_for("author_profiles").await;
            assert!(
                author_idx
                    .iter()
                    .any(|d| d.contains("unique") && d.contains("(pen_name)")),
                "missing unique index on author_profiles(pen_name): {author_idx:?}"
            );

            // Functional checks: citext uniqueness and multiple NULL chapter numbers.
            let a1 = UserId::new();
            let a2 = UserId::new();
            insert_author(&mut conn, a1, "PenName").await;
            let dup_pen = sqlx::query(
                "insert into catalog.author_profiles (user_id, pen_name) values ($1, $2)",
            )
            .bind(a2)
            .bind("penname")
            .execute(&mut *conn)
            .await;
            assert!(dup_pen.is_err(), "pen_name must be case-insensitive unique");

            let sid = StoryId::new();
            insert_story(
                &mut conn, sid, "Slug-One", a1, "Title", "", "draft", "ongoing", 0, 0, None, None,
            )
            .await;
            let dup_slug = sqlx::query(
                "insert into catalog.stories (id, slug, author_id, title) values ($1, $2, $3, $4)",
            )
            .bind(StoryId::new())
            .bind("slug-one")
            .bind(a1)
            .bind("Other")
            .execute(&mut *conn)
            .await;
            assert!(dup_slug.is_err(), "slug must be case-insensitive unique");

            let doc = sample_doc("Draft.");
            insert_chapter(
                &mut conn,
                ChapterId::new(),
                sid,
                None,
                "Draft 1",
                "draft",
                None,
                1,
                a1,
                &doc,
            )
            .await;
            insert_chapter(
                &mut conn,
                ChapterId::new(),
                sid,
                None,
                "Draft 2",
                "draft",
                None,
                1,
                a1,
                &doc,
            )
            .await;
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn content_uses_lz4() {
        run_with_timeout("migration::content_uses_lz4", async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let comp: Option<String> = sqlx::query_scalar(
                "select a.attcompression::text \
                 from pg_attribute a \
                 join pg_class c on c.oid = a.attrelid \
                 join pg_namespace n on n.oid = c.relnamespace \
                 where n.nspname = 'catalog' \
                   and c.relname = 'chapter_revisions' \
                   and a.attname = 'content' \
                   and not a.attisdropped",
            )
            .fetch_optional(&mut *conn)
            .await
            .unwrap();
            assert_eq!(
                comp.as_deref(),
                Some("l"),
                "chapter_revisions.content must use COMPRESSION lz4 (attcompression = 'l')"
            );
        })
        .await;
    }
}

mod toc {
    use super::*;

    fn contains_node_type(node: &Value, target: &str) -> bool {
        if node.get("Node Type").and_then(Value::as_str) == Some(target) {
            return true;
        }
        node.get("Plans")
            .and_then(Value::as_array)
            .is_some_and(|plans| plans.iter().any(|p| contains_node_type(p, target)))
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn index_only_scan() {
        run_with_timeout("toc::index_only_scan", async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let author = UserId::new();
            let now = ts(1_700_090_000);
            insert_author(&mut conn, author, "Tác Giả TOC").await;

            // Seed 25 stories x 200 published chapters (5,000 rows) + 25 draft chapters.
            let mut target_story = StoryId::new();
            for i in 0..25_i32 {
                let sid = StoryId::new();
                if i == 0 {
                    target_story = sid;
                }
                insert_story(
                    &mut conn,
                    sid,
                    &format!("toc-story-{i}"),
                    author,
                    &format!("TOC Story {i}"),
                    "synopsis",
                    "approved",
                    "ongoing",
                    200,
                    20_000,
                    Some(now),
                    None,
                )
                .await;
                sqlx::query(
                    "insert into catalog.chapters ( \
                        id, story_id, number, draft_order, title, state, published_at, word_count \
                    ) select \
                        gen_random_uuid(), $1, n, n, 'Chương ' || n, \
                        'published'::catalog.chapter_state, $2, 100 \
                    from generate_series(1, 200) as n",
                )
                .bind(sid)
                .bind(now.as_offset())
                .execute(&mut *conn)
                .await
                .unwrap();
                sqlx::query(
                    "insert into catalog.chapters ( \
                        id, story_id, number, draft_order, title, state, word_count \
                    ) values (gen_random_uuid(), $1, null, 201, 'Draft', \
                        'draft'::catalog.chapter_state, 50)",
                )
                .bind(sid)
                .execute(&mut *conn)
                .await
                .unwrap();
            }

            // Update statistics and visibility map so PostgreSQL can pick Index Only Scan.
            sqlx::query("vacuum analyze catalog.chapters")
                .execute(&mut *conn)
                .await
                .expect("vacuum analyze catalog.chapters");

            let explain: Value = sqlx::query_scalar(
                "explain (format json) \
                 select number, title, published_at, word_count \
                 from catalog.chapters \
                 where story_id = $1 and state = 'published' \
                 order by number asc \
                 limit 200",
            )
            .bind(target_story)
            .fetch_one(&mut *conn)
            .await
            .expect("explain TOC query");

            let root = explain
                .as_array()
                .and_then(|a| a.first())
                .and_then(|v| v.get("Plan"))
                .expect("EXPLAIN JSON Plan");
            assert!(
                contains_node_type(root, "Index Only Scan"),
                "expected Index Only Scan for TOC query, got plan: {explain}"
            );
        })
        .await;
    }
}

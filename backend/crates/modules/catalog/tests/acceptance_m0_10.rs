//! Acceptance tests for M0-10 (`catalog`: `publish_new_chapter`, `ChapterPublishedV1`).
//!
//! Written by a test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-10/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
//! Integration tests never skip: a missing variable fails the test.
#![allow(clippy::pedantic)]

use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use catalog::api::events::ChapterPublishedV1;
use catalog::api::{public_chapter, publish_new_chapter};
use kernel::{
    Actor, Block, BlockDocument, BlockType, Capability, CapabilitySet, ChapterId, Ctx, Event,
    ParagraphId, RequestId, RevisionId, RoleKey, StoryId, Timestamp, UserId,
};
use platform::jobs::{JobContext, JobError, JobHandlerDef};
use platform::testing::TestDb;
use platform::{Config, Db, ModuleDef, Registry, SubscriptionDef, with_tx};
use serde_json::{Value, json};
use sqlx::PgConnection;
use time::OffsetDateTime;
use tokio::sync::Barrier;
use url::Url;
use uuid::Uuid;

const TEST_TIMEOUT: Duration = Duration::from_secs(30);

fn repo_root() -> PathBuf {
    std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        PathBuf::from,
    )
}

fn admin_url() -> String {
    std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL must be set")
}

fn url_with_db(base: &str, db_name: &str) -> String {
    let mut u = Url::parse(base).expect("valid postgres URL");
    u.set_path(&format!("/{db_name}"));
    u.to_string()
}

fn ts(unix_secs: i64) -> Timestamp {
    Timestamp::from_offset(OffsetDateTime::from_unix_timestamp(unix_secs).expect("valid ts"))
}

fn system_ctx(user_id: UserId, now: Timestamp) -> Ctx {
    let caps: CapabilitySet = Capability::ALL.iter().copied().collect();
    Ctx {
        actor: Actor::User {
            id: user_id,
            roles: vec![RoleKey("system".to_owned())],
            capabilities: caps,
            verified: true,
            mfa_at: Some(now),
            is_owner: true,
        },
        request_id: RequestId(format!("req-{}", Uuid::now_v7())),
        now,
    }
}

fn valid_doc(text: &str) -> BlockDocument {
    let mut n = 0_u32;
    let doc = BlockDocument::from_plain_text(text, || {
        n += 1;
        ParagraphId::new(format!("p{n}"))
    });
    doc.validate().expect("valid test doc");
    doc
}

fn dummy_handler(
    _ctx: JobContext,
    _payload: Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async { Ok(()) })
}

const SUB_JOBS: &[JobHandlerDef] = &[JobHandlerDef {
    kind: "test.chapter_sub",
    handler: dummy_handler,
    timeout: Duration::from_secs(5),
}];

const SUBS: &[SubscriptionDef] = &[SubscriptionDef {
    event_kind: "catalog.chapter_published.v1",
    handler_kind: "test.chapter_sub",
}];

fn registry_empty() -> Registry {
    Registry::build(&[]).expect("empty registry")
}

fn registry_with_subscriber() -> Registry {
    let module = ModuleDef {
        name: "test_sub",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: SUB_JOBS,
        subscriptions: SUBS,
        schedules: &[],
        error_codes: &[],
    };
    Registry::build(&[module]).expect("subscriber registry")
}

async fn run_with_timeout<F>(name: &str, fut: F)
where
    F: Future<Output = ()>,
{
    tokio::time::timeout(TEST_TIMEOUT, fut)
        .await
        .unwrap_or_else(|_| panic!("{name}: timed out after {TEST_TIMEOUT:?}"));
}

async fn seed_author(conn: &mut PgConnection, user_id: UserId, pen_name: &str) {
    sqlx::query("insert into catalog.author_profiles (user_id, pen_name) values ($1, $2)")
        .bind(user_id.as_uuid())
        .bind(pen_name)
        .execute(conn)
        .await
        .expect("seed author");
}

async fn seed_story(
    conn: &mut PgConnection,
    story_id: StoryId,
    slug: &str,
    author_id: UserId,
    title: &str,
    review_state: &str,
    published_chapter_count: i32,
    word_count: i64,
    last_chapter_at: Option<Timestamp>,
    deleted_at: Option<Timestamp>,
) {
    sqlx::query(
        "insert into catalog.stories \
         (id, slug, author_id, title, review_state, published_chapter_count, \
          word_count, first_published_at, last_chapter_at, deleted_at) \
         values ($1, $2, $3, $4, $5::catalog.review_state, $6, $7, $8, $8, $9)",
    )
    .bind(story_id.as_uuid())
    .bind(slug)
    .bind(author_id.as_uuid())
    .bind(title)
    .bind(review_state)
    .bind(published_chapter_count)
    .bind(word_count)
    .bind(last_chapter_at.as_ref().map(Timestamp::as_offset))
    .bind(deleted_at.as_ref().map(Timestamp::as_offset))
    .execute(conn)
    .await
    .expect("seed story");
}

async fn seed_chapter_one(
    conn: &mut PgConnection,
    story_id: StoryId,
    author_id: UserId,
    at: Timestamp,
    words: i32,
) -> ChapterId {
    let ch_id = ChapterId::new();
    let rev_id = RevisionId::new();
    let doc = valid_doc("Chương một mở đầu.");
    let content = serde_json::to_value(&doc).expect("serialize doc");
    sqlx::query(
        "insert into catalog.chapters \
         (id, story_id, number, draft_order, title, state, published_at, word_count) \
         values ($1, $2, 1, 1, 'Chương 1', 'published'::catalog.chapter_state, $3, $4)",
    )
    .bind(ch_id.as_uuid())
    .bind(story_id.as_uuid())
    .bind(at.as_offset())
    .bind(words)
    .execute(&mut *conn)
    .await
    .expect("seed chapter 1");
    sqlx::query(
        "insert into catalog.chapter_revisions \
         (id, chapter_id, revision_no, content, word_count, created_by) \
         values ($1, $2, 1, $3, $4, $5)",
    )
    .bind(rev_id.as_uuid())
    .bind(ch_id.as_uuid())
    .bind(&content)
    .bind(words)
    .bind(author_id.as_uuid())
    .execute(&mut *conn)
    .await
    .expect("seed revision 1");
    sqlx::query("update catalog.chapters set current_revision_id = $2 where id = $1")
        .bind(ch_id.as_uuid())
        .bind(rev_id.as_uuid())
        .execute(conn)
        .await
        .expect("link revision 1");
    ch_id
}

async fn story_counters(
    conn: &mut PgConnection,
    story_id: StoryId,
) -> (i32, i64, Option<OffsetDateTime>) {
    sqlx::query_as(
        "select published_chapter_count, word_count, last_chapter_at \
         from catalog.stories where id = $1",
    )
    .bind(story_id.as_uuid())
    .fetch_one(conn)
    .await
    .expect("read story counters")
}

async fn count_jobs(conn: &mut PgConnection) -> i64 {
    sqlx::query_scalar("select count(*) from platform.jobs")
        .fetch_one(conn)
        .await
        .expect("count jobs")
}

mod publish {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn creates_visible_chapter() {
        run_with_timeout("publish::creates_visible_chapter", async {
            let t = TestDb::new().await;
            let author = UserId::new();
            let story = StoryId::new();
            let t1 = ts(1_700_000_000);
            let t2 = ts(1_700_003_600);
            let t3 = ts(1_700_007_200);

            {
                let mut conn = t.db.pool().acquire().await.unwrap();
                seed_author(&mut conn, author, "Tác Giả Publish").await;
                seed_story(
                    &mut conn,
                    story,
                    "truyen-publish",
                    author,
                    "Truyện Publish",
                    "approved",
                    1,
                    100,
                    Some(t1),
                    None,
                )
                .await;
                seed_chapter_one(&mut conn, story, author, t1, 100).await;
            }

            // 1. No subscriber: succeeds and creates 0 outbox jobs.
            let doc2 = valid_doc("Đoạn một có năm chữ.\n\nĐoạn hai có bốn.");
            let expected_words2 = doc2.word_count();
            let reg_empty = Arc::new(registry_empty());
            let ctx2 = system_ctx(author, t2);
            let ch2 = with_tx(&t.db, |conn| {
                let doc = doc2.clone();
                let ctx = ctx2.clone();
                let reg = Arc::clone(&reg_empty);
                Box::pin(async move {
                    publish_new_chapter(conn, &ctx, reg.as_ref(), story, "Chương 2", doc).await
                })
            })
            .await
            .expect("publish ch2 with no subscribers");

            assert_eq!(ch2.story_id, story);
            assert_eq!(ch2.number, Some(2));
            assert!(ch2.visible);

            let mut conn = t.db.pool().acquire().await.unwrap();
            let pc2 = public_chapter(&mut conn, story, 2)
                .await
                .expect("query ch2")
                .expect("ch2 visible");
            assert_eq!(pc2.id, ch2.id);
            assert_eq!(pc2.title, "Chương 2");
            assert_eq!(pc2.content, doc2);
            assert_eq!(pc2.word_count, expected_words2);
            assert_eq!(pc2.published_at, t2);
            assert_eq!(pc2.prev, Some(1));
            assert_eq!(pc2.next, None);

            let (rev_no, rev_content, rev_words): (i32, Value, i32) = sqlx::query_as(
                "select revision_no, content, word_count from catalog.chapter_revisions \
                 where chapter_id = $1",
            )
            .bind(ch2.id.as_uuid())
            .fetch_one(&mut *conn)
            .await
            .expect("revision 1 exists");
            assert_eq!(rev_no, 1);
            assert_eq!(rev_content, serde_json::to_value(&doc2).unwrap());
            assert_eq!(rev_words, i32::try_from(expected_words2).unwrap());
            assert_eq!(count_jobs(&mut conn).await, 0);
            drop(conn);

            // 2. With one subscriber: inserts exactly 1 job with valid event envelope.
            let doc3 = valid_doc("Nội dung chương ba.");
            let reg_sub = Arc::new(registry_with_subscriber());
            let ctx3 = system_ctx(UserId::new(), t3);
            let ch3 = with_tx(&t.db, |conn| {
                let doc = doc3.clone();
                let ctx = ctx3.clone();
                let reg = Arc::clone(&reg_sub);
                Box::pin(async move {
                    publish_new_chapter(conn, &ctx, reg.as_ref(), story, "Chương 3", doc).await
                })
            })
            .await
            .expect("publish ch3 with subscriber");
            assert_eq!(ch3.number, Some(3));

            let mut conn = t.db.pool().acquire().await.unwrap();
            let jobs: Vec<(String, Value)> =
                sqlx::query_as("select kind, payload from platform.jobs")
                    .fetch_all(&mut *conn)
                    .await
                    .expect("fetch jobs");
            assert_eq!(jobs.len(), 1);
            let (kind, payload) = &jobs[0];
            assert_eq!(kind, "test.chapter_sub");
            assert_eq!(payload["event"], "catalog.chapter_published.v1");
            assert!(Uuid::parse_str(payload["eventId"].as_str().expect("eventId")).is_ok());
            assert_eq!(
                payload["occurredAt"],
                serde_json::to_value(t3).unwrap(),
                "event occurredAt must equal ctx.now"
            );
            assert_eq!(
                payload["data"],
                json!({
                    "storyId": story.as_uuid().to_string(),
                    "chapterId": ch3.id.as_uuid().to_string(),
                    "number": 3,
                    "authorId": author.as_uuid().to_string(),
                }),
                "event authorId must be the story's author"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn updates_story_counters() {
        run_with_timeout("publish::updates_story_counters", async {
            let t = TestDb::new().await;
            let author = UserId::new();
            let story = StoryId::new();
            let t1 = ts(1_700_000_000);
            let t2 = ts(1_700_001_000);
            let t3 = ts(1_700_002_000);

            {
                let mut conn = t.db.pool().acquire().await.unwrap();
                seed_author(&mut conn, author, "Tác Giả Counter").await;
                seed_story(
                    &mut conn,
                    story,
                    "truyen-counter",
                    author,
                    "Truyện Counter",
                    "approved",
                    1,
                    100,
                    Some(t1),
                    None,
                )
                .await;
                seed_chapter_one(&mut conn, story, author, t1, 100).await;
            }

            let doc2 = valid_doc("Một hai ba bốn năm sáu bảy.");
            let w2 = i64::from(doc2.word_count());
            let doc3 = valid_doc("Tám chín mười.");
            let w3 = i64::from(doc3.word_count());
            let reg = Arc::new(registry_empty());

            let ctx2 = system_ctx(author, t2);
            with_tx(&t.db, |conn| {
                let d = doc2.clone();
                let c = ctx2.clone();
                let r = Arc::clone(&reg);
                Box::pin(async move {
                    publish_new_chapter(conn, &c, r.as_ref(), story, "Ch 2", d).await
                })
            })
            .await
            .expect("publish ch2");

            let mut conn = t.db.pool().acquire().await.unwrap();
            let (cnt, words, last) = story_counters(&mut conn, story).await;
            assert_eq!(cnt, 2);
            assert_eq!(words, 100 + w2);
            assert_eq!(last, Some(t2.as_offset()));
            drop(conn);

            let ctx3 = system_ctx(author, t3);
            with_tx(&t.db, |conn| {
                let d = doc3.clone();
                let c = ctx3.clone();
                let r = Arc::clone(&reg);
                Box::pin(async move {
                    publish_new_chapter(conn, &c, r.as_ref(), story, "Ch 3", d).await
                })
            })
            .await
            .expect("publish ch3");

            let mut conn = t.db.pool().acquire().await.unwrap();
            let (cnt, words, last) = story_counters(&mut conn, story).await;
            assert_eq!(cnt, 3);
            assert_eq!(words, 100 + w2 + w3);
            assert_eq!(last, Some(t3.as_offset()));
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn rollback_when_emit_fails() {
        run_with_timeout("publish::rollback_when_emit_fails", async {
            let t = TestDb::new().await;
            let author = UserId::new();
            let story = StoryId::new();
            let t1 = ts(1_700_000_000);
            let t2 = ts(1_700_005_000);

            {
                let mut conn = t.db.pool().acquire().await.unwrap();
                seed_author(&mut conn, author, "Tác Giả Rollback").await;
                seed_story(
                    &mut conn,
                    story,
                    "truyen-rollback",
                    author,
                    "Truyện Rollback",
                    "approved",
                    1,
                    100,
                    Some(t1),
                    None,
                )
                .await;
                seed_chapter_one(&mut conn, story, author, t1, 100).await;
                sqlx::query(
                    "create function fail_emit_job() returns trigger language plpgsql as $$ \
                     begin raise exception 'emit failed'; end $$",
                )
                .execute(&mut *conn)
                .await
                .expect("create fail trigger fn");
                sqlx::query(
                    "create trigger fail_emit_job_trg before insert on platform.jobs \
                     for each row execute function fail_emit_job()",
                )
                .execute(&mut *conn)
                .await
                .expect("create fail trigger");
            }

            let reg = Arc::new(registry_with_subscriber());
            let ctx = system_ctx(author, t2);
            let doc = valid_doc("Chương sẽ bị rollback.");
            let res = with_tx(&t.db, |conn| {
                let d = doc.clone();
                let c = ctx.clone();
                let r = Arc::clone(&reg);
                Box::pin(async move {
                    publish_new_chapter(conn, &c, r.as_ref(), story, "Ch Fail", d).await
                })
            })
            .await;

            assert!(res.is_err(), "emit failure must abort publish");

            let mut conn = t.db.pool().acquire().await.unwrap();
            let ch_count: i64 =
                sqlx::query_scalar("select count(*) from catalog.chapters where story_id = $1")
                    .bind(story.as_uuid())
                    .fetch_one(&mut *conn)
                    .await
                    .unwrap();
            let rev_count: i64 = sqlx::query_scalar(
                "select count(*) from catalog.chapter_revisions r \
                 join catalog.chapters c on c.id = r.chapter_id where c.story_id = $1",
            )
            .bind(story.as_uuid())
            .fetch_one(&mut *conn)
            .await
            .unwrap();
            assert_eq!(ch_count, 1, "no new chapter after rollback");
            assert_eq!(rev_count, 1, "no new revision after rollback");
            assert_eq!(count_jobs(&mut conn).await, 0);

            let (cnt, words, last) = story_counters(&mut conn, story).await;
            assert_eq!(cnt, 1);
            assert_eq!(words, 100);
            assert_eq!(last, Some(t1.as_offset()));
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_numbers_unique_consecutive() {
        run_with_timeout("publish::concurrent_numbers_unique_consecutive", async {
            let t = TestDb::new().await;
            let author = UserId::new();
            let story = StoryId::new();
            let t1 = ts(1_700_000_000);

            {
                let mut conn = t.db.pool().acquire().await.unwrap();
                seed_author(&mut conn, author, "Tác Giả Concurrent").await;
                seed_story(
                    &mut conn,
                    story,
                    "truyen-concurrent",
                    author,
                    "Truyện Song Song",
                    "approved",
                    1,
                    100,
                    Some(t1),
                    None,
                )
                .await;
                seed_chapter_one(&mut conn, story, author, t1, 100).await;
            }

            let db_url = url_with_db(&admin_url(), t.name());
            let mut map = HashMap::new();
            map.insert("VOCUC_DATABASE_URL".to_owned(), db_url);
            map.insert(
                "VOCUC_PUBLIC_ORIGIN".to_owned(),
                "http://localhost:3000".to_owned(),
            );
            map.insert("VOCUC_DB_POOL".to_owned(), "12".to_owned());
            let cfg = Config::from_map(&map).expect("config");
            let wide_db = Db::connect(&cfg).await.expect("wide pool");

            let barrier = Arc::new(Barrier::new(10));
            let reg = Arc::new(registry_empty());
            let mut handles = Vec::new();
            let mut expected_added_words = 0_i64;

            for i in 0..10_u32 {
                let db = wide_db.clone();
                let b = Arc::clone(&barrier);
                let r = Arc::clone(&reg);
                let doc = valid_doc(&format!("Chương song song số {i}."));
                expected_added_words += i64::from(doc.word_count());
                let ctx = system_ctx(author, ts(1_700_000_100 + i64::from(i)));
                handles.push(tokio::spawn(async move {
                    b.wait().await;
                    with_tx(&db, |conn| {
                        let d = doc.clone();
                        let c = ctx.clone();
                        let reg_owned = Arc::clone(&r);
                        Box::pin(async move {
                            publish_new_chapter(
                                conn,
                                &c,
                                reg_owned.as_ref(),
                                story,
                                &format!("Ch {i}"),
                                d,
                            )
                            .await
                        })
                    })
                    .await
                    .expect("concurrent publish succeeded")
                }));
            }

            let mut numbers = Vec::new();
            for h in handles {
                let ch = h.await.expect("join");
                numbers.push(ch.number.expect("assigned number"));
            }
            numbers.sort_unstable();
            assert_eq!(numbers, (2..=11).collect::<Vec<u32>>());
            let unique: BTreeSet<u32> = numbers.into_iter().collect();
            assert_eq!(unique.len(), 10);

            let mut conn = t.db.pool().acquire().await.unwrap();
            let db_numbers: Vec<i32> = sqlx::query_scalar(
                "select number from catalog.chapters where story_id = $1 and state = 'published' \
                 order by number",
            )
            .bind(story.as_uuid())
            .fetch_all(&mut *conn)
            .await
            .unwrap();
            assert_eq!(db_numbers, (1..=11).collect::<Vec<i32>>());

            let (cnt, words, _) = story_counters(&mut conn, story).await;
            assert_eq!(cnt, 11);
            assert_eq!(words, 100 + expected_added_words);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn rejects_invalid_content() {
        run_with_timeout("publish::rejects_invalid_content", async {
            let t = TestDb::new().await;
            let author = UserId::new();
            let story = StoryId::new();
            let t1 = ts(1_700_000_000);
            let t2 = ts(1_700_001_000);

            {
                let mut conn = t.db.pool().acquire().await.unwrap();
                seed_author(&mut conn, author, "Tác Giả Invalid").await;
                seed_story(
                    &mut conn,
                    story,
                    "truyen-invalid",
                    author,
                    "Truyện Invalid",
                    "approved",
                    1,
                    100,
                    Some(t1),
                    None,
                )
                .await;
                seed_chapter_one(&mut conn, story, author, t1, 100).await;
            }

            let bad_docs = [
                BlockDocument {
                    version: 1,
                    blocks: vec![],
                },
                BlockDocument {
                    version: 2,
                    blocks: valid_doc("Một câu.").blocks,
                },
                BlockDocument {
                    version: 1,
                    blocks: vec![
                        Block {
                            id: ParagraphId::new("dup1"),
                            kind: BlockType::Paragraph,
                            text: "Đoạn một.".to_owned(),
                            marks: vec![],
                        },
                        Block {
                            id: ParagraphId::new("dup1"),
                            kind: BlockType::Paragraph,
                            text: "Đoạn hai.".to_owned(),
                            marks: vec![],
                        },
                    ],
                },
                BlockDocument {
                    version: 1,
                    blocks: vec![Block {
                        id: ParagraphId::new("p1"),
                        kind: BlockType::Paragraph,
                        text: String::new(),
                        marks: vec![],
                    }],
                },
            ];

            let reg = Arc::new(registry_with_subscriber());
            let ctx = system_ctx(author, t2);
            for doc in bad_docs {
                let err = with_tx(&t.db, |conn| {
                    let d = doc.clone();
                    let c = ctx.clone();
                    let r = Arc::clone(&reg);
                    Box::pin(async move {
                        publish_new_chapter(conn, &c, r.as_ref(), story, "Bad", d).await
                    })
                })
                .await
                .expect_err("invalid document must fail");
                assert_eq!(err.status, 422);
                assert_eq!(err.code, "content.invalid");
            }

            let mut conn = t.db.pool().acquire().await.unwrap();
            let ch_count: i64 =
                sqlx::query_scalar("select count(*) from catalog.chapters where story_id = $1")
                    .bind(story.as_uuid())
                    .fetch_one(&mut *conn)
                    .await
                    .unwrap();
            assert_eq!(ch_count, 1);
            assert_eq!(count_jobs(&mut conn).await, 0);
            let (cnt, words, last) = story_counters(&mut conn, story).await;
            assert_eq!(cnt, 1);
            assert_eq!(words, 100);
            assert_eq!(last, Some(t1.as_offset()));
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn refuses_invisible_story() {
        run_with_timeout("publish::refuses_invisible_story", async {
            let t = TestDb::new().await;
            let author = UserId::new();
            let t1 = ts(1_700_000_000);
            let t2 = ts(1_700_001_000);
            let mut story_ids = Vec::new();

            {
                let mut conn = t.db.pool().acquire().await.unwrap();
                seed_author(&mut conn, author, "Tác Giả Ẩn").await;
                for (slug, state, count, deleted_at) in [
                    ("inv-draft", "draft", 1, None),
                    ("inv-pending", "pending_review", 1, None),
                    ("inv-rejected", "rejected", 1, None),
                    ("inv-hidden", "hidden", 1, None),
                    ("inv-deleted", "deleted", 1, None),
                    ("inv-soft-del", "approved", 1, Some(t1)),
                    ("inv-empty", "approved", 0, None),
                ] {
                    let sid = StoryId::new();
                    seed_story(
                        &mut conn,
                        sid,
                        slug,
                        author,
                        slug,
                        state,
                        count,
                        100,
                        Some(t1),
                        deleted_at,
                    )
                    .await;
                    if count > 0 {
                        seed_chapter_one(&mut conn, sid, author, t1, 100).await;
                    }
                    story_ids.push(sid);
                }
            }
            // Unknown story id.
            story_ids.push(StoryId::new());

            let reg = Arc::new(registry_with_subscriber());
            let ctx = system_ctx(author, t2);
            let doc = valid_doc("Không được đăng.");
            for sid in &story_ids {
                let sid = *sid;
                let err = with_tx(&t.db, |conn| {
                    let d = doc.clone();
                    let c = ctx.clone();
                    let r = Arc::clone(&reg);
                    Box::pin(async move {
                        publish_new_chapter(conn, &c, r.as_ref(), sid, "Refused", d).await
                    })
                })
                .await
                .expect_err("invisible story must be refused");
                assert_eq!(err.status, 404);
                assert_eq!(err.code, "catalog.story_not_found");
            }

            let mut conn = t.db.pool().acquire().await.unwrap();
            let total_chapters: i64 = sqlx::query_scalar("select count(*) from catalog.chapters")
                .fetch_one(&mut *conn)
                .await
                .unwrap();
            assert_eq!(total_chapters, 6, "only the 6 seeded chapter-1 rows remain");
            assert_eq!(count_jobs(&mut conn).await, 0);
        })
        .await;
    }
}

mod events {
    use super::*;

    fn golden_path() -> PathBuf {
        repo_root().join("backend/contracts/events/catalog.chapter_published.v1.json")
    }

    #[test]
    fn chapter_published_matches_golden() {
        assert_eq!(ChapterPublishedV1::KIND, "catalog.chapter_published.v1");
        let path = golden_path();
        let raw = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("missing golden file {}: {e}", path.display()));
        let golden: Value = serde_json::from_str(&raw).expect("valid golden JSON");
        let obj = golden.as_object().expect("golden JSON must be an object");
        let mut keys: Vec<&str> = obj.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, vec!["authorId", "chapterId", "number", "storyId"]);

        let event: ChapterPublishedV1 =
            serde_json::from_value(golden.clone()).expect("deserialize golden");
        let serialized = serde_json::to_value(&event).expect("serialize event");
        assert_eq!(serialized, golden);
    }

    #[test]
    fn golden_deserializes() {
        let path = golden_path();
        let raw = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("missing golden file {}: {e}", path.display()));
        let golden: Value = serde_json::from_str(&raw).expect("valid golden JSON");
        let event: ChapterPublishedV1 =
            serde_json::from_str(&raw).expect("deserialize ChapterPublishedV1");
        assert_eq!(
            event.story_id.as_uuid().to_string(),
            golden["storyId"].as_str().expect("storyId string")
        );
        assert_eq!(
            event.chapter_id.as_uuid().to_string(),
            golden["chapterId"].as_str().expect("chapterId string")
        );
        assert_eq!(
            event.author_id.as_uuid().to_string(),
            golden["authorId"].as_str().expect("authorId string")
        );
        assert_eq!(
            u64::from(event.number),
            golden["number"].as_u64().expect("number u64")
        );
        assert!(event.number >= 1);
    }
}

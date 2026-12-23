//! Acceptance tests for M0-34 (`catalog::api::add_story`).
//!
//! Written by the chief engineer (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-34/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use catalog::api::{
    AddedStory, NewStory, add_story, public_chapter, public_story_by_slug, publish_new_chapter,
};
use kernel::{Actor, AppError, BlockDocument, Ctx, ParagraphId, RequestId, Timestamp};
use platform::jobs::{JobContext, JobError, JobHandlerDef};
use platform::testing::TestDb;
use platform::{ModuleDef, Registry, SubscriptionDef, with_tx};
use serde_json::Value;
use time::OffsetDateTime;

const TEST_TIMEOUT: Duration = Duration::from_secs(60);
const TEXT: &str = "Trăm năm trong cõi người ta.\n\nChữ tài chữ mệnh khéo là ghét nhau.";

fn now() -> Timestamp {
    Timestamp::from_offset(OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap())
}

fn ctx() -> Ctx {
    Ctx {
        actor: Actor::Guest { device: None },
        request_id: RequestId("req-m0-34".to_owned()),
        now: now(),
    }
}

fn doc(text: &str) -> BlockDocument {
    let mut n = 0_u32;
    BlockDocument::from_plain_text(text, || {
        n += 1;
        ParagraphId::new(format!("p{n}"))
    })
}

fn new_story(slug: Option<&str>, title: &str) -> NewStory {
    NewStory {
        slug: slug.map(str::to_owned),
        title: title.to_owned(),
        pen_name: "Nguyễn Du".to_owned(),
        synopsis: String::new(),
    }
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

fn registry() -> Registry {
    Registry::build(&[ModuleDef {
        name: "test_sub",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: SUB_JOBS,
        subscriptions: SUBS,
        schedules: &[],
        error_codes: &[],
        background: &[],
    }])
    .expect("registry")
}

/// Runs `add_story` in a transaction of its own.
async fn add(
    t: &TestDb,
    story: NewStory,
    chapter_title: &str,
    content: BlockDocument,
) -> Result<AddedStory, AppError> {
    let chapter_title = chapter_title.to_owned();
    with_tx(&t.db, |conn| {
        Box::pin(async move {
            add_story(conn, &ctx(), &registry(), story, &chapter_title, content).await
        })
    })
    .await
}

/// Rows in authors, stories, chapters, revisions and jobs.
async fn rows(t: &TestDb) -> [i64; 5] {
    let r: (i64, i64, i64, i64, i64) = sqlx::query_as(
        "select (select count(*) from catalog.author_profiles), \
                (select count(*) from catalog.stories), \
                (select count(*) from catalog.chapters), \
                (select count(*) from catalog.chapter_revisions), \
                (select count(*) from platform.jobs)",
    )
    .fetch_one(t.db.pool())
    .await
    .expect("count rows");
    [r.0, r.1, r.2, r.3, r.4]
}

fn fields(e: &AppError) -> Vec<String> {
    e.fields
        .as_ref()
        .map(|f| f.keys().cloned().collect())
        .unwrap_or_default()
}

#[track_caller]
fn assert_invalid(result: Result<AddedStory, AppError>, expected: &[&str], what: &str) {
    let e = result
        .err()
        .unwrap_or_else(|| panic!("{what}: must be refused"));
    assert_eq!((e.code, e.status), ("catalog.invalid_story", 422), "{what}");
    assert_eq!(fields(&e), expected, "{what}");
}

async fn limited(fut: impl Future<Output = ()>) {
    tokio::time::timeout(TEST_TIMEOUT, fut)
        .await
        .expect("timed out");
}

mod add_story {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn story_and_first_chapter_are_visible() {
        limited(async {
            let t = TestDb::new().await;
            let mut input = new_story(Some("truyen-kieu"), "Truyện Kiều");
            input.synopsis = "Dòng một.\nDòng hai.".to_owned();
            let content = doc(TEXT);
            let words = content.word_count();
            let added = add(&t, input, "Hồi 1", content.clone())
                .await
                .expect("add story");

            assert_eq!(added.story.slug, "truyen-kieu");
            assert_eq!(added.story.title, "Truyện Kiều");
            assert!(added.story.visible && added.chapter.visible);
            assert_eq!(added.chapter.number, Some(1));
            assert_eq!(added.chapter.story_id, added.story.id);

            let mut conn = t.db.pool().acquire().await.unwrap();
            let story = public_story_by_slug(&mut conn, "truyen-kieu")
                .await
                .unwrap()
                .expect("the story is public");
            assert_eq!(story.id, added.story.id);
            assert_eq!(story.synopsis, "Dòng một.\nDòng hai.");
            let chapter = public_chapter(&mut conn, story.id, 1)
                .await
                .unwrap()
                .expect("the chapter is public");
            assert_eq!(chapter.id, added.chapter.id);
            assert_eq!(chapter.title, "Hồi 1");
            assert_eq!(chapter.content, content);
            assert_eq!(chapter.word_count, words);
            assert_eq!(chapter.published_at, now());
            assert_eq!((chapter.prev, chapter.next), (None, None));

            let row: (String, i32, i64, OffsetDateTime, OffsetDateTime, uuid::Uuid) =
                sqlx::query_as(
                    "select review_state::text, published_chapter_count, word_count, \
                     first_published_at, last_chapter_at, author_id \
                     from catalog.stories where id = $1",
                )
                .bind(story.id.as_uuid())
                .fetch_one(&mut *conn)
                .await
                .unwrap();
            assert_eq!(
                row,
                (
                    "approved".to_owned(),
                    1,
                    i64::from(words),
                    now().as_offset(),
                    now().as_offset(),
                    added.story.author_id.as_uuid()
                )
            );
            let revisions: Vec<(i32, uuid::Uuid)> =
                sqlx::query_as("select revision_no, created_by from catalog.chapter_revisions")
                    .fetch_all(&mut *conn)
                    .await
                    .unwrap();
            assert_eq!(revisions, [(1, added.story.author_id.as_uuid())]);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn next_chapter_gets_number_two() {
        limited(async {
            let t = TestDb::new().await;
            let added = add(&t, new_story(Some("a-b"), "Truyện AB"), "Một", doc(TEXT))
                .await
                .unwrap();
            let id = added.story.id;
            let second = with_tx(&t.db, |conn| {
                Box::pin(async move {
                    publish_new_chapter(conn, &ctx(), &registry(), id, "Hai", doc(TEXT)).await
                })
            })
            .await
            .expect("publish chapter 2");
            assert_eq!(second.number, Some(2));
            let counted: (i32, i64) = sqlx::query_as(
                "select published_chapter_count, word_count from catalog.stories where id = $1",
            )
            .bind(id.as_uuid())
            .fetch_one(t.db.pool())
            .await
            .unwrap();
            assert_eq!(counted, (2, 2 * i64::from(doc(TEXT).word_count())));
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn emits_one_event_for_chapter_one() {
        limited(async {
            let t = TestDb::new().await;
            let added = add(&t, new_story(None, "Truyện Kiều"), "Một", doc(TEXT))
                .await
                .unwrap();
            let jobs: Vec<(String, Value)> =
                sqlx::query_as("select kind, payload from platform.jobs")
                    .fetch_all(t.db.pool())
                    .await
                    .unwrap();
            assert_eq!(jobs.len(), 1, "{jobs:?}");
            assert_eq!(jobs[0].0, "test.chapter_sub");
            let text = jobs[0].1.to_string();
            for id in [
                added.event_id.to_string(),
                added.story.id.to_string(),
                added.chapter.id.to_string(),
                added.story.author_id.to_string(),
            ] {
                assert!(text.contains(&id), "{id} is missing in {text}");
            }
            assert!(text.contains("\"number\":1"), "{text}");
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn nothing_is_left_when_emit_fails() {
        limited(async {
            let t = TestDb::new().await;
            for sql in [
                "create function platform.refuse() returns trigger language plpgsql as \
                 $$ begin raise exception 'refused by the test'; end $$",
                "create trigger refuse before insert on platform.jobs \
                 for each row execute function platform.refuse()",
            ] {
                sqlx::query(sql).execute(t.db.pool()).await.unwrap();
            }
            let e = add(&t, new_story(None, "Truyện Kiều"), "Một", doc(TEXT))
                .await
                .expect_err("emit fails");
            assert_eq!(e.status, 500);
            assert_eq!(rows(&t).await, [0; 5]);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn known_pen_name_is_used_again() {
        limited(async {
            let t = TestDb::new().await;
            let first = add(&t, new_story(None, "Truyện một"), "Một", doc(TEXT))
                .await
                .unwrap();
            let mut input = new_story(None, "Truyện hai");
            input.pen_name = "  NGUYỄN   du ".to_owned();
            let second = add(&t, input, "Một", doc(TEXT)).await.unwrap();
            assert_eq!(first.story.author_id, second.story.author_id);
            let mut other = new_story(None, "Truyện ba");
            other.pen_name = "Hồ Xuân Hương".to_owned();
            let third = add(&t, other, "Một", doc(TEXT)).await.unwrap();
            assert_ne!(first.story.author_id, third.story.author_id);
            let names: Vec<String> = sqlx::query_scalar(
                "select pen_name::text from catalog.author_profiles order by created_at, pen_name",
            )
            .fetch_all(t.db.pool())
            .await
            .unwrap();
            assert_eq!(names.len(), 2);
            assert!(names.contains(&"Nguyễn Du".to_owned()), "{names:?}");
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn slug_comes_from_the_title() {
        limited(async {
            let t = TestDb::new().await;
            let added = add(
                &t,
                new_story(None, "  Đoạn Trường: Tân Thanh! "),
                "Một",
                doc(TEXT),
            )
            .await
            .unwrap();
            assert_eq!(added.story.slug, "doan-truong-tan-thanh");
            // Nothing in this title can become part of an address.
            assert_invalid(
                add(&t, new_story(None, "红楼梦"), "Một", doc(TEXT)).await,
                &["slug"],
                "a title without Latin letters",
            );
            let named = add(
                &t,
                new_story(Some("hong-lau-mong"), "红楼梦"),
                "Một",
                doc(TEXT),
            )
            .await
            .unwrap();
            assert_eq!(named.story.title, "红楼梦");
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bad_slugs_are_refused() {
        limited(async {
            let t = TestDb::new().await;
            let long = "a".repeat(81);
            for slug in [
                "",
                "-",
                "-a",
                "a-",
                "a--b",
                "Truyen",
                "truyện",
                "a b",
                "a/b",
                "../a",
                "a.b",
                "a%2Fb",
                "a\n",
                " a",
                "a_b",
                long.as_str(),
            ] {
                assert_invalid(
                    add(&t, new_story(Some(slug), "Truyện Kiều"), "Một", doc(TEXT)).await,
                    &["slug"],
                    &format!("slug {slug:?}"),
                );
            }
            assert_eq!(rows(&t).await, [0; 5]);
            for slug in ["a", "7", "a-1-b", &long[1..]] {
                add(&t, new_story(Some(slug), "Truyện Kiều"), "Một", doc(TEXT))
                    .await
                    .unwrap_or_else(|e| panic!("slug {slug:?}: {e:?}"));
            }
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn slug_in_use_is_a_conflict() {
        limited(async {
            let t = TestDb::new().await;
            add(&t, new_story(None, "Truyện Kiều"), "Một", doc(TEXT))
                .await
                .unwrap();
            for change in [
                "update catalog.stories set updated_at = now()",
                "update catalog.stories set review_state = 'hidden'",
                "update catalog.stories set deleted_at = now()",
            ] {
                sqlx::query(change).execute(t.db.pool()).await.unwrap();
                let mut again = new_story(None, "Truyen Kieu");
                again.pen_name = "Người khác".to_owned();
                let e = add(&t, again, "Một", doc(TEXT)).await.expect_err(change);
                assert_eq!((e.code, e.status), ("catalog.slug_taken", 409), "{change}");
                assert_eq!(rows(&t).await, [1; 5], "{change}");
            }
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn two_calls_with_one_slug_give_one_story() {
        limited(async {
            let t = TestDb::new().await;
            let results = futures_join(&t).await;
            let won = results.iter().filter(|r| r.is_ok()).count();
            assert_eq!(won, 1, "exactly one call may win");
            for e in results.iter().filter_map(|r| r.as_ref().err()) {
                assert_eq!((e.code, e.status), ("catalog.slug_taken", 409));
            }
            assert_eq!(rows(&t).await, [1; 5]);
        })
        .await;
    }

    /// Holds one finished but uncommitted story while others try the same slug.
    async fn futures_join(t: &TestDb) -> Vec<Result<AddedStory, AppError>> {
        let first = add_slowly(t);
        let second = async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            add(t, new_story(None, "Truyện Kiều"), "Một", doc(TEXT)).await
        };
        let third = async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            add(t, new_story(None, "Truyện Kiều"), "Một", doc(TEXT)).await
        };
        let (a, b, c) = tokio::join!(first, second, third);
        vec![a, b, c]
    }

    async fn add_slowly(t: &TestDb) -> Result<AddedStory, AppError> {
        with_tx(&t.db, |conn| {
            Box::pin(async move {
                let story = new_story(None, "Truyện Kiều");
                let added =
                    super::add_story(conn, &ctx(), &registry(), story, "Một", doc(TEXT)).await?;
                tokio::time::sleep(Duration::from_millis(1_500)).await;
                Ok(added)
            })
        })
        .await
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn texts_are_cleaned() {
        limited(async {
            let t = TestDb::new().await;
            // "ệ" and "ề" as base letter + marks: stored as one character each.
            let input = NewStory {
                slug: None,
                title: "\u{a0} Truye\u{302}\u{323}n \t\n Kie\u{302}\u{300}u ".to_owned(),
                pen_name: " Nguye\u{302}\u{303}n\n Du ".to_owned(),
                synopsis: "\n Dòng mo\u{302}\u{323}t\n\nDòng hai \n".to_owned(),
            };
            let added = add(&t, input, " Hồi \n 1 ", doc(TEXT)).await.unwrap();
            assert_eq!(added.story.title, "Truyện Kiều");
            assert_eq!(added.story.slug, "truyen-kieu");
            let row: (String, String, String, String) = sqlx::query_as(
                "select s.title, a.pen_name::text, s.synopsis, c.title \
                 from catalog.stories s \
                 join catalog.author_profiles a on a.user_id = s.author_id \
                 join catalog.chapters c on c.story_id = s.id",
            )
            .fetch_one(t.db.pool())
            .await
            .unwrap();
            let expected = ("Truyện Kiều", "Nguyễn Du", "Dòng một\n\nDòng hai", "Hồi 1");
            assert_eq!(
                (&*row.0, &*row.1, &*row.2, &*row.3),
                expected,
                "title, pen name, synopsis, chapter title"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn length_limits_are_exact() {
        limited(async {
            let t = TestDb::new().await;
            // (field, shortest, longest)
            for (field, min, max) in [
                ("title", 2, 120),
                ("penName", 1, 80),
                ("chapterTitle", 1, 150),
                ("synopsis", 0, 3_000),
            ] {
                let mut cases = vec![(min, true), (max, true), (max + 1, false)];
                if min > 0 {
                    cases.push((min - 1, false));
                }
                for (len, ok) in cases {
                    let text = "ệ".repeat(len);
                    let slug = format!("s-{}-{len}", field.to_lowercase());
                    let mut input = new_story(Some(&slug), "Truyện Kiều");
                    let mut chapter = "Một".to_owned();
                    match field {
                        "title" => input.title = text,
                        "penName" => input.pen_name = text,
                        "chapterTitle" => chapter = text,
                        _ => input.synopsis = text,
                    }
                    let result = add(&t, input, &chapter, doc(TEXT)).await;
                    if ok {
                        assert!(result.is_ok(), "{field}, {len} characters: {result:?}");
                    } else {
                        assert_invalid(result, &[field], &format!("{field}, {len} characters"));
                    }
                }
            }
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn all_broken_fields_are_named() {
        limited(async {
            let t = TestDb::new().await;
            let input = NewStory {
                slug: Some("A B".to_owned()),
                title: " \u{a0}\n".to_owned(),
                pen_name: "  ".to_owned(),
                synopsis: "x".repeat(3_001),
            };
            assert_invalid(
                add(&t, input, "", doc(TEXT)).await,
                &["chapterTitle", "penName", "slug", "synopsis", "title"],
                "everything is wrong",
            );
            assert_eq!(rows(&t).await, [0; 5]);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn control_characters_are_refused() {
        limited(async {
            let t = TestDb::new().await;
            for c in ['\u{0}', '\u{7}', '\u{1b}', '\u{7f}', '\u{9f}'] {
                for field in ["title", "penName", "chapterTitle", "synopsis"] {
                    let text = format!("Truyện{c}Kiều");
                    let mut input = new_story(Some("truyen-kieu"), "Truyện Kiều");
                    let mut chapter = "Một".to_owned();
                    match field {
                        "title" => input.title = text,
                        "penName" => input.pen_name = text,
                        "chapterTitle" => chapter = text,
                        _ => input.synopsis = text,
                    }
                    assert_invalid(
                        add(&t, input, &chapter, doc(TEXT)).await,
                        &[field],
                        &format!("{c:?} in {field}"),
                    );
                }
            }
            assert_eq!(rows(&t).await, [0; 5]);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn invalid_content_writes_nothing() {
        limited(async {
            let t = TestDb::new().await;
            let e = add(&t, new_story(None, "Truyện Kiều"), "Một", doc(" \n\n "))
                .await
                .expect_err("a chapter without text");
            assert_eq!((e.code, e.status), ("content.invalid", 422));
            assert_eq!(rows(&t).await, [0; 5]);
        })
        .await;
    }
}

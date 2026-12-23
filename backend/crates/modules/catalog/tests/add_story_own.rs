//! Coder's own tests (M0-34): transactions that meet while adding stories, and text rules
//! next to those of the acceptance pack.

use std::time::Duration;

use catalog::api::{AddedStory, NewStory, add_story};
use kernel::{Actor, AppError, BlockDocument, Ctx, ParagraphId, RequestId, Timestamp};
use platform::testing::TestDb;
use platform::{Registry, with_tx};

fn story(slug: &str, pen_name: &str) -> NewStory {
    NewStory {
        slug: Some(slug.to_owned()),
        title: "Truyện Kiều".to_owned(),
        pen_name: pen_name.to_owned(),
        synopsis: String::new(),
    }
}

/// How the caller's transaction ends after a successful `add_story`.
#[derive(Clone, Copy)]
enum End {
    Commit,
    Rollback,
}

/// Adds a story, keeps the transaction open for `hold`, then ends it.
async fn add(
    t: &TestDb,
    story: NewStory,
    hold: Duration,
    end: End,
) -> Result<AddedStory, AppError> {
    with_tx(&t.db, |conn| {
        Box::pin(async move {
            let ctx = Ctx {
                actor: Actor::Guest { device: None },
                request_id: RequestId("own-m0-34".to_owned()),
                now: Timestamp::now(),
            };
            let registry = Registry::build(&[]).expect("empty registry");
            let content =
                BlockDocument::from_plain_text("Trăm năm trong cõi", || ParagraphId::new("p1"));
            let added = add_story(conn, &ctx, &registry, story, "Hồi 1", content).await?;
            tokio::time::sleep(hold).await;
            match end {
                End::Commit => Ok(added),
                End::Rollback => Err(AppError::forbidden("test.rollback")),
            }
        })
    })
    .await
}

async fn authors_and_stories(t: &TestDb) -> (i64, i64) {
    sqlx::query_as(
        "select (select count(*) from catalog.author_profiles), \
                (select count(*) from catalog.stories)",
    )
    .fetch_one(t.db.pool())
    .await
    .expect("count rows")
}

const HOLD: Duration = Duration::from_millis(1_000);

/// The first call holds its new pen name while the second one asks for the same name.
async fn two_with_one_new_pen_name(
    t: &TestDb,
    first_end: End,
) -> (Result<AddedStory, AppError>, Result<AddedStory, AppError>) {
    let second = async {
        tokio::time::sleep(HOLD / 4).await;
        add(t, story("b", "NGUYỄN DU"), Duration::ZERO, End::Commit).await
    };
    tokio::join!(add(t, story("a", "Nguyễn Du"), HOLD, first_end), second)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_stories_at_once_share_one_new_author() {
    let t = TestDb::new().await;
    let (first, second) = two_with_one_new_pen_name(&t, End::Commit).await;
    let (first, second) = (first.expect("first story"), second.expect("second story"));
    assert_eq!(first.story.author_id, second.story.author_id);
    assert_eq!(authors_and_stories(&t).await, (1, 2));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_caller_decides_and_a_waiting_call_goes_on() {
    let t = TestDb::new().await;
    let (first, second) = two_with_one_new_pen_name(&t, End::Rollback).await;
    assert_eq!(first.expect_err("rolled back").code, "test.rollback");
    second.expect("the name is free again");
    assert_eq!(authors_and_stories(&t).await, (1, 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn many_calls_at_once_never_deadlock() {
    let t = TestDb::new().await;
    let call = |slug: &'static str, pen: &'static str| {
        add(&t, story(slug, pen), Duration::from_millis(20), End::Commit)
    };
    for (a, b) in [("a", "b"), ("c", "d"), ("e", "f"), ("g", "h")] {
        // Each pen name meets each slug, in both orders.
        let results = tokio::join!(call(a, a), call(b, a), call(a, b), call(b, b), call(a, a));
        let results = [results.0, results.1, results.2, results.3, results.4];
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 2);
        for error in results.iter().filter_map(|r| r.as_ref().err()) {
            assert_eq!((error.code, error.status), ("catalog.slug_taken", 409));
        }
    }
    assert_eq!(authors_and_stories(&t).await.1, 8);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_line_breaks_are_allowed_in_a_synopsis() {
    let t = TestDb::new().await;
    for (synopsis, allowed) in [
        ("một\nhai", true),
        ("một\thai", false),
        ("một\r\nhai", false),
    ] {
        let mut input = story("a", "Nguyễn Du");
        input.synopsis = synopsis.to_owned();
        let result = add(&t, input, Duration::ZERO, End::Rollback).await;
        let code = result.expect_err("rolled back or refused").code;
        let expected = if allowed {
            "test.rollback"
        } else {
            "catalog.invalid_story"
        };
        assert_eq!(code, expected, "{synopsis:?}");
    }
}

//! Acceptance tests for CN-03 (one notice for many chapters; a person who leaves).
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/CN-03/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` with a role that may create roles and databases.
#![allow(clippy::pedantic)]

#[path = "support/cn03_support.rs"]
mod support;

use std::sync::Arc;

use kernel::{StoryId, UserId};
use moderation::api::{DecisionAction, ReasonCode, TargetRef};
use notify::api::testing::{self, Notice};
use serde_json::{Value, json};
use sqlx::PgConnection;
use support::{ProductionDb, Random, Statements, delete_through_worker, orders, run, tables_with};
use tokio::sync::Barrier;
use tokio::task::JoinSet;

const KEY: &str = "story";

async fn tell(conn: &mut PgConnection, users: &[UserId], key: &str, notice: &Notice) {
    testing::upsert(conn, users, key, notice)
        .await
        .unwrap_or_else(|e| panic!("upsert {key}: {e:?}"));
}

/// Kind, payload and whether it is read, for all notices of this person under this key.
async fn notices(conn: &mut PgConnection, user: UserId, key: &str) -> Vec<(String, Value, bool)> {
    let rows: Vec<(String, String, bool)> = sqlx::query_as(
        "select kind::text, payload::text, read_at is not null from notify.notifications
         where user_id = $1 and group_key = $2 order by read_at nulls last, id",
    )
    .bind(user)
    .bind(key)
    .fetch_all(conn)
    .await
    .unwrap();
    rows.into_iter()
        .map(|(kind, payload, read)| (kind, serde_json::from_str(&payload).unwrap(), read))
        .collect()
}

fn chapters(story: StoryId, first: u32, last: u32) -> Notice {
    Notice::NewChapters { story, first, last }
}

fn told(story: StoryId, first: u32, last: u32, read: bool) -> (String, Value, bool) {
    let payload = json!({"storyId": story, "first": first, "last": last});
    ("new_chapters".to_owned(), payload, read)
}

mod upsert {
    use super::*;

    #[tokio::test]
    async fn order_and_repeats() {
        let db = ProductionDb::new().await;
        let mut conn = db.connect("vocuc_app").await;
        let story = StoryId::new();
        let numbers = [5, 3, 9, 3];
        for order in orders(numbers.len()) {
            let users = [UserId::new(), UserId::new()];
            for place in &order {
                // Each one twice, as an event may come twice.
                for _ in 0..2 {
                    let number = numbers[*place];
                    tell(&mut conn, &users, KEY, &chapters(story, number, number)).await;
                }
            }
            for user in users {
                let seen = notices(&mut conn, user, KEY).await;
                assert_eq!(seen, [told(story, 3, 9, false)], "{order:?}");
            }
        }

        // One has read the notice, the other has not.
        let users = [UserId::new(), UserId::new()];
        tell(&mut conn, &users, KEY, &chapters(story, 3, 9)).await;
        let sql = format!(
            "update notify.notifications set read_at = now() where user_id = '{}'",
            users[0]
        );
        run(&mut conn, &sql).await;
        for number in [11, 10] {
            tell(&mut conn, &users, KEY, &chapters(story, number, number)).await;
        }
        let seen = notices(&mut conn, users[0], KEY).await;
        assert_eq!(seen, [told(story, 3, 9, true), told(story, 10, 11, false)]);
        let seen = notices(&mut conn, users[1], KEY).await;
        assert_eq!(seen, [told(story, 3, 11, false)]);

        // Random spans, orders and repeats, against the smallest and the largest number.
        let mut random = Random::new();
        for round in 0..40 {
            let (user, key) = (UserId::new(), format!("round {round}"));
            let (mut first, mut last) = (u32::MAX, 0);
            for _ in 0..=random.below(8) {
                let from = 1 + random.below(2_000) as u32;
                let to = from + random.below(30) as u32;
                (first, last) = (first.min(from), last.max(to));
                tell(&mut conn, &[user], &key, &chapters(story, from, to)).await;
            }
            let seen = notices(&mut conn, user, &key).await;
            assert_eq!(seen, [told(story, first, last, false)], "{key}");
        }
        drop(conn);
        db.drop().await;
    }

    #[tokio::test]
    async fn thousand_readers_in_one_statement() {
        let db = ProductionDb::new().await;
        let mut conn = db.connect("vocuc_app").await;
        let story = StoryId::new();
        let users: Vec<UserId> = (0..1_000).map(|_| UserId::new()).collect();
        let counter = Statements::count(&mut conn).await;
        for number in [5, 3, 9, 3] {
            // Two sorted lists may name one reader twice.
            let twice: Vec<UserId> = users.iter().chain(&users[..3]).copied().collect();
            tell(&mut conn, &twice, KEY, &chapters(story, number, number)).await;
            assert_eq!(counter.taken(), 1, "one statement for all");
        }
        tell(&mut conn, &[], KEY, &chapters(story, 1, 1)).await;
        assert!(counter.taken() <= 1);
        drop(counter);
        let (rows, people, right): (i64, i64, i64) = sqlx::query_as(
            "select count(*), count(distinct user_id), count(*) filter (where kind = 'new_chapters'
                 and payload->>'first' = '3' and payload->>'last' = '9' and read_at is null)
             from notify.notifications",
        )
        .fetch_one(&mut conn)
        .await
        .unwrap();
        assert_eq!((rows, people, right), (1_000, 1_000, 1_000));
        drop(conn);
        db.drop().await;
    }

    #[tokio::test]
    async fn other_kinds_and_keys_stand_alone() {
        let db = ProductionDb::new().await;
        let mut conn = db.connect("vocuc_app").await;
        let (user, story) = (UserId::new(), StoryId::new());
        let decision = Notice::Decision {
            action: DecisionAction::Hide,
            target: TargetRef::Story(story),
            reason: Some(ReasonCode::Spam),
        };
        let system = Notice::System {
            text: "Bảo trì lúc 2 giờ <script>🐉".to_owned(),
        };
        for _ in 0..2 {
            tell(&mut conn, &[user], "decision", &decision).await;
            tell(&mut conn, &[user], "system", &system).await;
            tell(&mut conn, &[user], "a", &chapters(story, 4, 4)).await;
            tell(&mut conn, &[user], "b", &chapters(story, 7, 7)).await;
        }
        let payload = json!({"action": "hide", "targetType": "story", "targetId": story,
                             "reason": "spam"});
        assert_eq!(
            notices(&mut conn, user, "decision").await,
            [("decision".to_owned(), payload, false)]
        );
        let payload = json!({"text": "Bảo trì lúc 2 giờ <script>🐉"});
        assert_eq!(
            notices(&mut conn, user, "system").await,
            [("system".to_owned(), payload, false)]
        );
        for (key, number) in [("a", 4), ("b", 7)] {
            let seen = notices(&mut conn, user, key).await;
            assert_eq!(seen, [told(story, number, number, false)]);
        }
        drop(conn);
        db.drop().await;
    }

    /// Two jobs with the same readers in another order: one row each, and no deadlock.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn two_at_once() {
        const ROUNDS: u32 = 50;
        let db = ProductionDb::new().await;
        let story = StoryId::new();
        let users: Vec<UserId> = (0..200).map(|_| UserId::new()).collect();
        let start = Arc::new(Barrier::new(2));
        let mut jobs = JoinSet::new();
        for job in 0..2_u32 {
            let mut conn = db.connect("vocuc_app").await;
            let (start, mut users) = (start.clone(), users.clone());
            if job == 1 {
                users.reverse();
            }
            jobs.spawn(async move {
                for round in 0..ROUNDS {
                    let number = 1 + round * 2 + job;
                    let key = format!("round {}", round % 10);
                    start.wait().await;
                    tell(&mut conn, &users, &key, &chapters(story, number, number)).await;
                }
            });
        }
        // The first one that fails ends the test; the others would wait for it forever.
        while let Some(job) = jobs.join_next().await {
            job.expect("no deadlock");
        }
        let mut conn = db.connect("vocuc_app").await;
        for round in 0..10 {
            let (first, last) = (1 + round * 2, 1 + (ROUNDS - 10 + round) * 2 + 1);
            for user in [users[0], users[199]] {
                let seen = notices(&mut conn, user, &format!("round {round}")).await;
                assert_eq!(seen, [told(story, first, last, false)], "round {round}");
            }
        }
        let rows: i64 = sqlx::query_scalar("select count(*) from notify.notifications")
            .fetch_one(&mut conn)
            .await
            .unwrap();
        assert_eq!(rows, 2_000);
        drop(conn);
        db.drop().await;
    }
}

mod user_deleted {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn nothing_is_left() {
        let db = ProductionDb::new().await;
        let mut conn = db.connect("vocuc_app").await;
        let (lan, binh) = (UserId::new(), UserId::new());
        let story = StoryId::new();
        for key in ["a", "b"] {
            tell(&mut conn, &[lan, binh], key, &chapters(story, 1, 2)).await;
            run(&mut conn, "update notify.notifications set read_at = now()").await;
            tell(&mut conn, &[lan, binh], key, &chapters(story, 3, 3)).await;
        }
        let count = "select count(*) from notify.notifications where user_id = $1";
        let rows = |user: UserId| sqlx::query_scalar::<_, i64>(count).bind(user.as_uuid());
        assert_eq!(rows(lan).fetch_one(&mut conn).await.unwrap(), 4);

        let app = db.app().await;
        let mut parts = vec![notify::api::module()];
        parts.extend_from_slice(notify::api::PARTS);
        for _ in 0..2 {
            delete_through_worker(&app, &parts, lan).await;
            let left = tables_with(&mut conn, "notify", &lan.to_string()).await;
            assert!(left.is_empty(), "{left:?}");
            assert_eq!(rows(binh).fetch_one(&mut conn).await.unwrap(), 4);
        }
        app.pool().close().await;
        drop(conn);
        db.drop().await;
    }
}

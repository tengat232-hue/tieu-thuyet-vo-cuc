//! Acceptance tests for CM-02, part `counters` of `catalog`.
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this
//! file. CI installs it from `acceptance/packs/CM-02/`.
//!
//! Needs `VOCUC_TEST_DATABASE_URL`.
#![allow(clippy::pedantic)]

#[path = "support/cm02_support.rs"]
mod support;

mod counters {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use catalog::api::{
        HOT_EPOCH, StoryCounterDelta, apply_counter_deltas, author_refs, change_author_followers,
        hot_inputs,
    };
    use kernel::{StoryId, Timestamp, UserId};
    use platform::testing::TestDb;
    use serde_json::Value;
    use sqlx::{Connection, PgConnection};
    use time::macros::datetime;
    use tracing::Level;

    use crate::support::{
        Ear, NOW, Random, beside, close, in_time, log_sum, number, person, run, story, texts,
        until_blocked,
    };

    /// The stored row: reads, followers, comments, rating count, sum and square sum, and the
    /// hot sums of reads, follows, comments, ratings and chapters.
    type Row = (i64, i32, i32, i32, i64, i64, f64, f64, f64, f64, f64);

    async fn row(conn: &mut PgConnection, story: StoryId) -> Option<([i64; 6], [f64; 5])> {
        let row: Option<Row> = sqlx::query_as(
            "select total_reads, follower_count, comment_count, rating_count, rating_sum,
                 rating_sq_sum, hot_l_reads, hot_l_follows, hot_l_comments, hot_l_ratings,
                 hot_l_chapters
             from catalog.story_counters where story_id = $1",
        )
        .bind(story.as_uuid())
        .fetch_optional(conn)
        .await
        .expect("the counters");
        row.map(|r| {
            (
                [r.0, r.1.into(), r.2.into(), r.3.into(), r.4, r.5],
                [r.6, r.7, r.8, r.9, r.10],
            )
        })
    }

    fn at(hours: f64) -> Timestamp {
        Timestamp::from_offset(HOT_EPOCH.as_offset() + time::Duration::seconds_f64(hours * 3600.0))
    }

    /// A change with one hot event of the kind with this number.
    fn hot(story: StoryId, kind: usize, hours: f64, weight: f64) -> StoryCounterDelta {
        let mut delta = StoryCounterDelta::new(story, at(hours));
        match kind {
            0 => delta.hot_reads = weight,
            1 => delta.hot_follows = weight,
            2 => delta.hot_comments = weight,
            3 => delta.hot_ratings = weight,
            _ => delta.hot_chapters = weight,
        }
        delta
    }

    fn follower(story: StoryId, change: i64) -> StoryCounterDelta {
        StoryCounterDelta {
            follower_count: change,
            ..StoryCounterDelta::new(story, Timestamp::from_offset(NOW))
        }
    }

    async fn apply(conn: &mut PgConnection, deltas: &[StoryCounterDelta]) {
        in_time("apply_counter_deltas", apply_counter_deltas(conn, deltas))
            .await
            .unwrap_or_else(|e| panic!("apply_counter_deltas: {e:?}"));
    }

    /// Every case of the shared file: events as (hours, weight), and the sum.
    fn shared_cases() -> Vec<(Vec<(f64, f64)>, f64)> {
        let root = std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
            || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../.."),
            PathBuf::from,
        );
        let file = root.join("testdata/vectors/math.release1.json");
        let text = std::fs::read_to_string(&file).expect("the vectors");
        let all: Value = serde_json::from_str(&text).expect("JSON");
        all["hot_log2_sum_H12"]
            .as_array()
            .expect("hot_log2_sum_H12")
            .iter()
            .map(|case| {
                let events = case["events_hours_weight"]
                    .as_array()
                    .expect("the events")
                    .iter()
                    .map(|pair| (pair[0].as_f64().unwrap(), pair[1].as_f64().unwrap()))
                    .collect();
                (events, case["expected_L"].as_f64().unwrap())
            })
            .collect()
    }

    #[tokio::test]
    async fn vectors() {
        let epoch = Timestamp::from_offset(datetime!(2026-01-01 00:00 UTC));
        assert_eq!(HOT_EPOCH, epoch);
        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        let chi = person(&mut conn, "chi", Some("Chi")).await;
        let mut cases = shared_cases();
        assert_eq!(cases.len(), 4, "the vectors of hot_log2_sum_H12");
        // 2^-4000 is no f64. PostgreSQL's power() and exp() then raise an error.
        cases.push((vec![(0.0, 7.0), (48_000.0, 2.0)], 4001.0));
        cases.push((vec![(48_000.0, 2.0), (0.0, 7.0)], 4001.0));
        for (events, wanted) in cases {
            assert!(close(log_sum(&events), wanted), "the sum of the test");
            for kind in 0..5 {
                let single = story(&mut conn, chi).await;
                for (hours, weight) in &events {
                    apply(&mut conn, &[hot(single, kind, *hours, *weight)]).await;
                }
                let together = story(&mut conn, chi).await;
                let batch: Vec<StoryCounterDelta> = events
                    .iter()
                    .map(|(hours, weight)| hot(together, kind, *hours, *weight))
                    .collect();
                apply(&mut conn, &batch).await;
                for story in [single, together] {
                    let (counts, sums) = row(&mut conn, story).await.expect("a row");
                    assert_eq!(counts, [0; 6], "a hot event changes no count");
                    for (other, seen) in sums.iter().enumerate() {
                        let sum = if other == kind {
                            wanted
                        } else {
                            f64::NEG_INFINITY
                        };
                        assert!(
                            close(*seen, sum),
                            "{events:?}, kind {kind}, sum {other}: {seen} is not {sum}"
                        );
                    }
                }
            }
        }
        // Without a hot event nothing becomes hot, whatever else changes.
        let quiet = story(&mut conn, chi).await;
        apply(&mut conn, &[follower(quiet, 1), follower(quiet, 2)]).await;
        let (counts, sums) = row(&mut conn, quiet).await.expect("a row");
        assert_eq!(counts, [0, 3, 0, 0, 0, 0]);
        assert_eq!(sums, [f64::NEG_INFINITY; 5]);
    }

    /// One random change, with the numbers that a plain program adds up.
    struct Change {
        place: usize,
        counts: [i64; 6],
        hours: f64,
        weights: [f64; 5],
    }

    fn random_change(random: &mut Random) -> Change {
        let mut counts = [0; 6];
        for count in &mut counts {
            *count = i64::try_from(random.below(4)).unwrap();
        }
        let mut weights = [0.0; 5];
        for weight in &mut weights {
            if random.below(3) == 0 {
                *weight = 0.25 + random.below(200) as f64 / 7.0;
            }
        }
        Change {
            place: random.below(5),
            counts,
            hours: 9_000.0 + random.below(5_000) as f64 / 13.0,
            weights,
        }
    }

    fn delta(change: &Change, stories: &[StoryId]) -> StoryCounterDelta {
        StoryCounterDelta {
            story_id: stories[change.place],
            at: at(change.hours),
            total_reads: change.counts[0],
            follower_count: change.counts[1],
            comment_count: change.counts[2],
            rating_count: change.counts[3],
            rating_sum: change.counts[4],
            rating_sq_sum: change.counts[5],
            hot_reads: change.weights[0],
            hot_follows: change.weights[1],
            hot_comments: change.weights[2],
            hot_ratings: change.weights[3],
            hot_chapters: change.weights[4],
        }
    }

    #[tokio::test]
    async fn order_independent() {
        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        let chi = person(&mut conn, "chi", Some("Chi")).await;
        let mut random = Random::new();
        let mut changes: Vec<Change> = (0..1_000).map(|_| random_change(&mut random)).collect();
        for _ in 0..3 {
            random.shuffle(&mut changes);
            let mut stories = Vec::new();
            for _ in 0..5 {
                stories.push(story(&mut conn, chi).await);
            }
            let mut rest = changes.as_slice();
            while !rest.is_empty() {
                let size = (1 + random.below(40)).min(rest.len());
                let (group, later) = rest.split_at(size);
                let batch: Vec<StoryCounterDelta> =
                    group.iter().map(|c| delta(c, &stories)).collect();
                apply(&mut conn, &batch).await;
                rest = later;
            }
            for (place, story) in stories.iter().enumerate() {
                let own: Vec<&Change> = changes.iter().filter(|c| c.place == place).collect();
                let (counts, sums) = row(&mut conn, *story).await.expect("a row");
                for (i, seen) in counts.iter().enumerate() {
                    let wanted: i64 = own.iter().map(|c| c.counts[i]).sum();
                    assert_eq!(*seen, wanted, "count {i} of story {place}");
                }
                for (i, seen) in sums.iter().enumerate() {
                    let events: Vec<(f64, f64)> = own
                        .iter()
                        .filter(|c| c.weights[i] > 0.0)
                        .map(|c| (c.hours, c.weights[i]))
                        .collect();
                    let wanted = log_sum(&events);
                    assert!(close(*seen, wanted), "sum {i}: {seen} is not {wanted}");
                }
            }
        }
    }

    /// Applies the changes on a connection of their own, which comes back.
    fn start(
        mut conn: PgConnection,
        deltas: Vec<StoryCounterDelta>,
    ) -> tokio::task::JoinHandle<PgConnection> {
        tokio::spawn(async move {
            apply(&mut conn, &deltas).await;
            conn
        })
    }

    /// Whoever waits for a story has not yet locked a story with a higher id. Then no two
    /// batches can wait for each other.
    #[tokio::test]
    async fn locks_in_the_order_of_the_ids() {
        let t = TestDb::new().await;
        let (mut holder, mut watcher) = (beside(&t).await, beside(&t).await);
        let mut worker = beside(&t).await;
        let chi = person(&mut holder, "chi", Some("Chi")).await;
        for with_rows in [true, false] {
            for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0], [2, 0, 1]] {
                let mut ids = Vec::new();
                for _ in 0..3 {
                    ids.push(story(&mut holder, chi).await);
                }
                ids.sort();
                if with_rows {
                    let all: Vec<StoryCounterDelta> =
                        ids.iter().map(|id| follower(*id, 1)).collect();
                    apply(&mut holder, &all).await;
                }
                run(&mut holder, "begin").await;
                apply(&mut holder, &[follower(ids[0], 1)]).await;
                let batch = order.iter().map(|i| follower(ids[*i], 1)).collect();
                let work = start(worker, batch);
                until_blocked(&mut watcher, 1).await;
                // The other two are free: a third connection gets them at once.
                run(&mut watcher, "begin; set local lock_timeout = '2s'").await;
                apply(&mut watcher, &[follower(ids[1], 1), follower(ids[2], 1)]).await;
                run(&mut watcher, "rollback").await;
                run(&mut holder, "commit").await;
                worker = in_time("the waiting batch", work).await.expect("it ends");
                for (i, id) in ids.iter().enumerate() {
                    let (counts, _) = row(&mut holder, *id).await.expect("a row");
                    let wanted = 1 + i64::from(with_rows) + i64::from(i == 0);
                    assert_eq!(counts[1], wanted, "story {i}, order {order:?}");
                }
            }
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn opposite_orders_never_deadlock() {
        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        let chi = person(&mut conn, "chi", Some("Chi")).await;
        let mut stories = Vec::new();
        for _ in 0..200 {
            stories.push(story(&mut conn, chi).await);
        }
        let mut works = Vec::new();
        for reversed in [false, true] {
            let mut own = beside(&t).await;
            let mut batch: Vec<StoryCounterDelta> =
                stories.iter().map(|id| follower(*id, 1)).collect();
            if reversed {
                batch.reverse();
            }
            works.push(tokio::spawn(async move {
                for round in 0..1_000 {
                    if let Err(e) = apply_counter_deltas(&mut own, &batch).await {
                        panic!("round {round}: {e:?}");
                    }
                }
            }));
        }
        for work in works {
            tokio::time::timeout(Duration::from_secs(240), work)
                .await
                .expect("1,000 rounds end")
                .expect("no round fails");
        }
        let wrong = number(
            &mut conn,
            "select count(*) from catalog.story_counters where follower_count <> 2000",
        )
        .await;
        let all = number(&mut conn, "select count(*) from catalog.story_counters").await;
        assert_eq!((all, wrong), (200, 0));
    }

    /// The second change waits for the first one and then adds to its result.
    #[tokio::test]
    async fn two_at_once_both_count() {
        let t = TestDb::new().await;
        let (mut holder, mut watcher) = (beside(&t).await, beside(&t).await);
        let chi = person(&mut holder, "chi", Some("Chi")).await;
        for with_row in [false, true] {
            let id = story(&mut holder, chi).await;
            if with_row {
                apply(&mut holder, &[follower(id, 5)]).await;
            }
            let mut first = hot(id, 1, 9_000.0, 3.0);
            first.follower_count = 1;
            let mut second = hot(id, 1, 9_006.0, 1.0);
            second.follower_count = 2;
            run(&mut holder, "begin").await;
            apply(&mut holder, &[first]).await;
            let work = start(beside(&t).await, vec![second]);
            until_blocked(&mut watcher, 1).await;
            run(&mut holder, "commit").await;
            in_time("the second change", work).await.expect("it ends");
            let (counts, sums) = row(&mut holder, id).await.expect("a row");
            assert_eq!(counts[1], if with_row { 8 } else { 3 });
            let wanted = log_sum(&[(9_000.0, 3.0), (9_006.0, 1.0)]);
            assert!(close(sums[1], wanted), "{} is not {wanted}", sums[1]);

            let author = |change| [(chi, change)];
            run(&mut holder, "begin").await;
            change_author_followers(&mut holder, &author(1))
                .await
                .expect("the first change");
            let mut own = beside(&t).await;
            let more = [(chi, 2)];
            let work = tokio::spawn(async move { change_author_followers(&mut own, &more).await });
            until_blocked(&mut watcher, 1).await;
            run(&mut holder, "commit").await;
            in_time("the second author change", work)
                .await
                .expect("it ends")
                .expect("the second change");
        }
        let sql = "select follower_count::bigint from catalog.author_profiles";
        assert_eq!(number(&mut holder, sql).await, 6);
    }

    #[tokio::test]
    async fn never_below_zero() {
        const NAMES: [&str; 6] = [
            "total_reads",
            "follower_count",
            "comment_count",
            "rating_count",
            "rating_sum",
            "rating_sq_sum",
        ];
        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        let chi = person(&mut conn, "chi", Some("Chi")).await;
        let change = |place: usize, by: i64, name: usize| {
            let mut change = Change {
                place,
                counts: [0; 6],
                hours: 9_000.0,
                weights: [0.0; 5],
            };
            change.counts[name] = by;
            change
        };
        for (i, name) in NAMES.iter().enumerate() {
            let ids = [
                story(&mut conn, chi).await,
                story(&mut conn, chi).await,
                story(&mut conn, chi).await,
                story(&mut conn, chi).await,
            ];
            let two: Vec<StoryCounterDelta> = (0..3)
                .map(|place| delta(&change(place, 2, i), &ids))
                .collect();
            apply(&mut conn, &two).await;
            let ear = Ear::listen();
            let batch = [
                // To exactly 0, one below, and below only on the way.
                delta(&change(0, -2, i), &ids),
                delta(&change(1, -3, i), &ids),
                delta(&change(2, -3, i), &ids),
                delta(&change(2, 1, i), &ids),
                // No row yet.
                delta(&change(3, -1, i), &ids),
            ];
            apply(&mut conn, &batch).await;
            let mut wanted = vec![format!("{} {name}", ids[1]), format!("{} {name}", ids[3])];
            wanted.sort();
            assert_eq!(ear.named(Level::ERROR, "story"), wanted);
            for id in ids {
                if let Some((counts, _)) = row(&mut conn, id).await {
                    assert_eq!(counts, [0; 6], "{name}");
                }
            }
            // It counts on from 0.
            apply(&mut conn, &[delta(&change(1, 1, i), &ids)]).await;
            let (counts, _) = row(&mut conn, ids[1]).await.expect("a row");
            assert_eq!(counts[i], 1, "{name}");
            assert!(ear.taken().is_empty(), "nothing is wrong here");
        }
    }

    #[tokio::test]
    async fn author_followers() {
        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        let chi = person(&mut conn, "chi", Some("Chi Ấn")).await;
        let dung = person(&mut conn, "dung", Some("Dung")).await;
        let binh = person(&mut conn, "binh", None).await;
        let sql = "select pen_name || ' ' || follower_count from catalog.author_profiles
                   order by 1";
        let ear = Ear::listen();
        let change: &[(UserId, i32)] = &[(dung, 3), (chi, -1), (binh, 4), (chi, 2), (dung, -3)];
        change_author_followers(&mut conn, change)
            .await
            .expect("an unknown author is left out");
        assert_eq!(texts(&mut conn, sql).await, ["Chi Ấn 1", "Dung 0"]);
        assert!(ear.taken().is_empty(), "nothing falls below 0");
        change_author_followers(&mut conn, &[(chi, -2), (dung, 1)])
            .await
            .expect("it stays at 0");
        assert_eq!(texts(&mut conn, sql).await, ["Chi Ấn 0", "Dung 1"]);
        let wanted = [format!("{chi} follower_count")];
        assert_eq!(ear.named(Level::ERROR, "author"), wanted);
        change_author_followers(&mut conn, &[])
            .await
            .expect("nothing to do");

        let asked = [dung, binh, chi];
        let found = author_refs(&mut conn, &asked).await.expect("the authors");
        let found: Vec<(UserId, &str)> = found
            .iter()
            .map(|author| (author.user_id, author.pen_name.as_str()))
            .collect();
        assert_eq!(found, [(dung, "Dung"), (chi, "Chi Ấn")]);
    }

    #[tokio::test]
    async fn hidden_counts_on_and_unknown_is_left_out() {
        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        let chi = person(&mut conn, "chi", Some("Chi")).await;
        let hidden = story(&mut conn, chi).await;
        let deleted = story(&mut conn, chi).await;
        let open = story(&mut conn, chi).await;
        run(
            &mut conn,
            &format!(
                "update catalog.stories set review_state = 'hidden' where id = '{hidden}';
                 update catalog.stories set deleted_at = now() where id = '{deleted}'"
            ),
        )
        .await;
        let unknown = StoryId::new();
        let batch = [unknown, hidden, open, deleted].map(|id| follower(id, 1));
        apply(&mut conn, &batch).await;
        apply(&mut conn, &[]).await;
        for id in [hidden, open, deleted] {
            let (counts, _) = row(&mut conn, id).await.expect("a row");
            assert_eq!(counts, [0, 1, 0, 0, 0, 0]);
        }
        assert!(row(&mut conn, unknown).await.is_none());
    }

    #[tokio::test]
    async fn hot_inputs_of_visible_stories() {
        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        let chi = person(&mut conn, "chi", Some("Chi")).await;
        let none = hot_inputs(&mut conn).await.expect("no story yet");
        assert!(none.is_empty());
        let busy = story(&mut conn, chi).await;
        let new = story(&mut conn, chi).await;
        for closed in [
            "review_state = 'hidden'",
            "review_state = 'draft'",
            "deleted_at = now()",
            "published_chapter_count = 0",
        ] {
            let id = story(&mut conn, chi).await;
            apply(&mut conn, &[hot(id, 0, 9_000.0, 1.0)]).await;
            let sql = format!("update catalog.stories set {closed} where id = '{id}'");
            run(&mut conn, &sql).await;
        }
        let change = Change {
            place: 0,
            counts: [10, 20, 30, 40, 150, 600],
            hours: 9_000.0,
            weights: [1.0, 2.0, 4.0, 8.0, 16.0],
        };
        apply(&mut conn, &[delta(&change, &[busy])]).await;
        let found = hot_inputs(&mut conn).await.expect("the stories");
        let ids: Vec<StoryId> = found.iter().map(|input| input.story_id).collect();
        let mut wanted = [busy, new];
        wanted.sort();
        assert_eq!(ids, wanted, "visible ones only, sorted by id");
        for input in &found {
            let counts = [
                input.total_reads,
                input.follower_count,
                input.comment_count,
                input.rating_count,
                input.rating_sum,
            ];
            let sums = [
                input.hot_l_reads,
                input.hot_l_follows,
                input.hot_l_comments,
                input.hot_l_ratings,
                input.hot_l_chapters,
            ];
            assert_eq!(input.published_chapter_count, 3);
            let last = Timestamp::from_offset(datetime!(2027-01-14 10:00 UTC));
            assert_eq!(input.last_chapter_at, Some(last));
            if input.story_id == busy {
                assert_eq!(counts, [10, 20, 30, 40, 150]);
                for (i, sum) in sums.iter().enumerate() {
                    assert!(close(*sum, 750.0 + i as f64), "sum {i}: {sum}");
                }
            } else {
                assert_eq!(counts, [0; 5]);
                assert_eq!(sums, [f64::NEG_INFINITY; 5]);
            }
        }
    }

    /// A row that somebody else makes starts with empty sums, not with one event of 2026.
    #[tokio::test]
    async fn new_row_is_empty() {
        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        let chi = person(&mut conn, "chi", Some("Chi")).await;
        let id = story(&mut conn, chi).await;
        let sql = format!("insert into catalog.story_counters (story_id) values ('{id}')");
        run(&mut conn, &sql).await;
        let (counts, sums) = row(&mut conn, id).await.expect("a row");
        assert_eq!((counts, sums), ([0; 6], [f64::NEG_INFINITY; 5]));
    }

    #[tokio::test]
    async fn five_hundred_stories_in_time() {
        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        let chi = person(&mut conn, "chi", Some("Chi")).await;
        let mut random = Random::new();
        let mut batch = Vec::new();
        for _ in 0..500 {
            let id = story(&mut conn, chi).await;
            let mut change = random_change(&mut random);
            change.place = 0;
            batch.push(delta(&change, &[id]));
        }
        apply(&mut conn, &batch).await;
        run(&mut conn, "analyze catalog.story_counters").await;
        // A machine that is busy for a moment is no fault: three fresh attempts.
        let mut best = Duration::MAX;
        for _ in 0..3 {
            for _ in 0..5 {
                let started = Instant::now();
                apply(&mut conn, &batch).await;
                best = best.min(started.elapsed());
            }
            if best < Duration::from_millis(20) {
                break;
            }
        }
        assert!(best < Duration::from_millis(20), "500 stories: {best:?}");
        conn.close().await.expect("close");
    }
}

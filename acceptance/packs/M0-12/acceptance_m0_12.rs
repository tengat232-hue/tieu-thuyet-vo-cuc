//! Acceptance tests for M0-12 (stats: schema, read aggregator, batch flush).
//!
//! Written by a test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-12/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
//! Integration tests never skip: a missing variable fails the test.
//!
//! Required in `backend/crates/modules/stats/Cargo.toml` [dev-dependencies]:
//! catalog, kernel,
//! `platform = { path = "../../platform", features = ["testing"] }`,
//! proptest, serde_json, sqlx (features: migrate, json), time,
//! tokio (features: macros, rt, rt-multi-thread, time), uuid.
#![allow(clippy::pedantic)]

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use kernel::{ChapterId, StoryId, Timestamp, UserId};
use platform::testing::TestDb;
use platform::{ModuleDef, Registry};
use proptest::prelude::*;
use serde_json::Value;
use sqlx::{PgConnection, Row};
use stats::api::{
    Aggregator, IngestOutcome, MAX_PENDING_ENTRIES, ReadBeacon, ViewerKey, ensure_partitions,
    flush as flush_reads, vietnam_day,
};
use time::format_description::well_known::Rfc3339;
use time::macros::date;
use time::{Date, Month, OffsetDateTime};

const TEST_TIMEOUT: Duration = Duration::from_secs(30);

fn repo_root() -> PathBuf {
    std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../.."),
        PathBuf::from,
    )
}

fn load_vector(name: &str) -> Value {
    let path = repo_root().join("testdata/vectors").join(name);
    let raw = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read vector {}: {e}", path.display()));
    serde_json::from_str(&raw).expect("valid vector JSON")
}

fn parse_ts(s: &str) -> Timestamp {
    Timestamp::from_offset(OffsetDateTime::parse(s, &Rfc3339).expect("valid RFC3339 timestamp"))
}

fn parse_date(s: &str) -> Date {
    let parts: Vec<&str> = s.split('-').collect();
    let y: i32 = parts[0].parse().expect("year");
    let m: u8 = parts[1].parse().expect("month");
    let d: u8 = parts[2].parse().expect("day");
    Date::from_calendar_date(y, Month::try_from(m).unwrap(), d).expect("valid date")
}

fn viewer(tag: u64) -> ViewerKey {
    let mut b = [0u8; 16];
    b[..8].copy_from_slice(&tag.to_le_bytes());
    ViewerKey(b)
}

async fn run_with_timeout<F>(name: &str, timeout: Duration, fut: F)
where
    F: std::future::Future<Output = ()>,
{
    tokio::time::timeout(timeout, fut)
        .await
        .unwrap_or_else(|_| panic!("{name} timed out after {timeout:?}"));
}

async fn seed_story_and_chapters(
    conn: &mut PgConnection,
    author: UserId,
    story_id: StoryId,
    slug: &str,
    story_state: &str,
    story_deleted: bool,
    chapters: &[(ChapterId, Option<i32>, &str)],
) {
    let published_count = chapters.iter().filter(|c| c.2 == "published").count() as i32;
    let deleted_at = story_deleted.then(OffsetDateTime::now_utc);
    let last_at = (published_count > 0).then(OffsetDateTime::now_utc);
    sqlx::query(
        "insert into catalog.author_profiles (user_id, pen_name) \
         values ($1, $2) on conflict (user_id) do nothing",
    )
    .bind(author)
    .bind(format!("author-{author}"))
    .execute(&mut *conn)
    .await
    .expect("insert author");

    sqlx::query(
        "insert into catalog.stories ( \
            id, slug, author_id, title, review_state, published_chapter_count, \
            last_chapter_at, deleted_at \
        ) values ($1, $2, $3, $4, $5::catalog.review_state, $6, $7, $8)",
    )
    .bind(story_id)
    .bind(slug)
    .bind(author)
    .bind(slug)
    .bind(story_state)
    .bind(published_count)
    .bind(last_at)
    .bind(deleted_at)
    .execute(&mut *conn)
    .await
    .expect("insert story");

    for &(cid, num, state) in chapters {
        let pub_at = (state == "published").then(OffsetDateTime::now_utc);
        sqlx::query(
            "insert into catalog.chapters ( \
                id, story_id, number, draft_order, title, state, published_at, word_count \
            ) values ($1, $2, $3, coalesce($3, 1), 'Ch', $4::catalog.chapter_state, $5, 100)",
        )
        .bind(cid)
        .bind(story_id)
        .bind(num)
        .bind(state)
        .bind(pub_at)
        .execute(&mut *conn)
        .await
        .expect("insert chapter");
    }
}

async fn chapter_reads(conn: &mut PgConnection, cid: ChapterId, day: Date) -> Option<i32> {
    sqlx::query_scalar(
        "select reads from stats.chapter_stats_daily where chapter_id = $1 and day = $2",
    )
    .bind(cid)
    .bind(day)
    .fetch_optional(conn)
    .await
    .unwrap()
}

async fn story_reads(conn: &mut PgConnection, sid: StoryId, day: Date) -> Option<i32> {
    sqlx::query_scalar("select reads from stats.story_stats_daily where story_id = $1 and day = $2")
        .bind(sid)
        .bind(day)
        .fetch_optional(conn)
        .await
        .unwrap()
}

fn parse_partition_bounds(expr: &str) -> (Date, Date) {
    let quoted: Vec<&str> = expr.split('\'').collect();
    assert!(
        quoted.len() >= 4,
        "unexpected partition bound expression: {expr}"
    );
    (parse_date(quoted[1]), parse_date(quoted[3]))
}

async fn list_dedupe_partitions(conn: &mut PgConnection) -> Vec<(Date, Date)> {
    let rows = sqlx::query(
        "select pg_get_expr(c.relpartbound, c.oid) as bound \
         from pg_inherits i \
         join pg_class c on c.oid = i.inhrelid \
         join pg_class p on p.oid = i.inhparent \
         join pg_namespace n on n.oid = p.relnamespace \
         where n.nspname = 'stats' and p.relname = 'read_dedupe'",
    )
    .fetch_all(conn)
    .await
    .unwrap();
    rows.into_iter()
        .map(|r| parse_partition_bounds(&r.get::<String, _>("bound")))
        .collect()
}

mod aggregator {
    use super::*;

    #[test]
    fn dedupes_same_day() {
        let agg = Aggregator::new();
        let c1 = ChapterId::new();
        let c2 = ChapterId::new();
        let v1 = viewer(1);
        let v2 = viewer(2);
        let t1 = parse_ts("2026-12-20T01:00:00Z");
        let t2 = parse_ts("2026-12-20T16:59:59Z");

        assert!(agg.is_empty());
        assert_eq!(
            agg.ingest(ReadBeacon {
                chapter_id: c1,
                viewer: v1,
                at: t1,
            }),
            IngestOutcome::Accepted
        );
        assert_eq!(
            agg.ingest(ReadBeacon {
                chapter_id: c1,
                viewer: v1,
                at: t2,
            }),
            IngestOutcome::Duplicate
        );
        assert_eq!(
            agg.ingest(ReadBeacon {
                chapter_id: c1,
                viewer: v2,
                at: t1,
            }),
            IngestOutcome::Accepted
        );
        assert_eq!(
            agg.ingest(ReadBeacon {
                chapter_id: c2,
                viewer: v1,
                at: t1,
            }),
            IngestOutcome::Accepted
        );
        assert_eq!(agg.len(), 3);
        assert!(!agg.is_empty());

        let batch = agg.take();
        assert_eq!(batch.len(), 3);
        assert!(agg.is_empty());
        assert!(agg.take().is_empty());
        // After take(), the same beacon is accepted again for the new window.
        assert_eq!(
            agg.ingest(ReadBeacon {
                chapter_id: c1,
                viewer: v1,
                at: t1,
            }),
            IngestOutcome::Accepted
        );
    }

    #[test]
    fn vietnam_day_boundary() {
        let agg = Aggregator::new();
        let c1 = ChapterId::new();
        let v1 = viewer(1);
        let before = parse_ts("2026-12-20T16:59:59Z");
        let after = parse_ts("2026-12-20T17:00:00Z");

        assert_eq!(vietnam_day(before), date!(2026 - 12 - 20));
        assert_eq!(vietnam_day(after), date!(2026 - 12 - 21));

        assert_eq!(
            agg.ingest(ReadBeacon {
                chapter_id: c1,
                viewer: v1,
                at: before,
            }),
            IngestOutcome::Accepted
        );
        assert_eq!(
            agg.ingest(ReadBeacon {
                chapter_id: c1,
                viewer: v1,
                at: after,
            }),
            IngestOutcome::Accepted
        );
        let mut days: Vec<Date> = agg.take().into_iter().map(|(d, _, _)| d).collect();
        days.sort();
        assert_eq!(days, vec![date!(2026 - 12 - 20), date!(2026 - 12 - 21)]);
    }

    #[test]
    fn cap_signals_flush() {
        assert_eq!(MAX_PENDING_ENTRIES, 200_000);
        let agg = Aggregator::with_capacity(3);
        let c1 = ChapterId::new();
        let at = parse_ts("2026-12-20T10:00:00Z");

        for i in 0..3 {
            assert_eq!(
                agg.ingest(ReadBeacon {
                    chapter_id: c1,
                    viewer: viewer(i),
                    at,
                }),
                IngestOutcome::Accepted
            );
        }
        assert_eq!(agg.len(), 3);
        assert!(!agg.is_empty());
        // Duplicate at cap still reports Duplicate.
        assert_eq!(
            agg.ingest(ReadBeacon {
                chapter_id: c1,
                viewer: viewer(0),
                at,
            }),
            IngestOutcome::Duplicate
        );
        // New distinct entry at cap signals FlushNeeded without growing the set.
        assert_eq!(
            agg.ingest(ReadBeacon {
                chapter_id: c1,
                viewer: viewer(99),
                at,
            }),
            IngestOutcome::FlushNeeded
        );
        assert_eq!(agg.len(), 3);

        let drained = agg.take();
        assert_eq!(drained.len(), 3);
        assert_eq!(
            agg.ingest(ReadBeacon {
                chapter_id: c1,
                viewer: viewer(99),
                at,
            }),
            IngestOutcome::Accepted
        );
    }

    #[test]
    fn vectors_vietnam_day() {
        let vec_json = load_vector("stats.vietnam_day.json");
        let cases = vec_json["cases"].as_array().expect("cases array");
        assert!(!cases.is_empty());
        for case in cases {
            let at_str = case["at"].as_str().unwrap();
            let expected = parse_date(case["expected_day"].as_str().unwrap());
            let got = vietnam_day(parse_ts(at_str));
            assert_eq!(got, expected, "vietnam_day({at_str}) mismatch");
        }
    }
}

mod flush {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn counts_new_reads() {
        run_with_timeout("flush::counts_new_reads", TEST_TIMEOUT, async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let day = date!(2026 - 12 - 20);
            ensure_partitions(&t.db, day).await.unwrap();

            let author = UserId::new();
            let sid = StoryId::new();
            let c1 = ChapterId::new();
            let c2 = ChapterId::new();
            seed_story_and_chapters(
                &mut conn,
                author,
                sid,
                "stats-story-1",
                "approved",
                false,
                &[(c1, Some(1), "published"), (c2, Some(2), "published")],
            )
            .await;

            let batch = vec![
                (day, viewer(1), c1),
                (day, viewer(2), c1),
                (day, viewer(1), c2),
            ];
            let report = flush_reads(&t.db, batch).await.unwrap();
            assert_eq!(report.received, 3);
            assert_eq!(report.new_reads, 3);
            assert_eq!(report.dropped_unknown, 0);
            assert_eq!(chapter_reads(&mut conn, c1, day).await, Some(2));
            assert_eq!(chapter_reads(&mut conn, c2, day).await, Some(1));
            assert_eq!(story_reads(&mut conn, sid, day).await, Some(3));
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn dedupe_across_flushes() {
        run_with_timeout("flush::dedupe_across_flushes", TEST_TIMEOUT, async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let d1 = date!(2026 - 12 - 20);
            let d2 = date!(2026 - 12 - 21);
            ensure_partitions(&t.db, d1).await.unwrap();

            let author = UserId::new();
            let sid = StoryId::new();
            let c1 = ChapterId::new();
            seed_story_and_chapters(
                &mut conn,
                author,
                sid,
                "stats-dedupe-story",
                "approved",
                false,
                &[(c1, Some(1), "published")],
            )
            .await;

            let r1 = flush_reads(&t.db, vec![(d1, viewer(1), c1), (d1, viewer(2), c1)])
                .await
                .unwrap();
            assert_eq!((r1.received, r1.new_reads, r1.dropped_unknown), (2, 2, 0));

            // Exact replay adds 0.
            let r2 = flush_reads(&t.db, vec![(d1, viewer(1), c1), (d1, viewer(2), c1)])
                .await
                .unwrap();
            assert_eq!((r2.received, r2.new_reads, r2.dropped_unknown), (2, 0, 0));

            // Mix of duplicate within batch, duplicate across flushes, new viewer, and next day.
            let r3 = flush_reads(
                &t.db,
                vec![
                    (d1, viewer(1), c1),
                    (d1, viewer(3), c1),
                    (d1, viewer(3), c1),
                    (d2, viewer(1), c1),
                ],
            )
            .await
            .unwrap();
            assert_eq!((r3.received, r3.new_reads, r3.dropped_unknown), (4, 2, 0));
            assert_eq!(chapter_reads(&mut conn, c1, d1).await, Some(3));
            assert_eq!(chapter_reads(&mut conn, c1, d2).await, Some(1));
            assert_eq!(story_reads(&mut conn, sid, d1).await, Some(3));
            assert_eq!(story_reads(&mut conn, sid, d2).await, Some(1));
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn idempotent_under_redelivery() {
        run_with_timeout("flush::idempotent_under_redelivery", TEST_TIMEOUT, async {
            let t = TestDb::new().await;
            let d1 = date!(2026 - 12 - 20);
            let d2 = date!(2026 - 12 - 21);
            let missing_day = date!(2030 - 01 - 01);
            ensure_partitions(&t.db, d1).await.unwrap();

            let strategy = prop::collection::vec(
                (
                    prop::collection::vec(
                        (0u8..2, 0u64..5, 0u8..5), // (day_idx, viewer_id, ch_idx 4 = unknown)
                        0..12,
                    ),
                    any::<bool>(), // abort this batch via missing partition
                ),
                1..6,
            );
            let mut runner = proptest::test_runner::TestRunner::new(
                proptest::test_runner::Config::with_cases(12),
            );
            let case_idx = std::sync::atomic::AtomicU64::new(0);

            runner
                .run(&strategy, |ops| {
                    let rt = tokio::runtime::Handle::current();
                    let db = t.db.clone();
                    let mut conn = tokio::task::block_in_place(|| {
                        rt.block_on(async { t.db.pool().acquire().await.unwrap() })
                    });
                    let idx = case_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

                    tokio::task::block_in_place(|| {
                        rt.block_on(async {
                            let author = UserId::new();
                            let s1 = StoryId::new();
                            let s2 = StoryId::new();
                            let c = [
                                ChapterId::new(),
                                ChapterId::new(),
                                ChapterId::new(),
                                ChapterId::new(),
                            ];
                            let unknown = ChapterId::new();
                            seed_story_and_chapters(
                                &mut conn,
                                author,
                                s1,
                                &format!("prop-s1-{idx}"),
                                "approved",
                                false,
                                &[(c[0], Some(1), "published"), (c[1], Some(2), "published")],
                            )
                            .await;
                            seed_story_and_chapters(
                                &mut conn,
                                author,
                                s2,
                                &format!("prop-s2-{idx}"),
                                "approved",
                                false,
                                &[(c[2], Some(1), "published"), (c[3], Some(2), "published")],
                            )
                            .await;

                            let ch_story: HashMap<ChapterId, StoryId> =
                                [(c[0], s1), (c[1], s1), (c[2], s2), (c[3], s2)]
                                    .into_iter()
                                    .collect();
                            let mut seen: HashSet<(Date, ViewerKey, ChapterId)> = HashSet::new();

                            for (events, should_abort) in ops {
                                let mut batch: Vec<(Date, ViewerKey, ChapterId)> = events
                                    .iter()
                                    .map(|&(d_idx, v, ch_idx)| {
                                        let day = if d_idx == 0 { d1 } else { d2 };
                                        let cid = if ch_idx < 4 {
                                            c[ch_idx as usize]
                                        } else {
                                            unknown
                                        };
                                        (day, viewer(v), cid)
                                    })
                                    .collect();
                                if should_abort {
                                    batch.push((missing_day, viewer(99), c[0]));
                                    assert!(flush_reads(&db, batch).await.is_err());
                                    continue;
                                }
                                let mut expected_new = 0usize;
                                let mut expected_dropped = 0usize;
                                for &item in &batch {
                                    if !ch_story.contains_key(&item.2) {
                                        expected_dropped += 1;
                                    } else if seen.insert(item) {
                                        expected_new += 1;
                                    }
                                }
                                let report = flush_reads(&db, batch).await.unwrap();
                                assert_eq!(report.new_reads, expected_new);
                                assert_eq!(report.dropped_unknown, expected_dropped);
                            }

                            let mut exp_ch: HashMap<(ChapterId, Date), i32> = HashMap::new();
                            let mut exp_st: HashMap<(StoryId, Date), i32> = HashMap::new();
                            for &(day, _, cid) in &seen {
                                *exp_ch.entry((cid, day)).or_default() += 1;
                                *exp_st.entry((ch_story[&cid], day)).or_default() += 1;
                            }
                            for day in [d1, d2] {
                                for cid in c {
                                    let want = exp_ch.get(&(cid, day)).copied();
                                    assert_eq!(chapter_reads(&mut conn, cid, day).await, want);
                                }
                                for sid in [s1, s2] {
                                    let want = exp_st.get(&(sid, day)).copied();
                                    assert_eq!(story_reads(&mut conn, sid, day).await, want);
                                }
                            }
                        })
                    });
                    Ok(())
                })
                .unwrap();
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn drops_unknown_chapters() {
        run_with_timeout("flush::drops_unknown_chapters", TEST_TIMEOUT, async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let day = date!(2026 - 12 - 20);
            ensure_partitions(&t.db, day).await.unwrap();

            let author = UserId::new();
            let s_vis = StoryId::new();
            let s_hidden = StoryId::new();
            let s_deleted = StoryId::new();
            let c_vis = ChapterId::new();
            let c_draft = ChapterId::new();
            let c_hidden = ChapterId::new();
            let c_in_hidden_story = ChapterId::new();
            let c_in_deleted_story = ChapterId::new();
            let c_missing = ChapterId::new();

            seed_story_and_chapters(
                &mut conn,
                author,
                s_vis,
                "drop-vis",
                "approved",
                false,
                &[
                    (c_vis, Some(1), "published"),
                    (c_draft, None, "draft"),
                    (c_hidden, Some(2), "hidden"),
                ],
            )
            .await;
            seed_story_and_chapters(
                &mut conn,
                author,
                s_hidden,
                "drop-hidden",
                "hidden",
                false,
                &[(c_in_hidden_story, Some(1), "published")],
            )
            .await;
            seed_story_and_chapters(
                &mut conn,
                author,
                s_deleted,
                "drop-deleted",
                "approved",
                true,
                &[(c_in_deleted_story, Some(1), "published")],
            )
            .await;

            let report = flush_reads(
                &t.db,
                vec![
                    (day, viewer(1), c_vis),
                    (day, viewer(1), c_draft),
                    (day, viewer(1), c_hidden),
                    (day, viewer(1), c_in_hidden_story),
                    (day, viewer(1), c_in_deleted_story),
                    (day, viewer(1), c_missing),
                ],
            )
            .await
            .unwrap();
            assert_eq!(report.received, 6);
            assert_eq!(report.new_reads, 1);
            assert_eq!(report.dropped_unknown, 5);
            assert_eq!(chapter_reads(&mut conn, c_vis, day).await, Some(1));
            assert_eq!(chapter_reads(&mut conn, c_draft, day).await, None);
            assert_eq!(chapter_reads(&mut conn, c_hidden, day).await, None);
            assert_eq!(chapter_reads(&mut conn, c_in_hidden_story, day).await, None);
            assert_eq!(
                chapter_reads(&mut conn, c_in_deleted_story, day).await,
                None
            );
            assert_eq!(chapter_reads(&mut conn, c_missing, day).await, None);
            assert_eq!(story_reads(&mut conn, s_vis, day).await, Some(1));
            assert_eq!(story_reads(&mut conn, s_hidden, day).await, None);
            assert_eq!(story_reads(&mut conn, s_deleted, day).await, None);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn story_and_chapter_daily_agree() {
        run_with_timeout(
            "flush::story_and_chapter_daily_agree",
            TEST_TIMEOUT,
            async {
                let t = TestDb::new().await;
                let mut conn = t.db.pool().acquire().await.unwrap();
                let d1 = date!(2026 - 12 - 20);
                let d2 = date!(2026 - 12 - 21);
                ensure_partitions(&t.db, d1).await.unwrap();

                let author = UserId::new();
                let s1 = StoryId::new();
                let s2 = StoryId::new();
                let c1 = ChapterId::new();
                let c2 = ChapterId::new();
                let c3 = ChapterId::new();
                seed_story_and_chapters(
                    &mut conn,
                    author,
                    s1,
                    "agree-s1",
                    "approved",
                    false,
                    &[(c1, Some(1), "published"), (c2, Some(2), "published")],
                )
                .await;
                seed_story_and_chapters(
                    &mut conn,
                    author,
                    s2,
                    "agree-s2",
                    "approved",
                    false,
                    &[(c3, Some(1), "published")],
                )
                .await;

                flush_reads(
                    &t.db,
                    vec![
                        (d1, viewer(1), c1),
                        (d1, viewer(2), c1),
                        (d1, viewer(1), c2),
                        (d1, viewer(3), c3),
                        (d2, viewer(1), c1),
                        (d2, viewer(2), c2),
                    ],
                )
                .await
                .unwrap();
                flush_reads(&t.db, vec![(d1, viewer(4), c2), (d1, viewer(1), c1)])
                    .await
                    .unwrap();

                for (sid, chs) in [(s1, vec![c1, c2]), (s2, vec![c3])] {
                    for day in [d1, d2] {
                        let mut sum = 0i32;
                        for cid in &chs {
                            sum += chapter_reads(&mut conn, *cid, day).await.unwrap_or(0);
                        }
                        let st = story_reads(&mut conn, sid, day).await.unwrap_or(0);
                        assert_eq!(st, sum, "story {sid} day {day} mismatch");
                    }
                }
            },
        )
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn rollback_keeps_counts() {
        run_with_timeout("flush::rollback_keeps_counts", TEST_TIMEOUT, async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let day = date!(2026 - 12 - 20);
            ensure_partitions(&t.db, day).await.unwrap();

            let author = UserId::new();
            let sid = StoryId::new();
            let c1 = ChapterId::new();
            seed_story_and_chapters(
                &mut conn,
                author,
                sid,
                "rollback-story",
                "approved",
                false,
                &[(c1, Some(1), "published")],
            )
            .await;

            flush_reads(&t.db, vec![(day, viewer(1), c1), (day, viewer(2), c1)])
                .await
                .unwrap();

            // Inject a date with no partition (2030-01-01) alongside a valid new read.
            let res = flush_reads(
                &t.db,
                vec![(day, viewer(3), c1), (date!(2030 - 01 - 01), viewer(4), c1)],
            )
            .await;
            assert!(res.is_err(), "missing partition must fail the flush");

            assert_eq!(chapter_reads(&mut conn, c1, day).await, Some(2));
            assert_eq!(story_reads(&mut conn, sid, day).await, Some(2));
            let dedupe_count: i64 =
                sqlx::query_scalar("select count(*) from stats.read_dedupe where chapter_id = $1")
                    .bind(c1)
                    .fetch_one(&mut *conn)
                    .await
                    .unwrap();
            assert_eq!(dedupe_count, 2);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn vectors_dedupe_scenario() {
        run_with_timeout("flush::vectors_dedupe_scenario", TEST_TIMEOUT, async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            ensure_partitions(&t.db, date!(2026 - 12 - 20))
                .await
                .unwrap();

            let vec_json = load_vector("stats.dedupe_scenario.json");
            let author = UserId::new();
            let mut stories: HashMap<String, StoryId> = HashMap::new();
            let mut chapters: HashMap<String, ChapterId> = HashMap::new();
            type ChapterSeed = (ChapterId, Option<i32>, &'static str);
            let mut story_chapters: HashMap<StoryId, Vec<ChapterSeed>> = HashMap::new();
            for (ch_name, st_val) in vec_json["fixtures"]["chapters"].as_object().unwrap() {
                let st_name = st_val.as_str().unwrap().to_owned();
                let sid = *stories.entry(st_name).or_default();
                let cid = ChapterId::new();
                chapters.insert(ch_name.clone(), cid);
                let entry = story_chapters.entry(sid).or_default();
                let num = (entry.len() + 1) as i32;
                entry.push((cid, Some(num), "published"));
            }
            for (st_name, sid) in &stories {
                seed_story_and_chapters(
                    &mut conn,
                    author,
                    *sid,
                    &format!("vec-{st_name}"),
                    "approved",
                    false,
                    &story_chapters[sid],
                )
                .await;
            }
            for unk in vec_json["fixtures"]["unknown"].as_array().unwrap() {
                chapters.insert(unk.as_str().unwrap().to_owned(), ChapterId::new());
            }

            let mut viewers: HashMap<String, ViewerKey> = HashMap::new();
            let mut next_v = 1u64;
            let agg = Aggregator::new();
            let mut outcomes = Vec::new();
            let mut dropped_total = 0usize;

            for ev in vec_json["events"].as_array().unwrap() {
                if ev.as_str() == Some("FLUSH") {
                    let report = flush_reads(&t.db, agg.take()).await.unwrap();
                    dropped_total += report.dropped_unknown;
                    outcomes.push("flushed".to_owned());
                    continue;
                }
                let ch_name = ev["chapter"].as_str().unwrap();
                let v_name = ev["viewer"].as_str().unwrap();
                let at = parse_ts(ev["at"].as_str().unwrap());
                let vk = *viewers.entry(v_name.to_owned()).or_insert_with(|| {
                    let k = viewer(next_v);
                    next_v += 1;
                    k
                });
                let out = agg.ingest(ReadBeacon {
                    chapter_id: chapters[ch_name],
                    viewer: vk,
                    at,
                });
                let label = match out {
                    IngestOutcome::Accepted => "accepted",
                    IngestOutcome::Duplicate => "duplicate",
                    IngestOutcome::FlushNeeded => "flush_needed",
                };
                outcomes.push(label.to_owned());
            }

            let expected_outcomes: Vec<String> = vec_json["expected_outcomes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().to_owned())
                .collect();
            assert_eq!(outcomes, expected_outcomes);
            assert_eq!(
                dropped_total,
                vec_json["expected_dropped_unknown"].as_u64().unwrap() as usize
            );
            for (key, want_val) in vec_json["expected_chapter_reads"].as_object().unwrap() {
                let (ch_name, day_str) = key.split_once('|').unwrap();
                let cid = chapters[ch_name];
                let day = parse_date(day_str);
                let want = want_val.as_i64().unwrap() as i32;
                assert_eq!(
                    chapter_reads(&mut conn, cid, day).await,
                    Some(want),
                    "chapter reads mismatch for {key}"
                );
            }
        })
        .await;
    }
}

mod partition {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn ensure_and_drop() {
        run_with_timeout("partition::ensure_and_drop", TEST_TIMEOUT, async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let today = date!(2026 - 12 - 20);

            // Seed old partitions: 2026-12-17 (age 3 -> drop) and 2026-12-18 (age 2 -> keep).
            sqlx::query(
                "create table stats.read_dedupe_old_drop partition of stats.read_dedupe \
                 for values from ('2026-12-17') to ('2026-12-18')",
            )
            .execute(&mut *conn)
            .await
            .unwrap();
            sqlx::query(
                "create table stats.read_dedupe_keep_2d partition of stats.read_dedupe \
                 for values from ('2026-12-18') to ('2026-12-19')",
            )
            .execute(&mut *conn)
            .await
            .unwrap();

            ensure_partitions(&t.db, today).await.unwrap();
            // Idempotent second call.
            ensure_partitions(&t.db, today).await.unwrap();

            let parts = list_dedupe_partitions(&mut conn).await;
            for expected_day in [
                date!(2026 - 12 - 18),
                date!(2026 - 12 - 20),
                date!(2026 - 12 - 21),
                date!(2026 - 12 - 22),
            ] {
                let next_day = expected_day.next_day().unwrap();
                assert!(
                    parts.contains(&(expected_day, next_day)),
                    "missing partition [{expected_day}, {next_day}): {parts:?}"
                );
            }
            assert!(
                !parts.contains(&(date!(2026 - 12 - 17), date!(2026 - 12 - 18))),
                "partition older than 2 days must be dropped: {parts:?}"
            );
        })
        .await;
    }
}

mod bench {
    use super::*;

    #[test]
    fn ingest_median_under_2us() {
        let agg = Aggregator::new();
        let c1 = ChapterId::new();
        let at = parse_ts("2026-12-20T10:00:00Z");

        let mut samples = Vec::with_capacity(5);
        for round in 0..5u64 {
            let start = Instant::now();
            for i in 0..10_000u64 {
                let _ = agg.ingest(ReadBeacon {
                    chapter_id: c1,
                    viewer: viewer(round * 10_000 + i),
                    at,
                });
            }
            let elapsed = start.elapsed();
            samples.push(elapsed.as_nanos() as f64 / 10_000.0);
            let _ = agg.take();
        }
        samples.sort_by(f64::total_cmp);
        let median_ns = samples[2];
        // cargo test runs unoptimized in CI; enforce < 2 us in release builds and
        // a generous 10 us ceiling in debug builds (plus O(1) scaling below).
        let limit_ns = if cfg!(debug_assertions) {
            10_000.0
        } else {
            2_000.0
        };
        assert!(
            median_ns < limit_ns,
            "ingest median {median_ns:.1} ns exceeded {limit_ns:.0} ns (samples={samples:?})"
        );

        let best_of_5 = |count: u64| {
            let mut best = Duration::MAX;
            for r in 0..5u64 {
                let start = Instant::now();
                for i in 0..count {
                    let _ = agg.ingest(ReadBeacon {
                        chapter_id: c1,
                        viewer: viewer(r * 100_000 + i),
                        at,
                    });
                }
                best = best.min(start.elapsed());
                let _ = agg.take();
            }
            best
        };
        let t1 = best_of_5(1_000).as_nanos().max(1);
        let t8 = best_of_5(8_000).as_nanos();
        assert!(
            t8 <= t1 * 24,
            "ingest 8x scaling exceeded 24x: 1k={t1}ns, 8k={t8}ns"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn flush_100k_under_2s() {
        run_with_timeout(
            "bench::flush_100k_under_2s",
            Duration::from_secs(60),
            async {
                let t = TestDb::new().await;
                let mut conn = t.db.pool().acquire().await.unwrap();
                let day = date!(2026 - 12 - 20);
                ensure_partitions(&t.db, day).await.unwrap();

                let author = UserId::new();
                let sid = StoryId::new();
                let chapters: Vec<(ChapterId, Option<i32>, &'static str)> = (1..=50)
                    .map(|n| (ChapterId::new(), Some(n), "published"))
                    .collect();
                seed_story_and_chapters(
                    &mut conn,
                    author,
                    sid,
                    "bench-100k",
                    "approved",
                    false,
                    &chapters,
                )
                .await;

                let mut batch = Vec::with_capacity(100_000);
                for v in 0..2_000u64 {
                    for &(cid, _, _) in &chapters {
                        batch.push((day, viewer(v), cid));
                    }
                }
                let start = Instant::now();
                let report = flush_reads(&t.db, batch).await.unwrap();
                let elapsed = start.elapsed();
                assert_eq!(report.received, 100_000);
                assert_eq!(report.new_reads, 100_000);
                assert_eq!(report.dropped_unknown, 0);
                assert!(
                    elapsed < Duration::from_secs(2),
                    "flushing 100k beacons took {elapsed:?} (limit 2s)"
                );
            },
        )
        .await;
    }
}

mod module {
    use super::*;

    #[test]
    fn definition() {
        const STATS_MOD: ModuleDef = stats::module();
        assert_eq!(STATS_MOD.name, "stats");
        assert!(STATS_MOD.subscriptions.is_empty());
        // M0-31 adds stats.bad_beacon and stats.bad_origin; do not assert empty.
        assert!(
            STATS_MOD.jobs.iter().any(|j| j.kind == "stats.partition"),
            "missing stats.partition job handler"
        );
        assert!(
            STATS_MOD
                .schedules
                .iter()
                .any(|s| s.kind == "stats.partition" && s.cron_utc == Some("5 17 * * *")),
            "missing daily 17:05 UTC schedule for stats.partition"
        );
        assert!(Registry::build(&[STATS_MOD]).is_ok());
    }
}

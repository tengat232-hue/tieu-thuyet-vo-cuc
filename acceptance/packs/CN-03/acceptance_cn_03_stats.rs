//! Acceptance tests for CN-03 (partitions by day, daily numbers) and, in
//! `support/cn03_migration.rs`, the migrations 0017 to 0021.
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/CN-03/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` with a role that may create roles and databases.
#![allow(clippy::pedantic)]

#[path = "support/cn03_migration.rs"]
mod migration;
#[path = "support/cn03_support.rs"]
mod support;

use std::collections::BTreeMap;

use kernel::{ChapterId, StoryId, Timestamp};
use sqlx::PgConnection;
use stats::api::{
    self, Aggregator, DayRange, IngestOutcome, ReadBeacon, Sample, SampleKey, StoryDaily,
    ViewerKey, ensure_partitions, flush, vietnam_day,
};
use support::{ProductionDb, Random, run, user};
use time::macros::{date, datetime};
use time::{Date, Duration, OffsetDateTime};
use uuid::Uuid;

mod partitions {
    use super::*;

    /// The days for which this table has a partition, each exactly one day long.
    async fn days(conn: &mut PgConnection, table: &str) -> Vec<Date> {
        let sql = "
            select b[1]::date, b[2]::date - b[1]::date
            from pg_inherits i join pg_class c on c.oid = i.inhrelid,
                 regexp_match(pg_get_expr(c.relpartbound, c.oid),
                     $$FROM \\('([0-9-]+)'\\) TO \\('([0-9-]+)'\\)$$) b
            where i.inhparent = $1::regclass order by 1";
        let rows: Vec<(Date, i32)> = sqlx::query_as(sql)
            .bind(table)
            .fetch_all(conn)
            .await
            .unwrap_or_else(|e| panic!("partitions of {table}: {e}"));
        assert!(rows.iter().all(|(_, length)| *length == 1), "{rows:?}");
        rows.into_iter().map(|(day, _)| day).collect()
    }

    async fn dates(conn: &mut PgConnection, sql: &str) -> Vec<Date> {
        sqlx::query_scalar(sql)
            .fetch_all(conn)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"))
    }

    /// Counts one reading at this moment, from the beacon to the database.
    async fn read(app: &platform::Db, chapter: ChapterId, at: OffsetDateTime, viewer: u8) {
        let aggregator = Aggregator::new();
        let beacon = ReadBeacon {
            chapter_id: chapter,
            viewer: ViewerKey([viewer; 16]),
            at: Timestamp::from_offset(at),
        };
        assert_eq!(aggregator.ingest(beacon), IngestOutcome::Accepted);
        let report = flush(app, aggregator.take())
            .await
            .unwrap_or_else(|e| panic!("a read at {at} is refused: {e:?}"));
        assert_eq!(report.new_reads, 1, "{at}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn ahead_and_dropped() {
        let db = ProductionDb::new().await;
        let mut root = db.connect("vocuc_migrator").await;
        let chi = user(&mut root, "chi").await;
        let (_, chapter) = support::story(&mut root, chi, "truyen-1").await;
        let mut conn = db.connect("vocuc_app").await;
        let app = db.app().await;

        // The job runs each day at 17:05 UTC; then 5 days without it; then again.
        let mut clock = datetime!(2027-01-15 17:05 UTC);
        let (mut reads, mut keys) = (Vec::new(), Vec::new());
        let mut made: BTreeMap<&str, Vec<Date>> = BTreeMap::new();
        for step in 0..20 {
            let today = vietnam_day(Timestamp::from_offset(clock));
            assert_eq!(today, clock.date().next_day().unwrap(), "after 17:00 UTC");
            // Twice, as two servers may do it at the same moment.
            ensure_partitions(&app, today).await.unwrap();
            ensure_partitions(&app, today).await.unwrap();

            for (table, ahead) in [("stats.prefix_reads", 3), ("stats.read_dedupe", 2)] {
                let all = made.entry(table).or_default();
                all.extend((0..=ahead).map(|days| today + Duration::days(days)));
                all.sort_unstable();
                all.dedup();
                all.retain(|day| *day >= today - Duration::days(2));
                assert_eq!(days(&mut conn, table).await, *all, "{table} on {today}");
            }
            // The rows and the key of a day go together with its partition.
            for (table, wanted) in [("prefix_reads", &mut reads), ("day_keys", &mut keys)] {
                wanted.retain(|day| *day >= today - Duration::days(2));
                let sql = format!("select day from stats.{table} order by day");
                assert_eq!(dates(&mut conn, &sql).await, *wanted, "{table} on {today}");
            }

            // The program of the day: a key, a read by prefix, and one at each side of 17:00.
            let sql = format!(
                "insert into stats.day_keys (day, key) values ('{today}', '\\x{}');
                 insert into stats.prefix_reads (day, story_id, prefix, reads)
                     values ('{today}', '{}', '\\x0102030405060708', 1)",
                "ab".repeat(32),
                Uuid::now_v7()
            );
            run(&mut conn, &sql).await;
            reads.push(today);
            keys.push(today);
            let evening = clock.replace_time(time::Time::MIDNIGHT) + Duration::hours(41);
            for (at, day, viewer) in [
                (evening - Duration::seconds(1), today, 1),
                (evening, today.next_day().unwrap(), 2),
            ] {
                let sql = format!(
                    "select coalesce(sum(reads), 0) from stats.chapter_stats_daily
                     where chapter_id = '{chapter}' and day = '{day}'"
                );
                let count = async |conn: &mut PgConnection| -> i64 {
                    sqlx::query_scalar(&sql).fetch_one(conn).await.unwrap()
                };
                let before = count(&mut conn).await;
                read(&app, chapter, at, viewer).await;
                assert_eq!(count(&mut conn).await, before + 1, "{at} is on {day}");
            }
            clock += Duration::days(if step == 9 { 6 } else { 1 });
        }

        // The program itself still has no right to make or drop a table.
        for sql in [
            "create table stats.acc_mine (id int)",
            "drop table stats.prefix_reads",
        ] {
            support::refused(&mut conn, "42501", sql).await;
        }
        app.pool().close().await;
        drop((root, conn));
        db.drop().await;
    }
}

mod daily_numbers {
    use super::*;

    const FIRST: Date = date!(2027 - 01 - 01);

    #[tokio::test]
    async fn ranges_and_sums() {
        let db = ProductionDb::new().await;
        let mut conn = db.connect("vocuc_app").await;
        let mut random = Random::new();
        let list: Vec<StoryId> = (0..12).map(|_| StoryId::from_uuid(random.uuid())).collect();
        // About half of the days of each story have a row; the trusted number ends in .5
        // or .0, so that sums are exact.
        let mut rows: BTreeMap<(StoryId, Date), StoryDaily> = BTreeMap::new();
        for story in &list {
            for offset in 0..40 {
                if random.below(2) == 0 {
                    continue;
                }
                let day = FIRST + Duration::days(offset);
                let mut number = || random.below(5) as u32;
                let row = StoryDaily {
                    story: *story,
                    day,
                    reads: number(),
                    follows: number(),
                    comments: number(),
                    ratings: number(),
                    trusted_reads: f64::from(number()) / 2.0,
                };
                sqlx::query(
                    "insert into stats.story_stats_daily (story_id, day, reads, new_follows,
                         new_comments, new_ratings, trusted_reads)
                     values ($1, $2, $3, $4, $5, $6, $7)",
                )
                .bind(story)
                .bind(day)
                .bind(row.reads as i32)
                .bind(row.follows as i32)
                .bind(row.comments as i32)
                .bind(row.ratings as i32)
                .bind(row.trusted_reads)
                .execute(&mut conn)
                .await
                .unwrap();
                rows.insert((*story, day), row);
            }
        }

        for (from, to) in [(0, 39), (10, 10), (5, 20), (38, 60), (50, 60)] {
            let range = DayRange {
                from: FIRST + Duration::days(from),
                to: FIRST + Duration::days(to),
            };
            let asked = &list[..7];
            let got = api::daily_story_stats(&mut conn, asked, range)
                .await
                .unwrap();
            let within = |day: Date| day >= range.from && day <= range.to;
            let wanted: Vec<&StoryDaily> = rows
                .values()
                .filter(|row| asked.contains(&row.story) && within(row.day))
                .collect();
            assert_eq!(
                got.iter().collect::<Vec<_>>(),
                wanted,
                "days {from} to {to}"
            );

            let got = api::trusted_reads(&mut conn, range).await.unwrap();
            let mut sums: BTreeMap<StoryId, f64> = BTreeMap::new();
            for row in rows.values().filter(|row| within(row.day)) {
                *sums.entry(row.story).or_default() += row.trusted_reads;
            }
            sums.retain(|_, sum| *sum > 0.0);
            let wanted: Vec<(StoryId, f64)> = sums.into_iter().collect();
            assert_eq!(got, wanted, "days {from} to {to}");
        }
        let all = DayRange {
            from: FIRST,
            to: FIRST + Duration::days(60),
        };
        let none = api::daily_story_stats(&mut conn, &[], all).await.unwrap();
        assert!(none.is_empty());
        drop(conn);
        db.drop().await;
    }

    #[tokio::test]
    async fn samples_of_one_key() {
        let db = ProductionDb::new().await;
        let mut conn = db.connect("vocuc_app").await;
        run(
            &mut conn,
            "insert into stats.metrics_samples (key, at, value)
             select 'readers_online', timestamptz '2027-01-15 10:00Z' + n * interval '5 min', n
             from generate_series(0, 20) n order by random();
             insert into stats.metrics_samples (key, at, value)
             values ('acc_other', '2027-01-15 11:00Z', 999)",
        )
        .await;
        let start = datetime!(2027-01-15 10:00 UTC);
        for (from, first) in [
            (start, 0),
            (start + Duration::minutes(50), 10),
            (
                start + Duration::minutes(50) + Duration::microseconds(1),
                11,
            ),
            (start + Duration::minutes(101), 21),
        ] {
            let from = Timestamp::from_offset(from);
            let got: Vec<Sample> = api::samples(&mut conn, SampleKey::ReadersOnline, from)
                .await
                .unwrap();
            let wanted: Vec<Sample> = (first..=20)
                .map(|n| Sample {
                    at: Timestamp::from_offset(start + Duration::minutes(5 * n)),
                    value: n as f64,
                })
                .collect();
            assert_eq!(got, wanted, "from number {first} on");
        }
        drop(conn);
        db.drop().await;
    }
}

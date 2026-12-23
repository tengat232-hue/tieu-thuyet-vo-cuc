//! `flush` writes the rows of every statement in key order, across chunks (M0-12a).
//!
//! The tables are new, so the physical row order (`ctid`) is the order in which the rows
//! were written and locked. This finds a wrong order without waiting for a deadlock.

use kernel::ChapterId;
use platform::testing::TestDb;
use stats::api::{ViewerKey, ensure_partitions, flush};
use time::macros::date;
use uuid::Uuid;

/// Two days with 21 viewers of 300 chapters: 12,600 rows, so three chunks, and a chunk
/// border inside a day.
#[tokio::test]
async fn rows_are_written_in_key_order_across_chunks() {
    let t = TestDb::new().await;
    let days = [date!(2026 - 12 - 20), date!(2026 - 12 - 21)];
    ensure_partitions(&t.db, days[0]).await.unwrap();
    for sql in [
        "insert into catalog.author_profiles (user_id, pen_name)
         values ('00000000-0000-7000-8000-000000000001', 'tac-gia')",
        "insert into catalog.stories (id, slug, author_id, title, review_state,
             published_chapter_count, last_chapter_at)
         select gen_random_uuid(), 'truyen-' || n, '00000000-0000-7000-8000-000000000001',
             'Truyện ' || n, 'approved', 10, now()
         from generate_series(1, 30) n",
        "insert into catalog.chapters (id, story_id, number, draft_order, title, state,
             published_at, word_count)
         select gen_random_uuid(), s.id, n, n, 'Chương ' || n, 'published', now(), 100
         from catalog.stories s, generate_series(1, 10) n",
    ] {
        sqlx::query(sql).execute(t.db.pool()).await.unwrap();
    }
    let chapters: Vec<Uuid> =
        sqlx::query_scalar("select id from catalog.chapters order by id desc")
            .fetch_all(t.db.pool())
            .await
            .unwrap();

    // The exact opposite of the key order.
    let mut batch = Vec::new();
    for day in days.into_iter().rev() {
        for viewer in (0..21).rev() {
            for chapter in &chapters {
                batch.push((day, ViewerKey([viewer; 16]), ChapterId::from_uuid(*chapter)));
            }
        }
    }
    let report = flush(&t.db, batch).await.unwrap();
    assert_eq!((report.new_reads, report.dropped_unknown), (12_600, 0));

    for (table, key, rows) in [
        (
            "read_dedupe_2026_12_20",
            "(day, viewer_key, chapter_id)",
            6_300,
        ),
        (
            "read_dedupe_2026_12_21",
            "(day, viewer_key, chapter_id)",
            6_300,
        ),
        ("chapter_stats_daily", "(chapter_id, day)", 600),
        ("story_stats_daily", "(story_id, day)", 60),
    ] {
        let found: (i64, i64) = sqlx::query_as(&format!(
            "select count(*), count(*) filter (where not in_order) from (
                 select coalesce({key} > lag({key}) over (order by ctid), true) as in_order
                 from stats.{table}
             ) as written"
        ))
        .fetch_one(t.db.pool())
        .await
        .unwrap();
        assert_eq!(found, (rows, 0), "{table}: rows, rows out of order");
    }
}

//! A measurement for the proof of the CT-01 pack, never merged. What do a reader and a writer
//! wait for in `migration::on_seeded_database` of CN-02: a migration, or only the machine?
#![allow(clippy::pedantic, dead_code)]

#[path = "support/cn02_support.rs"]
mod support;

use std::io::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use sqlx::PgConnection;
use support::{ProductionDb, run};

const FILL: &str = "
    insert into catalog.author_profiles (user_id, pen_name)
    select md5('author' || a)::uuid, 'Mộc Lan ' || a from generate_series(0, 9) a;

    insert into catalog.stories (id, slug, author_id, title, synopsis, review_state,
        published_chapter_count, word_count, first_published_at, last_chapter_at)
    select md5('story' || s)::uuid, 'truyen-' || s, md5('author' || s % 10)::uuid,
        case s % 3 when 0 then normalize('Kiếm Tôn Vô Cực ' || s, NFD)
                   when 1 then 'Kiếm Tôn Vô Cực ' || s
                   else '🐉 <script>' || s end,
        'Một câu chuyện dài.', 'approved', 100, 60000,
        timestamptz '2026-12-01 00:00Z', timestamptz '2026-12-20 00:00Z' + s * interval '1 min'
    from generate_series(1, 200) s;

    insert into catalog.chapters (id, story_id, number, title, state, published_at,
        current_revision_id, word_count)
    select md5('chapter' || s || '-' || n)::uuid, md5('story' || s)::uuid, n, 'Hồi ' || n,
        'published', timestamptz '2026-12-01 00:00Z' + n * interval '1 hour',
        md5('revision' || s || '-' || n)::uuid, 600
    from generate_series(1, 200) s, generate_series(1, 100) n;

    insert into catalog.chapter_revisions (id, chapter_id, revision_no, content, word_count,
        created_by)
    select md5('revision' || s || '-' || n)::uuid, md5('chapter' || s || '-' || n)::uuid, 1,
        jsonb_build_object('version', 1, 'blocks', (
            select jsonb_agg(jsonb_build_object('id', 'p' || p, 'type', 'paragraph', 'marks',
                '[]'::jsonb, 'text', 'Đoạn ' || repeat(md5(s || '-' || n || '-' || p) || ' ', 30)))
            from generate_series(1, 3) p)),
        600, md5('author' || s % 10)::uuid
    from generate_series(1, 200) s, generate_series(1, 100) n";

const READ: &str = "
    select count(*) from catalog.chapters c join catalog.stories s on s.id = c.story_id
    where s.id = md5('story1')::uuid";

const WRITE: &str = "
    insert into stats.story_stats_daily (story_id, day, reads)
    values (md5('story1')::uuid, '2026-12-27', 1)
    on conflict (story_id, day) do update set reads = stats.story_stats_daily.reads + 1";

/// The longest time that one run of `sql` took.
async fn longest(mut conn: PgConnection, sql: &'static str, stop: Arc<AtomicBool>) -> Duration {
    let mut most = Duration::ZERO;
    while !stop.load(Ordering::SeqCst) {
        let begin = Instant::now();
        let done = sqlx::query(sql).execute(&mut conn).await;
        done.expect("a statement");
        most = most.max(begin.elapsed());
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    most
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lock_times() {
    for round in 0..10 {
        let db = ProductionDb::stopped_at(6).await;
        let mut root = db.connect("vocuc_migrator").await;
        run(&mut root, FILL).await;
        run(&mut root, "analyze").await;
        let mut waits = Vec::new();
        for migrate in [false, true] {
            let stop = Arc::new(AtomicBool::new(false));
            let reader = db.connect("vocuc_app").await;
            let writer = db.connect("vocuc_app").await;
            let reader = tokio::spawn(longest(reader, READ, stop.clone()));
            let writer = tokio::spawn(longest(writer, WRITE, stop.clone()));
            let begin = Instant::now();
            if migrate {
                db.migrate().await;
            } else {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            let took = begin.elapsed();
            stop.store(true, Ordering::SeqCst);
            waits.push((took, reader.await.unwrap(), writer.await.unwrap()));
        }
        let each: Vec<(i64, i64)> = sqlx::query_as(
            "select version, execution_time / 1000 from _sqlx_migrations where version > 6
             order by version",
        )
        .fetch_all(&mut root)
        .await
        .unwrap();
        // Not `eprintln!`: the output of a test that passes is not shown.
        writeln!(
            std::io::stderr(),
            "LOCKTIMES round {round} idle(took,read,write) {:?} migrate {:?} us {each:?}",
            waits[0],
            waits[1]
        )
        .unwrap();
        drop(root);
        db.drop().await;
    }
}

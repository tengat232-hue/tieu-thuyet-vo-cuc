//! Acceptance tests for CN-02 (migrations 0015 and 0016 on a database that is in use).
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/CN-02/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` with a role that may create roles and databases.
#![allow(clippy::pedantic)]

#[path = "support/cn02_support.rs"]
mod support;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use kernel::StoryId;
use serde_json::{Value, json};
use sqlx::PgConnection;
use support::{Notices, ProductionDb, run};
use tokio::sync::Barrier;
use uuid::Uuid;

/// The last migration of v0.1.0.
const V0_1_0: i64 = 6;
const STORIES: i32 = 200;
const CHAPTERS: i32 = 20_000;

/// 200 stories with 100 chapters each, about 3 KB of text per chapter, written as the
/// program of v0.1.0 leaves them.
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

/// How v0.1.0 reads a chapter.
const OLD_CHAPTER: &str = "
    select r.content
    from catalog.chapters c
    join catalog.stories s on s.id = c.story_id
    join catalog.chapter_revisions r on r.id = c.current_revision_id
    where c.story_id = $1 and c.number = $2 and c.state = 'published'
      and s.review_state = 'approved' and s.published_chapter_count > 0 and s.deleted_at is null";

/// How v0.1.0 lists the chapters of a story and names its author.
const OLD_STORY: &str = "
    select s.id, s.slug::text as slug, s.title, s.synopsis, s.author_id,
        a.pen_name::text as pen_name, s.progress::text, s.published_chapter_count,
        s.word_count, s.last_chapter_at,
        (select count(*) from catalog.chapters c where c.story_id = s.id
            and c.state = 'published') as chapters
    from catalog.stories s join catalog.author_profiles a on a.user_id = s.author_id
    where s.slug = $1::citext and s.review_state = 'approved'
      and s.published_chapter_count > 0 and s.deleted_at is null";

/// How v0.1.0 counts a reading.
const OLD_READ: &str = "
    insert into stats.story_stats_daily (story_id, day, reads) values ($1, '2026-12-27', 1)
    on conflict (story_id, day) do update
    set reads = stats.story_stats_daily.reads + excluded.reads";

/// How `add-story` of v0.1.0 writes a new author, story, revision and chapter.
const OLD_ADD_STORY: &str = "
    insert into catalog.author_profiles (user_id, pen_name, created_at)
    values (md5('author new')::uuid, 'Nguyễn Du', now()) on conflict (pen_name) do nothing;
    insert into catalog.stories
        (id, slug, author_id, title, synopsis, review_state, first_published_at, created_at)
    values (md5('story new')::uuid, 'truyen-kieu', md5('author new')::uuid, 'Truyện Kiều', '',
        'approved', now(), now()) on conflict (slug) do nothing;
    insert into catalog.chapters
        (id, story_id, number, title, state, published_at, current_revision_id, word_count)
    values (md5('chapter new')::uuid, md5('story new')::uuid, 1, 'Hồi 1', 'published', now(),
        md5('revision new')::uuid, 2);
    insert into catalog.chapter_revisions
        (id, chapter_id, revision_no, content, word_count, created_by)
    values (md5('revision new')::uuid, md5('chapter new')::uuid, 1,
        '{\"version\": 1, \"blocks\": []}', 2, md5('author new')::uuid);
    update catalog.stories set published_chapter_count = published_chapter_count + 1,
        word_count = word_count + 2, last_chapter_at = now(), updated_at = now()
    where id = md5('story new')::uuid";

/// Number of rows and a sum over every value that v0.1.0 knows, for each table.
const CONTENT: &str = "
    select concat_ws(' ',
        (select count(*) || ':' || md5(string_agg(md5(concat_ws('|', user_id, pen_name, bio,
            trusted_at, created_at)), '' order by user_id)) from catalog.author_profiles),
        (select count(*) || ':' || md5(string_agg(md5(concat_ws('|', id, slug, author_id, title,
            synopsis, review_state, progress, format, published_chapter_count, word_count,
            first_published_at, last_chapter_at, created_at, updated_at, deleted_at)), ''
            order by id)) from catalog.stories),
        (select count(*) || ':' || md5(string_agg(md5(concat_ws('|', id, story_id, number,
            draft_order, title, state, published_at, current_revision_id, word_count, created_at,
            updated_at)), '' order by id)) from catalog.chapters),
        (select count(*) || ':' || md5(string_agg(md5(concat_ws('|', id, chapter_id, revision_no,
            content, word_count, created_by, created_at)), '' order by id))
            from catalog.chapter_revisions))";

/// What the later modules find: the tables of DATA-MODEL §2, §3 and §5 and ALGORITHMS-R1.
#[rustfmt::skip]
const TABLES: &[(&str, &str)] = &[
    ("catalog.author_profiles", "user_id pen_name name_key bio follower_count trusted_at created_at"),
    ("catalog.genres", "id parent_id slug name sort_order"),
    ("catalog.tags", "id slug name story_count"),
    ("catalog.story_genres", "story_id genre_id"),
    ("catalog.story_tags", "story_id tag_id"),
    ("catalog.story_slug_history", "slug story_id"),
    ("catalog.story_milestones", "story_id chapter_id title position"),
    ("catalog.chapter_drafts", "chapter_id title content version base_revision_id"),
    ("catalog.story_search", "story_id doc title_norm popularity last_chapter_at"),
    ("catalog.story_counters", "story_id total_reads follower_count comment_count rating_count
        rating_sum rating_sq_sum hot_l_reads hot_l_follows hot_l_comments hot_l_ratings
        hot_l_chapters"),
    ("library.library_entries", "user_id story_id in_reading is_favorite added_at last_read_at"),
    ("library.reading_progress", "user_id story_id chapter_number paragraph_id updated_at"),
    ("library.story_reads", "user_id story_id read_bitmap"),
    ("library.bookmarks", "id user_id chapter_id paragraph_id note created_at"),
];

async fn text(conn: &mut PgConnection, sql: &str) -> String {
    sqlx::query_scalar(sql)
        .fetch_one(conn)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
}

async fn old_chapter(conn: &mut PgConnection, story: Uuid, number: i32) -> Value {
    sqlx::query_scalar(OLD_CHAPTER)
        .bind(story)
        .bind(number)
        .fetch_one(conn)
        .await
        .unwrap_or_else(|e| panic!("chapter {number} of {story}: {e}"))
}

/// Does `work` every 50 ms, once before the barrier opens and once after `stop`.
/// Answers with the time of each round.
async fn every_50_ms<F>(
    mut conn: PgConnection,
    started: Arc<Barrier>,
    stop: Arc<AtomicBool>,
    mut work: impl FnMut(PgConnection, usize) -> F,
) -> Vec<Duration>
where
    F: Future<Output = PgConnection>,
{
    let mut tick = tokio::time::interval(Duration::from_millis(50));
    let mut waits = Vec::new();
    loop {
        tick.tick().await;
        let last = stop.load(Ordering::SeqCst);
        let begin = Instant::now();
        conn = work(conn, waits.len()).await;
        waits.push(begin.elapsed());
        if waits.len() == 1 {
            started.wait().await;
        }
        if last {
            return waits;
        }
    }
}

mod migration {
    use super::*;

    /// A slow test machine makes one reader wait long by chance; a wrong lock does so
    /// every time. Everything else must be right in every attempt.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn on_seeded_database() {
        let mut too_long = Vec::new();
        for _ in 0..3 {
            let longest = migrate_in_use().await;
            if longest <= Duration::from_millis(500) {
                return;
            }
            too_long.push(longest);
        }
        panic!("somebody waited longer than 500 ms in each attempt: {too_long:?}");
    }

    /// Migrates a fresh database in use and answers with the longest wait.
    async fn migrate_in_use() -> Duration {
        let db = ProductionDb::stopped_at(V0_1_0).await;
        let mut root = db.connect("vocuc_migrator").await;
        run(&mut root, FILL).await;
        run(&mut root, "analyze").await;
        let count = "select concat_ws(' ', (select count(*) from catalog.stories),
                         (select count(*) from catalog.chapters))";
        let all = format!("{STORIES} {CHAPTERS}");
        assert_eq!(text(&mut root, count).await, all);
        let before = text(&mut root, CONTENT).await;

        // 100 chapters by chance, as the reader sees them.
        let sample: Vec<(Uuid, i32)> = sqlx::query_as(
            "select story_id, number from catalog.chapters order by random() limit 100",
        )
        .fetch_all(&mut root)
        .await
        .unwrap();
        let mut app = db.connect("vocuc_app").await;
        let mut texts = Vec::new();
        for (story, number) in &sample {
            texts.push(old_chapter(&mut app, *story, *number).await);
        }

        // One connection reads and one counts readings, while the migration runs.
        let started = Arc::new(Barrier::new(3));
        let stop = Arc::new(AtomicBool::new(false));
        let places = sample.clone();
        let reader = tokio::spawn(every_50_ms(
            db.connect("vocuc_app").await,
            started.clone(),
            stop.clone(),
            move |mut conn, round| {
                let (story, number) = places[round % places.len()];
                async move {
                    old_chapter(&mut conn, story, number).await;
                    conn
                }
            },
        ));
        let read = sample[0].0;
        let writer = tokio::spawn(every_50_ms(
            db.connect("vocuc_app").await,
            started.clone(),
            stop.clone(),
            move |mut conn, _| async move {
                let done = sqlx::query(OLD_READ).bind(read).execute(&mut conn).await;
                assert_eq!(done.expect("count a reading").rows_affected(), 1);
                conn
            },
        ));
        let mut probe = db.connect("vocuc_migrator").await;
        let notices = Notices::listen(&mut probe).await;
        started.wait().await;
        let begin = Instant::now();
        let applied = db.migrate().await;
        let took = begin.elapsed();
        let whole = notices.whole_tables();
        drop(notices);
        stop.store(true, Ordering::SeqCst);
        let waits = reader.await.expect("every chapter was there");
        let writes = writer.await.expect("every reading was counted");

        for new in [15, 16] {
            assert!(applied.contains(&new), "{new} is not in {applied:?}");
        }
        assert!(took < Duration::from_secs(10), "it took {took:?}");
        let longest = *waits.iter().chain(&writes).max().unwrap();
        // On a small test database a scan under the lock is quick; on the server it is not.
        for table in ["stories", "chapters", "chapter_revisions"] {
            assert!(
                !whole.iter().any(|t| t == table),
                "readers are kept out while PostgreSQL goes through all of {table}: {whole:?}"
            );
        }
        let reads: i64 = sqlx::query_scalar(
            "select sum(reads) from stats.story_stats_daily where day = '2026-12-27'",
        )
        .fetch_one(&mut root)
        .await
        .unwrap();
        assert_eq!(usize::try_from(reads).unwrap(), writes.len());

        // Nothing is lost or changed, and a second run does nothing.
        assert_eq!(text(&mut root, CONTENT).await, before);
        assert!(db.migrate().await.is_empty());
        assert_eq!(text(&mut root, CONTENT).await, before);

        // The old program works on: it reads, and it adds a story.
        for ((story, number), text) in sample.iter().zip(&texts) {
            assert_eq!(old_chapter(&mut app, *story, *number).await, *text);
        }
        run(&mut app, OLD_ADD_STORY).await;
        let new: Uuid = text(&mut app, "select md5('story new')::uuid::text")
            .await
            .parse()
            .unwrap();
        let empty = json!({"version": 1, "blocks": []});
        assert_eq!(old_chapter(&mut app, new, 1).await, empty);
        for slug in ["truyen-1", "truyen-kieu"] {
            let row = sqlx::query(OLD_STORY).bind(slug).fetch_all(&mut app).await;
            assert_eq!(row.expect("the story page").len(), 1, "{slug}");
        }

        // The new program sees the stories of the old one: nothing counted, no account.
        let ids = [StoryId::from_uuid(new), StoryId::from_uuid(sample[0].0)];
        let cards = catalog::api::story_cards(&mut app, &ids).await.unwrap();
        assert_eq!(cards.len(), 2);
        for card in &cards {
            let card = serde_json::to_value(card).unwrap();
            assert_eq!(card["totalReads"], 0, "{card}");
            assert_eq!(card["ratingCount"], 0, "{card}");
            for field in ["cover", "ratingAvg"] {
                assert_eq!(card.get(field), Some(&Value::Null), "{field}: {card}");
            }
            assert_eq!(card["author"].get("handle"), Some(&Value::Null), "{card}");
        }

        // Every table is there, and the program may use it.
        for (table, columns) in TABLES {
            let (schema, name) = table.split_once('.').unwrap();
            let there: Vec<String> = sqlx::query_scalar(
                "select column_name::text from information_schema.columns
                 where table_schema = $1 and table_name = $2",
            )
            .bind(schema)
            .bind(name)
            .fetch_all(&mut app)
            .await
            .unwrap();
            let there: BTreeSet<&str> = there.iter().map(String::as_str).collect();
            let listed: BTreeSet<&str> = columns.split_whitespace().collect();
            let missing: Vec<&&str> = listed.difference(&there).collect();
            assert!(missing.is_empty(), "{table} has no {missing:?}");
            let rights = format!(
                "select has_table_privilege('{table}', 'select')
                    and has_table_privilege('{table}', 'insert')
                    and has_table_privilege('{table}', 'update')
                    and has_table_privilege('{table}', 'delete')"
            );
            let may: bool = sqlx::query_scalar(&rights)
                .fetch_one(&mut app)
                .await
                .unwrap();
            assert!(may, "vocuc_app may not use {table}");
        }

        drop((root, app, probe));
        db.drop().await;
        longest
    }
}

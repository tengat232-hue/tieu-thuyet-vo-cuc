//! Own tests of M0-11a, next to its acceptance pack: the generated data is
//! pinned, hostile addresses are refused, an older manifest survives a run
//! that stores nothing. Needs `VOCUC_TEST_DATABASE_URL`.

use std::path::{Path, PathBuf};

use catalog::api::{SeedOptions, seed_test_data};
use kernel::BlockDocument;
use platform::testing::TestDb;
use serde_json::Value;
use uuid::Uuid;

/// SHA-256 of all titles and texts of the run in `golden_titles_and_texts`.
const GOLDEN: &str = "9694815c38d4efefc2ac7c93c753f2344f90c63ba86e85e4c306c7d99062da0b";

fn temp_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("vocuc-seed-targets-{name}-{}", Uuid::now_v7()))
}

fn opts(origin: &str, manifest_path: &Path) -> SeedOptions {
    SeedOptions {
        stories: 3,
        chapters: 2,
        words: 50,
        seed: 42,
        public_origin: origin.to_owned(),
        force_append: false,
        manifest_path: manifest_path.to_owned(),
    }
}

async fn count_stories(t: &TestDb) -> i64 {
    sqlx::query_scalar("select count(*) from catalog.stories")
        .fetch_one(t.db.pool())
        .await
        .expect("count stories")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn golden_titles_and_texts() {
    let t = TestDb::new().await;
    let report = seed_test_data(&t.db, &opts("http://localhost", Path::new("-")))
        .await
        .expect("seed");
    let mut lines = Vec::new();
    for entry in &report.manifest {
        let (id, title, synopsis, progress, pen_name): (Uuid, String, String, String, String) =
            sqlx::query_as(
                "select s.id, s.title, s.synopsis, s.progress::text, a.pen_name::text \
                 from catalog.stories s \
                 join catalog.author_profiles a on a.user_id = s.author_id \
                 where s.slug = $1::citext",
            )
            .bind(&entry.slug)
            .fetch_one(t.db.pool())
            .await
            .expect("story");
        lines.extend([entry.slug.clone(), title, synopsis, progress, pen_name]);
        let chapters: Vec<(String, Value)> = sqlx::query_as(
            "select c.title, r.content from catalog.chapters c \
             join catalog.chapter_revisions r on r.id = c.current_revision_id \
             where c.story_id = $1 order by c.number",
        )
        .bind(id)
        .fetch_all(t.db.pool())
        .await
        .expect("chapters");
        for (title, content) in chapters {
            lines.push(title);
            let doc: BlockDocument = serde_json::from_value(content).expect("BlockDocument");
            lines.extend(doc.blocks.into_iter().map(|block| block.text));
        }
    }
    let text = lines.join("\n");
    // PostgreSQL computes the hash, so the crate needs no hashing dependency.
    let hash: String = sqlx::query_scalar("select encode(sha256(convert_to($1, 'UTF8')), 'hex')")
        .bind(&text)
        .fetch_one(t.db.pool())
        .await
        .expect("sha256");
    assert_eq!(hash, GOLDEN, "the generated data changed:\n{text}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disguised_addresses_are_refused() {
    let t = TestDb::new().await;
    let file = temp_path("disguised");
    for origin in [
        "https://test@example.com",
        "https://test:x@example.com",
        "https://localhost:80@example.com",
        "https://test.example.com@example.com",
        "https://test.example.com\\@example.com",
        "https://example.com\\.test.example.com",
        "https://test_vocuc.example.com",
        "https://localhost.",
        "https://127.0.0.1.",
        "https://127.0.0.10",
        "https://",
        "/test.example.com",
        " https://test.example.com",
    ] {
        let e = seed_test_data(&t.db, &opts(origin, &file))
            .await
            .expect_err(origin);
        assert_eq!(e.status, 403, "{origin}: {e}");
    }
    assert_eq!(count_stories(&t).await, 0);
    assert!(!file.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_that_stores_nothing_keeps_the_old_manifest() {
    let t = TestDb::new().await;
    let file = temp_path("kept");
    let report = seed_test_data(&t.db, &opts("http://localhost", &file))
        .await
        .expect("first run");
    let first = std::fs::read_to_string(&file).expect("manifest");
    assert_eq!(first, report.manifest_json());

    // Refused: the database is not empty.
    let e = seed_test_data(&t.db, &opts("http://localhost", &file))
        .await
        .expect_err("not empty");
    assert_eq!(e.status, 409);
    assert_eq!(std::fs::read_to_string(&file).expect("manifest"), first);

    // Failed after the manifest was opened: no authors can be stored.
    sqlx::query("alter table catalog.author_profiles rename to hidden")
        .execute(t.db.pool())
        .await
        .expect("rename");
    let mut append = opts("http://localhost", &file);
    append.force_append = true;
    let e = seed_test_data(&t.db, &append).await.expect_err("no table");
    assert_eq!(e.status, 500);
    assert_eq!(std::fs::read_to_string(&file).expect("manifest"), first);
    assert_eq!(count_stories(&t).await, 3);
    let _ = std::fs::remove_file(&file);
}

/// The first insert would fail here, so the error shows which step came first.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_manifest_is_opened_before_the_first_insert() {
    let t = TestDb::new().await;
    sqlx::query("alter table catalog.author_profiles rename to hidden")
        .execute(t.db.pool())
        .await
        .expect("rename");
    let missing = temp_path("no-such-folder").join("m.json");
    let e = seed_test_data(&t.db, &opts("http://localhost", &missing))
        .await
        .expect_err("the manifest cannot be opened");
    assert_eq!(e.status, 500);
    let source = format!("{:#}", e.source.expect("source"));
    assert!(source.contains("m.json"), "{source}");
}

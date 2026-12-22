//! Acceptance tests for M0-11 (`catalog`: `seed_test_data` and `vi_syllables.txt`).
//!
//! Written by a test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-11/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

use std::collections::BTreeSet;
use std::future::Future;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use catalog::api::{SeedOptions, seed_test_data};
use kernel::BlockDocument;
use platform::testing::TestDb;
use serde_json::Value;
use uuid::Uuid;

const TEST_TIMEOUT: Duration = Duration::from_secs(30);

fn repo_root() -> PathBuf {
    std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../.."),
        PathBuf::from,
    )
}

fn temp_manifest(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("vocuc-seed-{tag}-{}.json", Uuid::now_v7()))
}

fn opts(seed: u64, origin: &str, force_append: bool, manifest: PathBuf) -> SeedOptions {
    SeedOptions {
        stories: 5,
        chapters: 3,
        words: 100,
        seed,
        public_origin: origin.to_owned(),
        force_append,
        manifest_path: manifest,
    }
}

async fn run_with_timeout<F>(name: &str, fut: F)
where
    F: Future<Output = ()>,
{
    tokio::time::timeout(TEST_TIMEOUT, fut)
        .await
        .unwrap_or_else(|_| panic!("{name}: timed out after {TEST_TIMEOUT:?}"));
}

async fn slug_list(db: &platform::Db) -> Vec<String> {
    let mut conn = db.pool().acquire().await.unwrap();
    sqlx::query_scalar("select slug::text from catalog.stories order by slug::text")
        .fetch_all(&mut *conn)
        .await
        .expect("query slugs")
}

async fn first_chapter_text(db: &platform::Db) -> Value {
    let mut conn = db.pool().acquire().await.unwrap();
    let slug: String =
        sqlx::query_scalar("select slug::text from catalog.stories order by slug::text limit 1")
            .fetch_one(&mut *conn)
            .await
            .expect("first slug");
    sqlx::query_scalar(
        "select r.content from catalog.stories s \
         join catalog.chapters c on c.story_id = s.id and c.number = 1 \
         join catalog.chapter_revisions r on r.id = c.current_revision_id \
         where s.slug = $1::citext",
    )
    .bind(slug)
    .fetch_one(&mut *conn)
    .await
    .expect("first chapter content")
}

mod seed {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn small_run_counts() {
        run_with_timeout("seed::small_run_counts", async {
            let wordlist = repo_root().join("backend/crates/modules/catalog/data/vi_syllables.txt");
            let raw = std::fs::read_to_string(&wordlist)
                .unwrap_or_else(|e| panic!("missing {}: {e}", wordlist.display()));
            let words: Vec<&str> = raw
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect();
            assert!(
                words.len() >= 2000,
                "vi_syllables.txt must have >= 2000 syllables, got {}",
                words.len()
            );
            assert!(
                words.iter().any(|w| !w.is_ascii()),
                "vi_syllables.txt must contain Vietnamese diacritics"
            );

            let t = TestDb::new().await;
            let manifest = temp_manifest("counts");
            let started = Instant::now();
            let report = seed_test_data(
                &t.db,
                &opts(42, "http://localhost:3000", false, manifest.clone()),
            )
            .await
            .expect("small seed succeeded");
            let elapsed = started.elapsed();
            let _ = std::fs::remove_file(&manifest);
            assert!(elapsed < Duration::from_secs(5), "took {elapsed:?}");
            assert_eq!(report.stories, 5);
            assert_eq!(report.chapters, 15);
            assert_eq!(report.manifest.len(), 5);

            let mut conn = t.db.pool().acquire().await.unwrap();
            let story_cnt: i64 = sqlx::query_scalar(
                "select count(*) from catalog.stories \
                 where review_state = 'approved' and published_chapter_count = 3 \
                 and deleted_at is null",
            )
            .fetch_one(&mut *conn)
            .await
            .unwrap();
            let chap_cnt: i64 = sqlx::query_scalar(
                "select count(*) from catalog.chapters where state = 'published'",
            )
            .fetch_one(&mut *conn)
            .await
            .unwrap();
            assert_eq!(story_cnt, 5);
            assert_eq!(chap_cnt, 15);

            let mismatches: i64 = sqlx::query_scalar(
                "select count(*) from catalog.stories s \
                 where s.word_count != (select coalesce(sum(c.word_count), 0) \
                 from catalog.chapters c where c.story_id = s.id and c.state = 'published')",
            )
            .fetch_one(&mut *conn)
            .await
            .unwrap();
            assert_eq!(mismatches, 0, "story word_count must match chapter sums");
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn deterministic_same_seed() {
        run_with_timeout("seed::deterministic_same_seed", async {
            let t1 = TestDb::new().await;
            let t2 = TestDb::new().await;
            let m1 = temp_manifest("det1");
            let m2 = temp_manifest("det2");
            let r1 = seed_test_data(
                &t1.db,
                &opts(42, "http://127.0.0.1:3000", false, m1.clone()),
            )
            .await
            .expect("run 1");
            let r2 = seed_test_data(
                &t2.db,
                &opts(42, "http://127.0.0.1:3000", false, m2.clone()),
            )
            .await
            .expect("run 2");
            let _ = std::fs::remove_file(&m1);
            let _ = std::fs::remove_file(&m2);

            assert_eq!(slug_list(&t1.db).await, slug_list(&t2.db).await);
            assert_eq!(
                first_chapter_text(&t1.db).await,
                first_chapter_text(&t2.db).await
            );
            assert_eq!(r1.manifest, r2.manifest);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn different_seed_differs() {
        run_with_timeout("seed::different_seed_differs", async {
            let t1 = TestDb::new().await;
            let t2 = TestDb::new().await;
            let m1 = temp_manifest("diff1");
            let m2 = temp_manifest("diff2");
            seed_test_data(
                &t1.db,
                &opts(42, "http://localhost:3000", false, m1.clone()),
            )
            .await
            .expect("seed 42");
            seed_test_data(
                &t2.db,
                &opts(99, "http://localhost:3000", false, m2.clone()),
            )
            .await
            .expect("seed 99");
            let _ = std::fs::remove_file(&m1);
            let _ = std::fs::remove_file(&m2);

            let slugs_same = slug_list(&t1.db).await == slug_list(&t2.db).await;
            let ch1_same = first_chapter_text(&t1.db).await == first_chapter_text(&t2.db).await;
            assert!(
                !slugs_same || !ch1_same,
                "different seeds must produce different data"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn words_within_range() {
        run_with_timeout("seed::words_within_range", async {
            let t = TestDb::new().await;
            let m = temp_manifest("words");
            seed_test_data(&t.db, &opts(7, "http://localhost:3000", false, m.clone()))
                .await
                .expect("seed");
            let _ = std::fs::remove_file(&m);

            let mut conn = t.db.pool().acquire().await.unwrap();
            let rows: Vec<(i32, Value)> = sqlx::query_as(
                "select c.word_count, r.content from catalog.chapters c \
                 join catalog.chapter_revisions r on r.id = c.current_revision_id",
            )
            .fetch_all(&mut *conn)
            .await
            .unwrap();
            assert_eq!(rows.len(), 15);
            for (stored, content) in rows {
                let doc: BlockDocument = serde_json::from_value(content).expect("BlockDocument");
                let actual = doc.word_count();
                assert_eq!(i32::try_from(actual).unwrap(), stored);
                assert!(
                    (90..=110).contains(&actual),
                    "word count {actual} outside 90..=110"
                );
            }
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn documents_valid() {
        run_with_timeout("seed::documents_valid", async {
            let t = TestDb::new().await;
            let m = temp_manifest("docs");
            seed_test_data(&t.db, &opts(11, "http://localhost:3000", false, m.clone()))
                .await
                .expect("seed");
            let _ = std::fs::remove_file(&m);

            let wordlist = repo_root().join("backend/crates/modules/catalog/data/vi_syllables.txt");
            let raw = std::fs::read_to_string(&wordlist)
                .unwrap_or_else(|e| panic!("missing {}: {e}", wordlist.display()));
            let vocab: BTreeSet<String> = raw
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_lowercase)
                .collect();

            let mut conn = t.db.pool().acquire().await.unwrap();
            let docs: Vec<(i32, Value)> = sqlx::query_as(
                "select r.revision_no, r.content from catalog.chapters c \
                 join catalog.chapter_revisions r on r.id = c.current_revision_id",
            )
            .fetch_all(&mut *conn)
            .await
            .unwrap();
            assert_eq!(docs.len(), 15);
            let mut saw_diacritic = false;
            for (idx, (rev_no, content)) in docs.into_iter().enumerate() {
                assert_eq!(rev_no, 1);
                let doc: BlockDocument = serde_json::from_value(content).expect("BlockDocument");
                doc.validate().expect("seeded BlockDocument must validate");
                let mut distinct = BTreeSet::new();
                for block in &doc.blocks {
                    for raw_word in block.text.split_whitespace() {
                        let word = raw_word
                            .trim_matches(|c: char| !c.is_alphabetic())
                            .to_lowercase();
                        if word.is_empty() {
                            continue;
                        }
                        assert!(
                            vocab.contains(&word),
                            "word {word:?} must come from vi_syllables.txt"
                        );
                        if !word.is_ascii() {
                            saw_diacritic = true;
                        }
                        distinct.insert(word);
                    }
                }
                if idx == 0 {
                    assert!(
                        distinct.len() >= 20,
                        "expected >= 20 distinct syllables in chapter, got {}",
                        distinct.len()
                    );
                }
            }
            assert!(
                saw_diacritic,
                "seeded text must contain Vietnamese diacritics"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn refuses_production_origin() {
        run_with_timeout("seed::refuses_production_origin", async {
            let t = TestDb::new().await;
            for bad in [
                "https://thuvienvocuc.vn",
                "https://example.com",
                "not-a-url",
            ] {
                let m = temp_manifest("bad-origin");
                let err = seed_test_data(&t.db, &opts(1, bad, false, m.clone()))
                    .await
                    .expect_err("non-test origin must be refused");
                let _ = std::fs::remove_file(&m);
                assert!(
                    err.status == 403 || err.status == 422,
                    "bad={bad} err={err}"
                );
            }
            let mut conn = t.db.pool().acquire().await.unwrap();
            let cnt: i64 = sqlx::query_scalar("select count(*) from catalog.stories")
                .fetch_one(&mut *conn)
                .await
                .unwrap();
            assert_eq!(cnt, 0);
            drop(conn);

            // duckdns.org test site host is allowed.
            let m_ok = temp_manifest("duckdns");
            let ok = seed_test_data(
                &t.db,
                &opts(1, "https://thuvienvocuc.duckdns.org", false, m_ok.clone()),
            )
            .await;
            let _ = std::fs::remove_file(&m_ok);
            assert!(ok.is_ok(), "duckdns.org must be allowed: {ok:?}");
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn refuses_non_empty_db() {
        run_with_timeout("seed::refuses_non_empty_db", async {
            let t = TestDb::new().await;
            let m1 = temp_manifest("ne1");
            seed_test_data(&t.db, &opts(42, "http://localhost:3000", false, m1.clone()))
                .await
                .expect("first seed");
            let _ = std::fs::remove_file(&m1);

            let m2 = temp_manifest("ne2");
            let err = seed_test_data(&t.db, &opts(43, "http://localhost:3000", false, m2.clone()))
                .await
                .expect_err("second seed without force_append must fail");
            let _ = std::fs::remove_file(&m2);
            assert_eq!(err.status, 409);

            let mut conn = t.db.pool().acquire().await.unwrap();
            let cnt: i64 = sqlx::query_scalar("select count(*) from catalog.stories")
                .fetch_one(&mut *conn)
                .await
                .unwrap();
            assert_eq!(cnt, 5);
            drop(conn);

            let m3 = temp_manifest("ne3");
            seed_test_data(&t.db, &opts(43, "http://localhost:3000", true, m3.clone()))
                .await
                .expect("force_append succeeds");
            let _ = std::fs::remove_file(&m3);
            let mut conn = t.db.pool().acquire().await.unwrap();
            let cnt_after: i64 = sqlx::query_scalar("select count(*) from catalog.stories")
                .fetch_one(&mut *conn)
                .await
                .unwrap();
            assert_eq!(cnt_after, 10);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn manifest_weights_sum_1() {
        run_with_timeout("seed::manifest_weights_sum_1", async {
            let t = TestDb::new().await;
            let m = temp_manifest("manifest");
            seed_test_data(&t.db, &opts(42, "http://localhost:3000", false, m.clone()))
                .await
                .expect("seed");
            let raw = std::fs::read_to_string(&m).expect("read seed manifest");
            let _ = std::fs::remove_file(&m);
            let parsed: Value = serde_json::from_str(&raw).expect("valid manifest JSON");
            let items = parsed["stories"].as_array().expect("stories array");
            assert_eq!(items.len(), 5);

            // Exact Zipf s = 1.1 weights (ALGORITHMS-MATH.md Appendix A): w_k = k^(-1.1) / H_N.
            let raw_zipf: Vec<f64> = (1..=items.len())
                .map(|rank| (rank as f64).powf(-1.1))
                .collect();
            let zipf_norm: f64 = raw_zipf.iter().sum();

            let mut sum = 0.0_f64;
            let mut prev = f64::INFINITY;
            let mut slugs = BTreeSet::new();
            for (idx, item) in items.iter().enumerate() {
                let slug = item["slug"].as_str().expect("slug string");
                let weight = item["weight"].as_f64().expect("weight f64");
                assert_eq!(
                    slug,
                    kernel::slugify(slug),
                    "manifest slug must be slugified"
                );
                assert!(weight > 0.0 && weight <= prev, "Zipf descending weights");
                let expected = raw_zipf[idx] / zipf_norm;
                assert!(
                    (weight - expected).abs() <= 1e-6,
                    "rank {} expected Zipf(s=1.1) weight {expected:.8}, got {weight:.8}",
                    idx + 1
                );
                prev = weight;
                sum += weight;
                slugs.insert(slug.to_owned());
            }
            assert!((sum - 1.0).abs() <= 1e-6, "weights sum={sum}");
            let db_slugs: BTreeSet<String> = slug_list(&t.db).await.into_iter().collect();
            assert_eq!(slugs, db_slugs);
        })
        .await;
    }
}

//! Acceptance tests for M0-11a (`catalog::api::seed_test_data`: test addresses, manifest first).
//!
//! Written by the chief engineer (ADR-048). PROTECTED: a module branch must not change this file.
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

use std::path::PathBuf;

use catalog::api::{SeedOptions, seed_test_data};
use platform::testing::TestDb;
use uuid::Uuid;

fn opts(origin: &str, manifest_path: PathBuf) -> SeedOptions {
    SeedOptions {
        stories: 1,
        chapters: 1,
        words: 50,
        seed: 1,
        public_origin: origin.to_owned(),
        force_append: true,
        manifest_path,
    }
}

async fn stories(db: &platform::Db) -> i64 {
    sqlx::query_scalar("select count(*) from catalog.stories")
        .fetch_one(db.pool())
        .await
        .expect("count stories")
}

mod seed {
    use super::*;

    /// The same seed must give the same data with every Rust version (ALGORITHMS-MATH §15).
    #[test]
    fn generator_is_fixed() {
        let source = include_str!("../src/app/seed.rs");
        for unstable in [
            "DefaultHasher",
            "RandomState",
            "SmallRng",
            "StdRng",
            "thread_rng",
        ] {
            assert!(
                !source.contains(unstable),
                "{unstable} may change with an update"
            );
        }
        assert!(source.contains("ChaCha8"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn only_test_addresses() {
        let t = TestDb::new().await;
        let file = std::env::temp_dir().join(format!("vocuc-m0-11a-{}.json", Uuid::now_v7()));
        for origin in [
            "https://thuvienvocuc.duckdns.org",
            "https://THUVIENVOCUC.duckdns.org",
            "https://thuvienvocuc.duckdns.org:443",
            "https://www.thuvienvocuc.duckdns.org",
            "https://duckdns.org",
            "https://localhost.example.com",
            "https://127.0.0.1.example.com",
            "https://my-test.example.com",
            "https://testing.example.com",
            "https://tests.example.com",
            "https://www.test.example.com",
            "https://example.com/test",
            "https://example.com/?a=//test.example.com",
            "https://example.com/#://test.example.com",
            "",
        ] {
            let e = seed_test_data(&t.db, &opts(origin, file.clone()))
                .await
                .expect_err(origin);
            assert!(e.status == 403 || e.status == 422, "{origin}: {e}");
        }
        assert_eq!(stories(&t.db).await, 0, "a refused run wrote data");
        assert!(!file.exists(), "a refused run wrote a manifest");
        let allowed = [
            "http://localhost:3000",
            "http://127.0.0.1:8080",
            "https://test.example.com",
            "https://test-vocuc.duckdns.org",
            "https://TEST-vocuc.example.com:8443",
        ];
        for (i, origin) in allowed.iter().enumerate() {
            let mut o = opts(origin, file.clone());
            o.seed = 100 + i as u64;
            let done = seed_test_data(&t.db, &o).await;
            assert!(done.is_ok(), "{origin}: {done:?}");
        }
        assert_eq!(stories(&t.db).await, allowed.len() as i64);
        let _ = std::fs::remove_file(&file);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn unwritable_manifest_writes_no_data() {
        let t = TestDb::new().await;
        let missing = std::env::temp_dir().join(format!("vocuc-none-{}/m.json", Uuid::now_v7()));
        let e = seed_test_data(&t.db, &opts("http://localhost", missing))
            .await
            .expect_err("the manifest cannot be written");
        assert_eq!(e.status, 500, "{e}");
        assert_eq!(stories(&t.db).await, 0, "data without a manifest");
    }
}

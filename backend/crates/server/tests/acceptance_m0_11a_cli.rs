//! Process tests for M0-11a (`vocuc seed --test-data --manifest`).
//!
//! Written by the chief engineer (ADR-048). PROTECTED: a module branch must not change this file.
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use platform::testing::TestDb;
use serde_json::Value;
use url::Url;
use uuid::Uuid;

fn empty_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vocuc-m0-11a-{}", Uuid::now_v7()));
    std::fs::create_dir_all(&dir).expect("create folder");
    dir
}

async fn seed(t: &TestDb, cwd: &Path, manifest: &str) -> Output {
    let mut db = Url::parse(&std::env::var("VOCUC_TEST_DATABASE_URL").expect("database url"))
        .expect("valid url");
    db.set_path(&format!("/{}", t.name()));
    let mut run = Command::new(env!("CARGO_BIN_EXE_vocuc"));
    run.args(["seed", "--test-data", "--stories", "3", "--chapters", "2"])
        .args(["--words", "50", "--manifest", manifest])
        .current_dir(cwd)
        .env("VOCUC_DATABASE_URL", db.as_str())
        .env("VOCUC_PUBLIC_ORIGIN", "https://test-vocuc.duckdns.org")
        .env("VOCUC_LOG_LEVEL", "info");
    let run = tokio::task::spawn_blocking(move || run.output());
    tokio::time::timeout(Duration::from_secs(20), run)
        .await
        .expect("vocuc seed hangs")
        .expect("join")
        .expect("run vocuc")
}

async fn slugs(t: &TestDb) -> Vec<String> {
    sqlx::query_scalar("select slug::text from catalog.stories order by slug::text")
        .fetch_all(t.db.pool())
        .await
        .expect("slugs")
}

mod cli {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn manifest_to_stdout() {
        let (t, cwd) = (TestDb::new().await, empty_dir());
        let out = seed(&t, &cwd, "-").await;
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{stderr}");
        let manifest: Value = serde_json::from_slice(&out.stdout).expect("stdout is only the JSON");
        let mut listed: Vec<String> = manifest["stories"]
            .as_array()
            .expect("stories")
            .iter()
            .map(|s| {
                assert!(s["weight"].as_f64().is_some_and(|w| w > 0.0), "{s}");
                s["slug"].as_str().expect("slug").to_owned()
            })
            .collect();
        listed.sort();
        assert_eq!(listed.len(), 3);
        assert_eq!(listed, slugs(&t).await);
        assert!(stderr.contains("seeded 3 stories"), "{stderr}");
        assert_eq!(
            std::fs::read_dir(&cwd).unwrap().count(),
            0,
            "a file was created"
        );
        let _ = std::fs::remove_dir_all(cwd);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn unwritable_manifest_exits_1() {
        let (t, cwd) = (TestDb::new().await, empty_dir());
        let out = seed(&t, &cwd, "no-such-folder/manifest.json").await;
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(slugs(&t).await.is_empty(), "data without a manifest");
        let named = seed(&t, &cwd, "other.json").await;
        assert!(named.status.success(), "{named:?}");
        let text = std::fs::read_to_string(cwd.join("other.json")).expect("other.json");
        let manifest: Value = serde_json::from_str(&text).expect("JSON");
        assert_eq!(manifest["stories"].as_array().map(Vec::len), Some(3));
        let _ = std::fs::remove_dir_all(cwd);
    }
}

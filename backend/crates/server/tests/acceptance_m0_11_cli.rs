//! Process acceptance test for M0-11 (`vocuc seed --test-data` CLI).
//!
//! Written by a test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-11/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

use std::io::Read;
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use platform::testing::TestDb;
use serde_json::Value;
use url::Url;
use uuid::Uuid;

const TEST_TIMEOUT: Duration = Duration::from_secs(30);
const CLI_TIMEOUT: Duration = Duration::from_secs(20);

fn admin_url() -> String {
    std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL must be set")
}

fn url_with_db(base: &str, db_name: &str) -> String {
    let mut u = Url::parse(base).expect("valid postgres URL");
    u.set_path(&format!("/{db_name}"));
    u.to_string()
}

fn run_cli(args: &[&str], db_url: &str, origin: &str, cwd: &Path) -> (ExitStatus, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_vocuc"))
        .args(args)
        .current_dir(cwd)
        .env("VOCUC_DATABASE_URL", db_url)
        .env("VOCUC_PUBLIC_ORIGIN", origin)
        .env("VOCUC_LOG_LEVEL", "error")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn vocuc seed");
    let deadline = Instant::now() + CLI_TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait().expect("poll vocuc") {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("vocuc {args:?} timed out after {CLI_TIMEOUT:?}");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut stdout = String::new();
    let mut stderr = String::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut stdout)
        .unwrap();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    (status, stdout, stderr)
}

mod cli {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn seed_small_exit_0() {
        tokio::time::timeout(TEST_TIMEOUT, async {
            let t = TestDb::new().await;
            let cwd = std::env::temp_dir().join(format!("vocuc-m0-11-{}", Uuid::now_v7()));
            std::fs::create_dir_all(&cwd).expect("create temp cwd");
            let db_url = url_with_db(&admin_url(), t.name());

            let (bad_status, _, _) = run_cli(
                &[
                    "seed",
                    "--test-data",
                    "--stories",
                    "2",
                    "--chapters",
                    "1",
                    "--words",
                    "100",
                    "--seed",
                    "7",
                ],
                &db_url,
                "https://thuvienvocuc.vn",
                &cwd,
            );
            assert_eq!(bad_status.code(), Some(2), "prod origin must exit 2");

            let (status, stdout, stderr) = run_cli(
                &[
                    "seed",
                    "--test-data",
                    "--stories",
                    "5",
                    "--chapters",
                    "3",
                    "--words",
                    "100",
                    "--seed",
                    "7",
                ],
                &db_url,
                "http://localhost:3000",
                &cwd,
            );
            assert!(
                status.success(),
                "vocuc seed failed: status={status} stdout={stdout:?} stderr={stderr:?}"
            );
            let manifest_path = cwd.join("seed-manifest.json");
            let raw = std::fs::read_to_string(&manifest_path).expect("seed-manifest.json written");
            let parsed: Value = serde_json::from_str(&raw).expect("valid manifest json");
            assert_eq!(parsed["stories"].as_array().expect("stories").len(), 5);

            // Second run without --force-append must exit 2.
            let (dup_status, _, _) = run_cli(
                &[
                    "seed",
                    "--test-data",
                    "--stories",
                    "1",
                    "--chapters",
                    "1",
                    "--words",
                    "100",
                    "--seed",
                    "8",
                ],
                &db_url,
                "http://localhost:3000",
                &cwd,
            );
            assert_eq!(dup_status.code(), Some(2), "non-empty db must exit 2");

            // Third run with --force-append must succeed and add 1 story / 1 chapter.
            let (app_status, app_out, app_err) = run_cli(
                &[
                    "seed",
                    "--test-data",
                    "--force-append",
                    "--stories",
                    "1",
                    "--chapters",
                    "1",
                    "--words",
                    "100",
                    "--seed",
                    "8",
                ],
                &db_url,
                "http://localhost:3000",
                &cwd,
            );
            assert!(
                app_status.success(),
                "force-append failed: status={app_status} stdout={app_out:?} stderr={app_err:?}"
            );

            let mut conn = t.db.pool().acquire().await.unwrap();
            let stories: i64 = sqlx::query_scalar("select count(*) from catalog.stories")
                .fetch_one(&mut *conn)
                .await
                .unwrap();
            let chapters: i64 = sqlx::query_scalar("select count(*) from catalog.chapters")
                .fetch_one(&mut *conn)
                .await
                .unwrap();
            assert_eq!(stories, 6);
            assert_eq!(chapters, 16);
            drop(conn);

            // Runtime DB error (missing table) must exit 1, not 2.
            let broken = TestDb::new().await;
            let mut bconn = broken.db.pool().acquire().await.unwrap();
            sqlx::query("drop table catalog.stories cascade")
                .execute(&mut *bconn)
                .await
                .expect("drop catalog.stories");
            drop(bconn);
            let broken_url = url_with_db(&admin_url(), broken.name());
            let broken_cwd =
                std::env::temp_dir().join(format!("vocuc-m0-11-broken-{}", Uuid::now_v7()));
            std::fs::create_dir_all(&broken_cwd).expect("create broken cwd");
            let (err_status, _, _) = run_cli(
                &[
                    "seed",
                    "--test-data",
                    "--stories",
                    "1",
                    "--chapters",
                    "1",
                    "--words",
                    "100",
                    "--seed",
                    "9",
                ],
                &broken_url,
                "http://localhost:3000",
                &broken_cwd,
            );
            let _ = std::fs::remove_dir_all(&broken_cwd);
            let _ = std::fs::remove_dir_all(&cwd);
            assert_eq!(
                err_status.code(),
                Some(1),
                "unexpected DB failure must exit 1, not 2"
            );
        })
        .await
        .unwrap_or_else(|_| panic!("cli::seed_small_exit_0: timed out after {TEST_TIMEOUT:?}"));
    }
}

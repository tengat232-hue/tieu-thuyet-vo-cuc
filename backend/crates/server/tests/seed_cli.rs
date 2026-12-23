//! Own process tests of M0-11a, next to its acceptance pack: the real binary
//! with `vocuc seed --test-data`. Needs `VOCUC_TEST_DATABASE_URL`.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use platform::testing::TestDb;
use url::Url;
use uuid::Uuid;

const TEST_SITE: &str = "https://test-vocuc.example.com";

fn empty_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vocuc-seed-cli-{}", Uuid::now_v7()));
    std::fs::create_dir_all(&dir).expect("create folder");
    dir
}

/// Runs a small seed and copies what it printed to the test log.
fn seed(t: &TestDb, cwd: &Path, origin: &str, extra: &[&str], stdout: Stdio) -> Output {
    let mut db = Url::parse(&std::env::var("VOCUC_TEST_DATABASE_URL").expect("database url"))
        .expect("valid url");
    db.set_path(&format!("/{}", t.name()));
    let out = Command::new(env!("CARGO_BIN_EXE_vocuc"))
        .args(["seed", "--test-data", "--stories", "2"])
        .args(["--chapters", "1", "--words", "50"])
        .args(extra)
        .current_dir(cwd)
        .env("VOCUC_DATABASE_URL", db.as_str())
        .env("VOCUC_PUBLIC_ORIGIN", origin)
        .env("VOCUC_LOG_LEVEL", "info")
        .stdout(stdout)
        .stderr(Stdio::piped())
        .spawn()
        .and_then(std::process::Child::wait_with_output)
        .expect("run vocuc");
    let log = format!(
        "\n$ VOCUC_PUBLIC_ORIGIN={origin} vocuc seed --test-data --stories 2 --chapters 1 --words 50 {}\n\
         [stdout]\n{}[stderr]\n{}[exit {:?}]\n",
        extra.join(" "),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
        out.status.code(),
    );
    std::io::stderr()
        .write_all(log.as_bytes())
        .expect("test log");
    out
}

async fn count_stories(t: &TestDb) -> i64 {
    sqlx::query_scalar("select count(*) from catalog.stories")
        .fetch_one(t.db.pool())
        .await
        .expect("count stories")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn production_is_refused_even_with_force_append() {
    let (t, cwd) = (TestDb::new().await, empty_dir());
    let origin = "https://thuvienvocuc.duckdns.org";
    let extra = ["--force-append", "--manifest", "-"];
    let out = seed(&t, &cwd, origin, &extra, Stdio::piped());
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    assert_eq!(count_stories(&t).await, 0);
    std::fs::remove_dir(cwd).expect("no file was created");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn manifest_without_a_path_exits_2() {
    let (t, cwd) = (TestDb::new().await, empty_dir());
    for extra in [&["--manifest"][..], &["--manifest", "--force-append"]] {
        let out = seed(&t, &cwd, TEST_SITE, extra, Stdio::piped());
        assert_eq!(out.status.code(), Some(2), "{extra:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("--manifest <path>"));
    }
    assert_eq!(count_stories(&t).await, 0);
    std::fs::remove_dir(cwd).expect("no file was created");
}

/// As in the read-only container: the default file cannot be written, stdout can.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unwritable_folder_then_stdout() {
    let (t, cwd) = (TestDb::new().await, empty_dir());
    // A folder with the name of the file, which even root cannot open for writing.
    std::fs::create_dir(cwd.join("seed-manifest.json")).expect("create folder");
    let out = seed(&t, &cwd, TEST_SITE, &[], Stdio::piped());
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("seed-manifest.json"), "{stderr}");
    assert_eq!(count_stories(&t).await, 0);

    let out = seed(&t, &cwd, TEST_SITE, &["--manifest", "-"], Stdio::piped());
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(count_stories(&t).await, 2);
    std::fs::remove_dir_all(cwd).expect("clean up");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_full_stdout_exits_1() {
    let (t, cwd) = (TestDb::new().await, empty_dir());
    let full = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .expect("/dev/full");
    let out = seed(&t, &cwd, TEST_SITE, &["--manifest", "-"], full.into());
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("the manifest was not printed"), "{stderr}");
    std::fs::remove_dir(cwd).expect("no file was created");
}

#[test]
fn without_test_data_nothing_starts() {
    // No environment either: the usage line comes before the configuration.
    let out = Command::new(env!("CARGO_BIN_EXE_vocuc"))
        .args(["seed", "--stories", "1"])
        .env_clear()
        .output()
        .expect("run vocuc");
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("usage: vocuc seed --test-data"));
}

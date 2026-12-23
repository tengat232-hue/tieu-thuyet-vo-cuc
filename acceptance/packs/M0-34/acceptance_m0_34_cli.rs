//! Process acceptance tests for M0-34 (`vocuc add-story`, `--file -`).
//!
//! Written by the chief engineer (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-34/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use platform::testing::TestDb;
use serde_json::Value;
use tokio::io::AsyncWriteExt as _;
use tokio::process::Command;
use url::Url;
use uuid::Uuid;

const CLI_TIMEOUT: Duration = Duration::from_secs(20);
const TEXT: &str = "Trăm năm trong cõi người ta.\n\nChữ tài chữ mệnh khéo là ghét nhau.\n";
/// Nothing listens on port 1: a command that needs the database fails with this address.
const NO_DATABASE: &str = "postgres://nobody:nothing@127.0.0.1:1/none";

struct Run {
    ok: bool,
    code: Option<i32>,
    out: String,
    err: String,
}

/// Runs `vocuc` with `input` on its standard input (`None` = empty).
async fn vocuc(db_url: &str, args: &[&str], input: Option<&[u8]>) -> Run {
    let mut child = Command::new(env!("CARGO_BIN_EXE_vocuc"))
        .args(args)
        .env("VOCUC_DATABASE_URL", db_url)
        .env("VOCUC_PUBLIC_ORIGIN", "http://localhost:3000")
        .env("VOCUC_LOG_LEVEL", "error")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("start vocuc");
    let mut stdin = child.stdin.take().unwrap();
    let input = input.unwrap_or_default().to_vec();
    let feed = tokio::spawn(async move {
        // The command may stop reading early: that is not an error of the test.
        let _ = stdin.write_all(&input).await;
    });
    let output = tokio::time::timeout(CLI_TIMEOUT, child.wait_with_output())
        .await
        .unwrap_or_else(|_| panic!("vocuc {args:?} did not end in {CLI_TIMEOUT:?}"))
        .expect("wait for vocuc");
    feed.abort();
    Run {
        ok: output.status.success(),
        code: output.status.code(),
        out: String::from_utf8(output.stdout).expect("stdout is UTF-8"),
        err: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn url_of(t: &TestDb) -> String {
    let base = std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL");
    let mut url = Url::parse(&base).expect("valid postgres URL");
    url.set_path(&format!("/{}", t.name()));
    url.to_string()
}

fn text_file(content: &[u8]) -> PathBuf {
    let path = std::env::temp_dir().join(format!("vocuc-m0-34-{}.txt", Uuid::now_v7()));
    std::fs::write(&path, content).expect("write the text file");
    path
}

fn add_args<'a>(title: &'a str, file: &'a str) -> Vec<&'a str> {
    vec![
        "add-story",
        "--title",
        title,
        "--author",
        "Nguyễn Du",
        "--chapter-title",
        "Hồi 1",
        "--file",
        file,
    ]
}

async fn stories(t: &TestDb) -> i64 {
    sqlx::query_scalar("select count(*) from catalog.stories")
        .fetch_one(t.db.pool())
        .await
        .unwrap()
}

/// Slug, title, pen name, synopsis, chapter number, chapter title, text of all paragraphs.
type Stored = (String, String, String, String, i32, String, Value);

async fn stored(t: &TestDb, chapter_id: &str) -> Stored {
    sqlx::query_as(
        "select s.slug::text, s.title, a.pen_name::text, s.synopsis, c.number, c.title, \
                jsonb_path_query_array(r.content, '$.blocks[*].text') \
         from catalog.chapters c \
         join catalog.stories s on s.id = c.story_id \
         join catalog.author_profiles a on a.user_id = s.author_id \
         join catalog.chapter_revisions r on r.id = c.current_revision_id \
         where c.id = $1",
    )
    .bind(Uuid::parse_str(chapter_id).expect("chapterId is a UUID"))
    .fetch_one(t.db.pool())
    .await
    .expect("the chapter is stored")
}

fn paragraphs() -> Value {
    serde_json::json!([
        "Trăm năm trong cõi người ta.",
        "Chữ tài chữ mệnh khéo là ghét nhau."
    ])
}

fn result(run: &Run) -> Value {
    assert!(run.ok, "exit {:?}, stderr: {}", run.code, run.err);
    serde_json::from_str(run.out.trim())
        .unwrap_or_else(|e| panic!("stdout must be one JSON object: {e}: {:?}", run.out))
}

mod cli {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn adds_a_story_from_a_file() {
        let t = TestDb::new().await;
        let path = text_file(TEXT.as_bytes());
        let mut args = add_args("Truyện Kiều", path.to_str().unwrap());
        args.extend(["--slug", "kieu", "--synopsis", "Truyện thơ của Nguyễn Du."]);
        let run = vocuc(&url_of(&t), &args, None).await;
        let _ = std::fs::remove_file(&path);
        let json = result(&run);
        let mut keys: Vec<_> = json.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["chapterId", "eventId", "number", "slug", "storyId"]);
        assert_eq!(json["slug"], "kieu");
        assert_eq!(json["number"], 1);
        for key in ["storyId", "chapterId", "eventId"] {
            Uuid::parse_str(json[key].as_str().unwrap()).expect(key);
        }
        let row = stored(&t, json["chapterId"].as_str().unwrap()).await;
        assert_eq!(
            (&*row.0, &*row.1, &*row.2, &*row.3, row.4, &*row.5),
            (
                "kieu",
                "Truyện Kiều",
                "Nguyễn Du",
                "Truyện thơ của Nguyễn Du.",
                1,
                "Hồi 1"
            )
        );
        assert_eq!(row.6, paragraphs());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn reads_standard_input() {
        let t = TestDb::new().await;
        let run = vocuc(
            &url_of(&t),
            &add_args("Truyện Kiều", "-"),
            Some(TEXT.as_bytes()),
        )
        .await;
        let json = result(&run);
        assert_eq!(json["slug"], "truyen-kieu");
        let row = stored(&t, json["chapterId"].as_str().unwrap()).await;
        assert_eq!((row.3.as_str(), row.6), ("", paragraphs()));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn publish_reads_standard_input() {
        let t = TestDb::new().await;
        let url = url_of(&t);
        result(&vocuc(&url, &add_args("Truyện Kiều", "-"), Some(TEXT.as_bytes())).await);
        let args = [
            "publish",
            "--story",
            "truyen-kieu",
            "--title",
            "Hồi 2",
            "--file",
            "-",
        ];
        let json = result(&vocuc(&url, &args, Some(TEXT.as_bytes())).await);
        assert_eq!(json["number"], 2);
        let row = stored(&t, json["chapterId"].as_str().unwrap()).await;
        assert_eq!((row.5.as_str(), row.6), ("Hồi 2", paragraphs()));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn failures_print_no_result_and_write_nothing() {
        let t = TestDb::new().await;
        let url = url_of(&t);
        result(&vocuc(&url, &add_args("Truyện Kiều", "-"), Some(TEXT.as_bytes())).await);
        for (args, input, reason) in [
            (add_args("Truyện Kiều", "-"), TEXT, "catalog.slug_taken"),
            (add_args("K", "-"), TEXT, "catalog.invalid_story"),
            (add_args("Truyện khác", "-"), " \n\n", "content.invalid"),
            (
                add_args("Truyện khác", "/nonexistent/x.txt"),
                "",
                "/nonexistent/x.txt",
            ),
        ] {
            let run = vocuc(&url, &args, Some(input.as_bytes())).await;
            assert!(!run.ok, "{reason}: must fail");
            assert_eq!(run.out, "", "{reason}: nothing on stdout");
            assert!(
                run.err.contains(reason),
                "{reason} is missing in {:?}",
                run.err
            );
            assert_eq!(stories(&t).await, 1, "{reason}");
        }
        // The name of a broken field helps the person at the keyboard.
        let run = vocuc(&url, &add_args("K", "-"), Some(TEXT.as_bytes())).await;
        assert!(run.err.contains("title"), "{:?}", run.err);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bad_options_never_reach_the_database() {
        let good = add_args("Truyện Kiều", "-");
        let mut cases: Vec<(String, Vec<&str>)> = Vec::new();
        for option in ["--title", "--author", "--chapter-title", "--file"] {
            let at = good.iter().position(|a| *a == option).unwrap();
            let mut without = good.clone();
            without.drain(at..at + 2);
            cases.push((option.to_owned(), without.clone()));
            // The option is there, but its value is not.
            without.push(option);
            cases.push((option.to_owned(), without));
            let mut twice = good.clone();
            twice.extend([option, "-"]);
            cases.push((option.to_owned(), twice));
        }
        let mut unknown = good.clone();
        unknown.extend(["--sulg", "kieu"]);
        cases.push(("--sulg".to_owned(), unknown));
        for (option, args) in cases {
            let run = vocuc(NO_DATABASE, &args, Some(TEXT.as_bytes())).await;
            assert!(!run.ok, "{args:?} must fail");
            assert_eq!(run.out, "", "{args:?}");
            assert!(
                run.err.contains(&option),
                "{args:?}: the message must name {option}, not the database: {:?}",
                run.err
            );
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn refuses_bad_or_huge_input() {
        let t = TestDb::new().await;
        let url = url_of(&t);
        result(&vocuc(&url, &add_args("Truyện Kiều", "-"), Some(TEXT.as_bytes())).await);
        let publish = [
            "publish",
            "--story",
            "truyen-kieu",
            "--title",
            "Hồi 2",
            "--file",
            "-",
        ];
        // Paragraphs of legal size, 64 MiB of them. The pipe holds 64 KiB, so a command
        // that stops at 4 MiB ends long before everything was handed over.
        let huge = format!("{}\n\n", "a ".repeat(500))
            .repeat(67_000)
            .into_bytes();
        let not_utf8 = b"Tr\xc4 kh\xff\n".to_vec();
        for args in [add_args("Truyện khác", "-"), publish.to_vec()] {
            for (what, input) in [("not UTF-8", &not_utf8), ("too large", &huge)] {
                let run = vocuc(&url, &args, Some(input)).await;
                assert!(!run.ok, "{what}: must fail");
                assert_eq!(run.out, "", "{what}");
                assert!(!run.err.trim().is_empty(), "{what}: a reason on stderr");
                assert!(
                    !run.err.contains("content.invalid"),
                    "{what}: refused while reading, not afterwards: {:?}",
                    run.err
                );
            }
        }
        // An endless stream ends too.
        let path = "/dev/zero";
        let run = vocuc(&url, &add_args("Truyện khác", path), None).await;
        assert!(!run.ok && run.out.is_empty(), "/dev/zero must be refused");
        let chapters: i64 = sqlx::query_scalar("select count(*) from catalog.chapters")
            .fetch_one(t.db.pool())
            .await
            .unwrap();
        assert_eq!((stories(&t).await, chapters), (1, 1));
    }
}

//! Coder's own test (M0-18): `vocuc publish`, then `vocuc worker`, against a small website
//! stand-in. The worker must use the revalidator from its configuration and stop on SIGTERM.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use kernel::{StoryId, UserId};
use platform::testing::TestDb;

const SECRET: &str = "bi-mat-chi-de-thu";

/// One request as the website received it: request line, `Authorization`, body.
type Request = (String, String, String);

fn answer(stream: TcpStream, requests: &Sender<Request>) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    reader.read_line(&mut first)?;
    let (mut auth, mut length) = (String::new(), 0);
    loop {
        let mut header = String::new();
        reader.read_line(&mut header)?;
        let Some((name, value)) = header.trim_end().split_once(": ") else {
            break;
        };
        match name.to_ascii_lowercase().as_str() {
            "authorization" => value.clone_into(&mut auth),
            "content-length" => length = value.parse().expect("content length"),
            _ => {}
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let answer = r#"{"revalidated":5}"#;
    write!(
        reader.into_inner(),
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
        answer.len()
    )?;
    let line = first.trim_end().trim_end_matches(" HTTP/1.1").to_owned();
    let body = String::from_utf8(body).expect("UTF-8 body");
    requests.send((line, auth, body)).expect("test is running");
    Ok(())
}

/// Starts the stand-in; returns its origin and the requests it gets.
fn website() -> (String, Receiver<Request>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("free port");
    let origin = format!("http://{}", listener.local_addr().expect("address"));
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let sender = sender.clone();
            std::thread::spawn(move || answer(stream, &sender));
        }
    });
    (origin, receiver)
}

/// Kills the process when the test ends early.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn seed_story(t: &TestDb) -> StoryId {
    let (story, author) = (StoryId::new(), UserId::new());
    sqlx::raw_sql(&format!(
        "insert into catalog.author_profiles (user_id, pen_name) values ('{author}', 'Tác Giả');
         insert into catalog.stories
           (id, slug, author_id, title, review_state, published_chapter_count)
         values ('{story}', 'truyen-thu', '{author}', 'Truyện Thử', 'approved', 1);
         insert into catalog.chapters (id, story_id, number, title, state, published_at)
         values (gen_random_uuid(), '{story}', 1, 'Chương 1', 'published', now());"
    ))
    .execute(t.db.pool())
    .await
    .expect("seed a story");
    story
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn worker_refreshes_the_pages_of_a_published_chapter() {
    let t = TestDb::new().await;
    let story = seed_story(&t).await;
    let mut db_url =
        url::Url::parse(&std::env::var("VOCUC_TEST_DATABASE_URL").expect("test database"))
            .expect("database URL");
    db_url.set_path(t.name());
    let (origin, requests) = website();
    let vocuc = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vocuc"));
        command
            .args(args)
            .env("VOCUC_DATABASE_URL", db_url.as_str())
            .env("VOCUC_PUBLIC_ORIGIN", "http://localhost:3000")
            .env("VOCUC_REVALIDATE_URL", format!("{origin}/api/revalidate"))
            .env("VOCUC_REVALIDATE_SECRET", SECRET)
            .env("VOCUC_WARM_BASE_URL", &origin)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    };

    let text = std::env::temp_dir().join(format!("{}.txt", t.name()));
    std::fs::write(&text, "Chương hai bắt đầu.").expect("chapter text");
    let file = text.to_str().expect("UTF-8 path");
    let published = vocuc(&[
        "publish",
        "--story",
        "truyen-thu",
        "--title",
        "Chương 2",
        "--file",
        file,
    ])
    .output()
    .expect("run vocuc publish");
    std::fs::remove_file(&text).expect("remove the chapter text");
    assert!(published.status.success(), "{published:?}");
    let published: serde_json::Value =
        serde_json::from_slice(&published.stdout).expect("JSON output");
    let chapter = published["chapterId"].as_str().expect("chapter id");
    println!("vocuc publish: {published}");

    let mut worker = Running(vocuc(&["worker"]).spawn().expect("start vocuc worker"));
    let mut next = || {
        let request = requests
            .recv_timeout(Duration::from_secs(20))
            .expect("the worker calls the website");
        println!("received: {} {}", request.0, request.2);
        request
    };
    let (line, auth, body) = next();
    assert_eq!(line, "POST /api/revalidate");
    assert_eq!(auth, format!("Bearer {SECRET}"));
    let body: serde_json::Value = serde_json::from_str(&body).expect("JSON body");
    let tags = body["tags"].as_array().expect("tags");
    assert_eq!(tags.len(), 5, "{tags:?}");
    assert_eq!(tags[0], format!("chapter:{chapter}"));
    assert_eq!(tags[2], format!("story:{story}"));
    // The port requests up to four pages at the same time, so their order is free.
    let mut pages: Vec<Request> = (0..4).map(|_| next()).collect();
    pages.sort();
    let plain = |line: &str| (line.to_owned(), String::new(), String::new());
    assert_eq!(
        pages,
        [
            plain("GET /"),
            plain("GET /truyen/truyen-thu"),
            plain("GET /truyen/truyen-thu/chuong-1"),
            plain("GET /truyen/truyen-thu/chuong-2"),
        ],
        "warm requests carry no secret"
    );

    let deadline = Instant::now() + Duration::from_secs(10);
    let done = "select count(*) from platform.jobs
                where kind = 'catalog.revalidate_pages' and finished_at is not null
                  and dead_at is null";
    while sqlx::query_scalar::<_, i64>(done)
        .fetch_one(t.db.pool())
        .await
        .expect("job row")
        != 1
    {
        assert!(Instant::now() < deadline, "the job does not finish");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let pid = worker.0.id().to_string();
    let signal = Command::new("kill").args(["-TERM", &pid]).status();
    assert!(signal.expect("send SIGTERM").success());
    let status = loop {
        if let Some(status) = worker.0.try_wait().expect("worker status") {
            break status;
        }
        assert!(Instant::now() < deadline, "the worker ignores SIGTERM");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert!(status.success(), "{status}");
    let mut log = String::new();
    let mut stdout = worker.0.stdout.take().expect("stdout");
    stdout.read_to_string(&mut log).expect("worker log");
    assert!(!log.contains(SECRET), "{log}");
    println!("worker: {status}, log: {log:?}");
}

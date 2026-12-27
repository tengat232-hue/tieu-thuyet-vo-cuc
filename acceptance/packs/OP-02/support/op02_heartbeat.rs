//! The signal to the outside service: only while the database and the worker run,
//! without any data, and its address is in no line.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use platform::Secret;
use platform::testing::TestDb;
use server::heartbeat;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::common::{Gate, Proxy, listen, password, until};
use crate::program::Program;

const OK: &str = "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nOK";

/// Takes the place of the outside service on 127.0.0.1.
pub struct Outside {
    port: u16,
    heads: Arc<Mutex<Vec<String>>>,
    /// Answers for the next signals; then 200. An empty one: no answer at all.
    answers: Arc<Mutex<VecDeque<String>>>,
}

impl Outside {
    pub async fn start() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let outside = Self {
            port: listener.local_addr().unwrap().port(),
            heads: Arc::default(),
            answers: Arc::default(),
        };
        let heads = Arc::clone(&outside.heads);
        let answers = Arc::clone(&outside.answers);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let heads = Arc::clone(&heads);
                let answers = Arc::clone(&answers);
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    while !head.windows(4).any(|end| end == b"\r\n\r\n") {
                        let mut part = [0; 1_024];
                        let size = stream.read(&mut part).await.unwrap_or(0);
                        if size == 0 {
                            return;
                        }
                        head.extend_from_slice(&part[..size]);
                    }
                    let answer = answers.lock().unwrap().pop_front();
                    heads
                        .lock()
                        .unwrap()
                        .push(String::from_utf8_lossy(&head).into_owned());
                    let answer = answer.unwrap_or_else(|| OK.to_owned());
                    if answer.is_empty() {
                        std::future::pending::<()>().await;
                    }
                    let _ = stream.write_all(answer.as_bytes()).await;
                });
            }
        });
        outside
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/ping/bi-mat-4711", self.port)
    }

    pub fn seen(&self) -> usize {
        self.heads.lock().unwrap().len()
    }

    /// Waits for so many further signals.
    pub async fn more(&self, signals: usize) {
        let goal = self.seen() + signals;
        until("further signals", async || self.seen() >= goal).await;
    }

    fn next_answers(&self, answers: &[&str]) {
        let mut next = self.answers.lock().unwrap();
        next.extend(answers.iter().map(|answer| (*answer).to_owned()));
    }
}

fn secret(url: &str) -> Secret<Url> {
    Secret::new(Url::parse(url).unwrap())
}

#[tokio::test]
async fn follows_health() {
    assert_eq!(heartbeat::EVERY, Duration::from_secs(300));
    let (lines, _guard) = listen();
    let test = TestDb::new().await;
    let outside = Outside::start().await;
    {
        let proxy = Proxy::start().await;
        let db = proxy.db(test.name(), 2).await;
        let stop = CancellationToken::new();
        let every = Duration::from_millis(100);
        let running = tokio::spawn(heartbeat::run(
            db,
            secret(&outside.url()),
            every,
            stop.clone(),
        ));
        outside.more(3).await;
        // The database is stopped: no signal, however often it looks.
        proxy.set(Gate::Shut);
        proxy.tried(1).await;
        let before = outside.seen();
        proxy.tried(5).await;
        assert_eq!(outside.seen(), before, "a signal without a database");
        let stopped = lines.with("heartbeat stopped");
        assert_eq!(stopped.len(), 1, "one line for the outage: {stopped:?}");
        assert!(!stopped[0]["error"].as_str().unwrap().is_empty());
        // It comes back by itself.
        proxy.set(Gate::Open);
        outside.more(2).await;
        assert_eq!(lines.with("heartbeat works again").len(), 1);

        // The database hangs: it does not answer, and ends no connection either.
        proxy.set(Gate::Silent);
        tokio::time::sleep(Duration::from_millis(300)).await; // pack-lint: allow-sleep a signal that was on its way when the gate closed may still arrive
        let before = outside.seen();
        until("the hanging database is noticed", async || {
            lines.with("heartbeat stopped").len() == 2
        })
        .await;
        assert_eq!(outside.seen(), before, "a signal without an answer");
        proxy.set(Gate::Open);
        outside.more(1).await;
        stop.cancel();
        running.await.unwrap();
    }
    // The real program: the first signal at once, none after its end, and the
    // next as soon as it runs again.
    let url = outside.url();
    for _ in 0..2 {
        let before = outside.seen();
        let mut worker = Program::start("worker", test.name(), &[("VOCUC_HEARTBEAT_URL", &url)]);
        until("the first signal", async || outside.seen() > before).await;
        let output = worker.stop().await;
        assert_eq!(outside.seen(), before + 1, "every five minutes");
        assert!(!output.contains("bi-mat"), "the address is in the log");
        assert!(!output.contains("/ping/"), "the address is in the log");
    }
    assert!(!lines.text().contains("bi-mat"), "{}", lines.text());
    assert!(!lines.text().contains(&password()));
}

#[tokio::test]
async fn the_signal_carries_nothing() {
    let test = TestDb::new().await;
    let outside = Outside::start().await;
    let stop = CancellationToken::new();
    let running = tokio::spawn(heartbeat::run(
        test.db.clone(),
        secret(&outside.url()),
        Duration::from_millis(50),
        stop.clone(),
    ));
    outside.more(2).await;
    stop.cancel();
    running.await.unwrap();
    let heads = outside.heads.lock().unwrap().clone();
    assert_eq!(heads[0], heads[1], "nothing that changes");
    let head = heads[0].to_lowercase();
    assert!(
        head.starts_with("get /ping/bi-mat-4711 http/1.1\r\n"),
        "{head}"
    );
    assert!(head.ends_with("\r\n\r\n"), "a body: {head}");
    let (_, headers) = head.split_once("\r\n").unwrap();
    for line in headers.lines().filter(|line| !line.is_empty()) {
        let name = line.split(':').next().unwrap();
        let known = ["host", "accept", "user-agent", "connection"];
        assert!(known.contains(&name), "an unknown header: {line}");
    }
    assert!(!head.contains(test.name()) && !head.contains("vo-cuc"));
}

#[tokio::test]
async fn a_service_that_fails_stops_nothing() {
    let (lines, _guard) = listen();
    let test = TestDb::new().await;
    let elsewhere = Outside::start().await;
    let outside = Outside::start().await;
    let moved = format!(
        "HTTP/1.1 302 Found\r\nlocation: {}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
        elsewhere.url()
    );
    outside.next_answers(&[
        "HTTP/1.1 500 Oops\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
        &moved,
        "", // no answer: given up after 10 s
        OK,
    ]);
    let stop = CancellationToken::new();
    let running = tokio::spawn(heartbeat::run(
        test.db.clone(),
        secret(&outside.url()),
        Duration::from_millis(50),
        stop.clone(),
    ));
    outside.more(3).await;
    let started = Instant::now();
    outside.more(2).await;
    assert!(
        started.elapsed() > Duration::from_secs(8),
        "it gave up early"
    );
    assert!(started.elapsed() < Duration::from_secs(15), "it waited");
    stop.cancel();
    running.await.unwrap();

    assert_eq!(elsewhere.seen(), 0, "it follows no redirect");
    let failed = lines.with("heartbeat could not be sent");
    assert_eq!(failed.len(), 3, "500, 302, no answer: {failed:?}");
    for (line, status) in failed.iter().zip(["500", "302"]) {
        assert_eq!(line["level"], "WARN");
        assert!(line["error"].as_str().unwrap().contains(status), "{line}");
    }
    let text = lines.text();
    for part in ["bi-mat", "/ping/", "127.0.0.1"] {
        assert!(!text.contains(part), "the address is in the log: {text}");
    }
}

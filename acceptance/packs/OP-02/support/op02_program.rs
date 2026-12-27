//! The real program `vocuc`: what `serve` and `worker` start, and a log nobody reads.

use std::process::Stdio;
use std::time::{Duration, Instant};

use kernel::Timestamp;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::{Child, ChildStdout, Command};

use crate::common::{Gate, Proxy, direct_url, until};
use crate::site::Site;

/// `vocuc <mode>` with exactly these settings. Its output waits in the pipe until
/// somebody reads it.
pub struct Program {
    child: Child,
    output: ChildStdout,
    text: String,
}

impl Program {
    pub fn start(mode: &str, database: &str, more: &[(&str, &str)]) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vocuc"));
        command
            .arg(mode)
            .env_clear()
            .env("VOCUC_DATABASE_URL", direct_url(database))
            .env("VOCUC_PUBLIC_ORIGIN", "https://thuvienvocuc.example")
            .envs(more.iter().copied())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true);
        let mut child = command.spawn().expect("start vocuc");
        let output = child.stdout.take().expect("stdout");
        Self {
            child,
            output,
            text: String::new(),
        }
    }

    /// Reads the output until this text is in it.
    async fn says(&mut self, word: &str) {
        let reading = async {
            while !self.text.contains(word) {
                let mut part = [0; 4_096];
                let size = self.output.read(&mut part).await.unwrap();
                assert_ne!(size, 0, "the program ended: {}", self.text);
                self.text.push_str(&String::from_utf8_lossy(&part[..size]));
            }
        };
        tokio::time::timeout(Duration::from_secs(30), reading)
            .await
            .unwrap_or_else(|_| panic!("the program never said {word:?}"));
    }

    /// SIGTERM, then everything it has written.
    pub async fn stop(&mut self) -> String {
        self.terminate().await;
        self.rest().await
    }

    async fn terminate(&self) {
        let pid = self.child.id().expect("it runs").to_string();
        let kill = Command::new("kill").args(["-TERM", &pid]).status().await;
        assert!(kill.unwrap().success());
    }

    /// Reads to the end of the program.
    async fn rest(&mut self) -> String {
        let ending = async {
            let mut rest = Vec::new();
            self.output.read_to_end(&mut rest).await.unwrap();
            self.text.push_str(&String::from_utf8_lossy(&rest));
            self.child.wait().await.unwrap()
        };
        let status = tokio::time::timeout(Duration::from_secs(30), ending)
            .await
            .expect("it ends");
        assert!(status.success(), "{status}");
        self.text.clone()
    }
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.local_addr().unwrap().port()
}

/// The status of one request on a connection of its own; `None`: nobody listens.
async fn ask(port: u16, path: &str, id: &str) -> Option<u16> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.ok()?;
    let request = format!(
        "GET {path} HTTP/1.1\r\nhost: x\r\nx-request-id: {id}\r\nconnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).await.ok()?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.ok()?;
    answer.split(' ').nth(1)?.parse().ok()
}

async fn serve(database: &str, more: &[(&str, &str)]) -> (Program, u16) {
    let port = free_port();
    let bind = format!("127.0.0.1:{port}");
    let mut settings = vec![("VOCUC_BIND", bind.as_str())];
    settings.extend(more.iter().copied());
    let program = Program::start("serve", database, &settings);
    until("the server listens", async || {
        ask(port, "/health", "start").await == Some(200)
    })
    .await;
    (program, port)
}

#[tokio::test]
async fn a_log_that_nobody_reads_delays_no_request() {
    let site = Site::new().await;
    let (mut program, port) = serve(site.test.name(), &[]).await;
    // A pipe holds 64 KiB; this is about five times as much.
    let filler = "x".repeat(50);
    for number in 0..1_000 {
        let started = Instant::now();
        let id = format!("op02-{number:04}-{filler}");
        let answer = tokio::time::timeout(Duration::from_secs(3), ask(port, "/health", &id)).await;
        assert_eq!(answer, Ok(Some(200)), "request {number} waits for the log");
        assert!(started.elapsed() < Duration::from_secs(1), "{number}");
    }
    // Nothing was lost: 1,000 lines have room, and the end waits for the rest, for
    // up to 5 s. Here somebody reads after 2 s.
    program.terminate().await;
    let asked = Instant::now();
    while asked.elapsed() < Duration::from_secs(2) {
        let ended = program.child.try_wait().unwrap();
        assert_eq!(ended, None, "it ended before its last lines were written");
        tokio::time::sleep(Duration::from_millis(20)).await; // pack-lint: allow-sleep the program must stay for this long
    }
    let output = program.rest().await;
    for number in 0..1_000 {
        let id = format!("op02-{number:04}-{filler}");
        assert!(output.contains(&id), "the line of request {number} is lost");
    }
    assert!(!output.contains("log lines dropped"));
}

#[tokio::test]
async fn a_log_that_nobody_reads_does_not_stop_the_end() {
    let site = Site::new().await;
    let (mut program, port) = serve(site.test.name(), &[]).await;
    let id = "x".repeat(64);
    for _ in 0..600 {
        let answer = tokio::time::timeout(Duration::from_secs(3), ask(port, "/health", &id));
        assert_eq!(answer.await, Ok(Some(200)), "a request waits for the log");
    }
    program.terminate().await;
    let ending = tokio::time::timeout(Duration::from_secs(15), program.child.wait());
    let status = ending
        .await
        .expect("it waits for ever for a reader")
        .unwrap();
    assert!(status.success(), "{status}");
}

#[tokio::test]
async fn the_server_counts_its_errors() {
    let started = Instant::now();
    let site = Site::at(Timestamp::now()).await;
    let proxy = Proxy::start().await;
    let url = proxy.url(site.test.name());
    let settings = [("VOCUC_DATABASE_URL", url.as_str())];
    let (mut program, port) = serve(site.test.name(), &settings).await;
    assert_eq!(ask(port, "/api/v1/stories", "good").await, Some(200));
    proxy.set(Gate::Shut);
    for _ in 0..12 {
        assert_eq!(ask(port, "/api/v1/stories", "bad").await, Some(500));
    }
    proxy.set(Gate::Open);
    // The rest is stored at the end of the program.
    program.stop().await;
    site.wait(started.elapsed().as_secs() + 1);
    assert_eq!(site.round().await, ["BÁO ĐỘNG [errors]"]);
}

#[tokio::test]
async fn the_worker_runs_the_checks() {
    let site = Site::at(Timestamp::now()).await;
    site.sql("insert into platform.jobs (kind, finished_at, dead_at) values ('x', $1, $1)")
        .await;
    // Telegram is not configured, so the alert ends in this line.
    let mut program = Program::start("worker", site.test.name(), &[]);
    program.says("alerts not configured; alert dropped").await;
    let output = program.stop().await;
    let watched = "VOCUC_STATE_DIR is not set; backup and certificate are not watched";
    assert_eq!(output.matches(watched).count(), 1, "{output}");
    assert!(output.contains("VOCUC_HEARTBEAT_URL is not set; no signal is sent"));
}

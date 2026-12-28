//! Shared by the acceptance tests of PL-03: captured log lines, a mail server
//! and a web server that answer what a test wants, and a real Mailpit.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file.
#![allow(dead_code)]

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

/// Says which part a test program plays when a test starts itself again.
pub const PART: &str = "VOCUC_PL03_PART";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A new random number in `0..below` on every call.
pub fn random(below: u64) -> u64 {
    RandomState::new().build_hasher().finish() % below
}

// --- log lines ---------------------------------------------------------------

/// Every log line of this process, from the most detailed level on.
#[derive(Clone)]
pub struct Logs(Arc<Mutex<Vec<u8>>>);

impl Write for Logs {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        lock(&self.0).extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Logs {
    /// Installs the subscriber of the real program, once for the process.
    pub fn capture() -> Self {
        static LOGS: OnceLock<Logs> = OnceLock::new();
        LOGS.get_or_init(|| {
            let logs = Self(Arc::default());
            let writer = logs.clone();
            let subscriber = platform::json_subscriber("trace", move || writer.clone());
            tracing::subscriber::set_global_default(subscriber).expect("the only subscriber");
            tracing::info!("log capture works");
            assert!(logs.text().contains("log capture works"));
            logs
        })
        .clone()
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&lock(&self.0)).into_owned()
    }

    /// The lines of one level that were written after `mark`.
    pub fn lines(&self, mark: usize, level: &str) -> Vec<String> {
        let level = format!("\"level\":\"{level}\"");
        self.text()[mark..]
            .lines()
            .filter(|line| line.contains(&level))
            .map(str::to_owned)
            .collect()
    }

    pub fn mark(&self) -> usize {
        self.text().len()
    }
}

// --- a mail server that answers what the test wants ----------------------------

/// What the mail server does. `answers` replaces the friendly answer to every
/// line that starts with the given word; `""` is the greeting and `"."` the end
/// of the mail. A line break inside an answer is written as `\r\n`.
#[derive(Clone, Default)]
pub struct Script {
    pub login: bool,
    pub starttls: bool,
    pub silent: bool,
    pub pause: Duration,
    pub answers: Vec<(&'static str, String)>,
}

#[derive(Default)]
struct Heard {
    connections: AtomicUsize,
    lines: Mutex<Vec<String>>,
    after_starttls: Mutex<Vec<u8>>,
}

pub struct MailServer {
    pub port: u16,
    heard: Arc<Heard>,
}

impl MailServer {
    /// Listens on every address of this machine.
    pub fn start(script: Script) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).expect("a free port");
        let port = listener.local_addr().expect("its address").port();
        let heard = Arc::new(Heard::default());
        let shared = Arc::clone(&heard);
        thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                shared.connections.fetch_add(1, Ordering::SeqCst);
                let (script, heard) = (script.clone(), Arc::clone(&shared));
                // An error only means that the other side has gone away.
                thread::spawn(move || drop(talk(&stream, &script, &heard)));
            }
        });
        Self { port, heard }
    }

    pub fn connections(&self) -> usize {
        self.heard.connections.load(Ordering::SeqCst)
    }

    /// Every line that a client has sent, commands and mails.
    pub fn lines(&self) -> Vec<String> {
        lock(&self.heard.lines).clone()
    }

    /// The first byte after `STARTTLS` was accepted, once for each connection.
    pub fn after_starttls(&self) -> Vec<u8> {
        lock(&self.heard.after_starttls).clone()
    }
}

fn talk(stream: &TcpStream, script: &Script, heard: &Heard) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(90)))?;
    let mut input = BufReader::new(stream);
    let mut output = stream;
    if script.silent {
        // Accepts, reads and never answers, until the client gives up.
        std::io::copy(&mut input, &mut std::io::sink())?;
        return Ok(());
    }
    let mut answer = |word: &str, friendly: &str| {
        thread::sleep(script.pause);
        let own = script.answers.iter().find(|(w, _)| *w == word);
        let text = own.map_or(friendly, |(_, text)| text.as_str());
        output.write_all(format!("{text}\r\n").as_bytes())?;
        Ok::<bool, std::io::Error>(text.starts_with(['2', '3']))
    };
    let mut in_mail = false;
    answer("", "220 mail.example.com ready")?;
    loop {
        let mut raw = Vec::new();
        if input.read_until(b'\n', &mut raw)? == 0 {
            return Ok(());
        }
        let line = String::from_utf8_lossy(&raw).trim_end().to_owned();
        lock(&heard.lines).push(line.clone());
        if in_mail {
            if line == "." {
                in_mail = false;
                answer(".", "250 2.0.0 queued")?;
            }
            continue;
        }
        let word = line.split([' ', ':']).next().unwrap_or_default();
        match word.to_ascii_uppercase().as_str() {
            "EHLO" => {
                let mut offer = String::from("250-mail.example.com\r\n250-8BITMIME\r\n");
                if script.starttls {
                    offer.push_str("250-STARTTLS\r\n");
                }
                if script.login {
                    offer.push_str("250-AUTH PLAIN LOGIN\r\n");
                }
                offer.push_str("250 SMTPUTF8");
                answer("EHLO", &offer)?;
            }
            "STARTTLS" => {
                if answer("STARTTLS", "220 2.0.0 go ahead")? {
                    let mut first = [0; 1];
                    input.read_exact(&mut first)?;
                    lock(&heard.after_starttls).push(first[0]);
                    return Ok(());
                }
            }
            "AUTH" => {
                answer("AUTH", "235 2.7.0 welcome")?;
            }
            "DATA" => in_mail = answer("DATA", "354 go ahead")?,
            "MAIL" => {
                answer("MAIL", "250 2.1.0 ok")?;
            }
            "RCPT" => {
                answer("RCPT", "250 2.1.5 ok")?;
            }
            "QUIT" => {
                answer("QUIT", "221 2.0.0 bye")?;
                return Ok(());
            }
            _ => {
                answer("", "250 2.0.0 ok")?;
            }
        }
    }
}

/// An address of this machine that is not the loopback address. Choosing the
/// way to an address of RFC 5737 sends nothing.
pub fn own_address() -> IpAddr {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).expect("a socket");
    socket
        .connect((Ipv4Addr::new(192, 0, 2, 1), 9))
        .expect("this test needs a network interface besides the loopback");
    let address = socket.local_addr().expect("its address").ip();
    assert!(!address.is_loopback() && !address.is_unspecified());
    address
}

// --- a web server that answers what the test wants -------------------------------

#[derive(Clone, Debug)]
pub struct Request {
    /// `POST /siteverify HTTP/1.1`
    pub line: String,
    pub body: String,
}

impl Request {
    /// A field of the body, sent as a form or as JSON.
    pub fn field(&self, name: &str) -> Option<String> {
        if let Ok(json) = serde_json::from_str::<Value>(&self.body) {
            return json[name].as_str().map(str::to_owned);
        }
        url::form_urlencoded::parse(self.body.as_bytes())
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    }
}

/// Parts of an answer, each written after its pause.
pub type Answer = Vec<(Duration, String)>;

/// A whole answer at once. `headers` are full lines, each with its `\r\n`.
pub fn http(status: u16, headers: &str, body: &str) -> Answer {
    let length = body.len();
    vec![(
        Duration::ZERO,
        format!(
            "HTTP/1.1 {status} Status\r\ncontent-type: application/json\r\n\
             content-length: {length}\r\nconnection: close\r\n{headers}\r\n{body}"
        ),
    )]
}

pub struct WebServer {
    pub address: SocketAddr,
    requests: Arc<Mutex<Vec<Request>>>,
}

impl WebServer {
    pub fn start(answer: impl Fn(&Request) -> Answer + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a free port");
        let address = listener.local_addr().expect("its address");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let shared = Arc::clone(&requests);
        let answer = Arc::new(answer);
        thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let (answer, requests) = (Arc::clone(&answer), Arc::clone(&shared));
                // An error only means that the other side has gone away.
                thread::spawn(move || drop(serve(stream, &*answer, &requests)));
            }
        });
        Self { address, requests }
    }

    pub fn requests(&self) -> Vec<Request> {
        lock(&self.requests).clone()
    }

    pub fn url(&self, path: &str) -> url::Url {
        format!("http://{}{path}", self.address)
            .parse()
            .expect("a valid address")
    }
}

fn serve(
    mut stream: TcpStream,
    answer: &dyn Fn(&Request) -> Answer,
    requests: &Mutex<Vec<Request>>,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut input = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    input.read_line(&mut line)?;
    let mut length = 0;
    loop {
        let mut header = String::new();
        if input.read_line(&mut header)? == 0 || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0; length];
    input.read_exact(&mut body)?;
    let request = Request {
        line: line.trim().to_owned(),
        body: String::from_utf8_lossy(&body).into_owned(),
    };
    lock(requests).push(request.clone());
    for (pause, part) in answer(&request) {
        thread::sleep(pause);
        stream.write_all(part.as_bytes())?;
        stream.flush()?;
    }
    Ok(())
}

// --- Mailpit -----------------------------------------------------------------------

const MAILPIT: &str = "axllent/mailpit:v1.35.1@sha256:1f1a10999bb1ff72519f4d2693b1e08d878dd90f3beeb6abb5ecf1889f960721";

fn docker(args: &[&str]) -> String {
    let output = Command::new("docker")
        .args(args)
        .output()
        .expect("this test needs Docker, for a real mail server");
    assert!(
        output.status.success(),
        "docker {}: {}",
        args[0],
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// A real mail server in a container of its own, with free ports.
pub struct Mailpit {
    container: String,
    /// Port of the mail server, on the address given to `start`.
    pub port: u16,
    web: u16,
    http: reqwest::Client,
}

impl Mailpit {
    pub async fn start(address: IpAddr, options: &[&str]) -> Self {
        let mail_port = format!("{address}::1025");
        // It ends by itself after 5 minutes, also when the test was killed.
        let mut args = vec![
            "run",
            "--detach",
            "--rm",
            "--memory=64m",
            "--publish",
            &mail_port,
            "--publish=127.0.0.1::8025",
            "--entrypoint=timeout",
            MAILPIT,
            "300",
            "/mailpit",
            "--smtp-disable-rdns",
        ];
        args.extend(options);
        let container = docker(&args);
        let port = |inside: &str| {
            let answer = docker(&["port", &container, inside]);
            let port = answer.lines().next().and_then(|l| l.rsplit(':').next());
            port.and_then(|p| p.parse().ok()).expect("a port")
        };
        let server = Self {
            port: port("1025/tcp"),
            web: port("8025/tcp"),
            http: reqwest::Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(5))
                .build()
                .expect("a client"),
            container,
        };
        let deadline = Instant::now() + Duration::from_secs(60);
        while !(greets(address, server.port) && server.get("/readyz").await.is_some()) {
            assert!(Instant::now() < deadline, "Mailpit does not start");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        server
    }

    async fn get(&self, path: &str) -> Option<String> {
        let url = format!("http://127.0.0.1:{}{path}", self.web);
        let answer = self.http.get(url).send().await.ok()?;
        answer.status().is_success().then_some(())?;
        answer.text().await.ok()
    }

    async fn json(&self, path: &str) -> Value {
        let text = self.get(path).await.expect("Mailpit answers");
        serde_json::from_str(&text).expect("JSON")
    }

    /// The mails that have arrived, the newest first: what Mailpit reads in
    /// each, and its source.
    pub async fn mails(&self) -> Vec<(Value, String)> {
        let list = self.json("/api/v1/messages?limit=100").await;
        let mut mails = Vec::new();
        for entry in list["messages"].as_array().expect("a list") {
            let id = entry["ID"].as_str().expect("an id");
            let mail = self.json(&format!("/api/v1/message/{id}")).await;
            let source = self.get(&format!("/api/v1/message/{id}/raw")).await;
            mails.push((mail, source.expect("the source")));
        }
        mails
    }
}

impl Drop for Mailpit {
    fn drop(&mut self) {
        let _ = Command::new("docker")
            .args(["rm", "--force", &self.container])
            .output();
    }
}

fn greets(address: IpAddr, port: u16) -> bool {
    ehlo(address, port).is_some()
}

/// What a mail server offers after `EHLO`.
pub fn ehlo(address: IpAddr, port: u16) -> Option<String> {
    let stream = TcpStream::connect((address, port)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut input = BufReader::new(&stream);
    let mut line = String::new();
    input.read_line(&mut line).ok()?;
    line.starts_with("220").then_some(())?;
    (&stream).write_all(b"EHLO test.example.com\r\n").ok()?;
    let mut offer = String::new();
    loop {
        line.clear();
        input.read_line(&mut line).ok()?;
        offer.push_str(&line);
        if !line.starts_with("250-") {
            return line.starts_with("250").then_some(offer);
        }
    }
}

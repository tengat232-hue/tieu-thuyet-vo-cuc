//! Shared by the acceptance tests of OP-02: captured log lines, a gate in front
//! of the database, settings. The pack installs one copy in each of two crates.

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use platform::{Config, Db};
use serde_json::Value;
use tokio::io::copy_bidirectional;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tracing::subscriber::DefaultGuard;
use url::Url;

// --- waiting -------------------------------------------------------------------

/// Asks again every 10 ms until `done`; fails after 30 s. This is no sleep that
/// hopes for the best: the condition ends the wait.
pub async fn until(what: &str, mut done: impl AsyncFnMut() -> bool) {
    let waiting = async {
        while !done().await {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(30), waiting)
        .await
        .unwrap_or_else(|_| panic!("did not happen within 30 s: {what}"));
}

// --- log lines -----------------------------------------------------------------

#[derive(Clone, Default)]
pub struct Lines(Arc<Mutex<Vec<u8>>>);

impl io::Write for Lines {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Lines {
    type Writer = Self;

    fn make_writer(&'a self) -> Self {
        self.clone()
    }
}

impl Lines {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }

    pub fn json(&self) -> Vec<Value> {
        self.text()
            .lines()
            .map(|line| serde_json::from_str(line).expect("a log line is one JSON object"))
            .collect()
    }

    /// The lines with exactly this message.
    pub fn with(&self, message: &str) -> Vec<Value> {
        let mut lines = self.json();
        lines.retain(|line| line["message"] == message);
        lines
    }
}

/// Collects the log lines of this thread. A test with it needs the runtime
/// `current_thread` (the default), so that every task runs on the thread.
pub fn listen() -> (Lines, DefaultGuard) {
    let lines = Lines::default();
    let subscriber = platform::json_subscriber("info", lines.clone());
    let guard = tracing::subscriber::set_default(subscriber);
    (lines, guard)
}

// --- a gate in front of PostgreSQL -----------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Gate {
    /// Everything goes through.
    Open,
    /// Every connection ends at once, the open ones too: PostgreSQL has stopped.
    Shut,
    /// Connections stay open and nobody answers: the machine hangs.
    Silent,
}

pub struct Proxy {
    pub port: u16,
    gate: watch::Sender<Gate>,
    accepted: Arc<AtomicUsize>,
    listener: tokio::task::JoinHandle<()>,
}

fn admin_url() -> Url {
    let admin = std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL");
    Url::parse(&admin).expect("a database URL")
}

/// The password of the test database: no error and no line may show it.
pub fn password() -> String {
    let url = admin_url();
    url.password().expect("a password").to_owned()
}

async fn carry(mut inside: TcpStream, target: (String, u16), mut gate: watch::Receiver<Gate>) {
    loop {
        let now = *gate.borrow_and_update();
        match now {
            Gate::Shut => return,
            Gate::Open => break,
            Gate::Silent => {
                if gate.changed().await.is_err() {
                    return;
                }
            }
        }
    }
    let Ok(mut outside) = TcpStream::connect(target).await else {
        return;
    };
    tokio::select! {
        _ = copy_bidirectional(&mut inside, &mut outside) => {}
        _ = gate.changed() => {
            // Silent: hold the connection, without a byte, until the next change.
            let now = *gate.borrow_and_update();
            if now == Gate::Silent {
                let _ = gate.changed().await;
            }
        }
    }
}

impl Proxy {
    pub async fn start() -> Self {
        let admin = admin_url();
        let host = admin.host_str().expect("a host").to_owned();
        let target = (host, admin.port().unwrap_or(5432));
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (gate, seen) = watch::channel(Gate::Open);
        let accepted = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&accepted);
        let listener = tokio::spawn(async move {
            while let Ok((inside, _)) = listener.accept().await {
                counter.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(carry(inside, target.clone(), seen.clone()));
            }
        });
        Self {
            port,
            gate,
            accepted,
            listener,
        }
    }

    pub fn set(&self, gate: Gate) {
        self.gate.send(gate).expect("the proxy runs");
    }

    /// Nobody listens any more: "connection refused".
    pub async fn stop_listening(&mut self) {
        self.listener.abort();
        // The port is closed only when the task is gone.
        (&mut self.listener).await.expect_err("aborted");
        self.gate.send(Gate::Shut).ok();
    }

    /// How many connections were tried so far.
    pub fn accepted(&self) -> usize {
        self.accepted.load(Ordering::SeqCst)
    }

    /// Waits until somebody has tried `more` further connections.
    pub async fn tried(&self, more: usize) {
        let goal = self.accepted() + more;
        until("further connections", async || self.accepted() >= goal).await;
    }

    pub fn url(&self, database: &str) -> String {
        let mut url = admin_url();
        url.set_host(Some("127.0.0.1")).unwrap();
        url.set_port(Some(self.port)).unwrap();
        url.set_path(&format!("/{database}"));
        url.to_string()
    }

    pub async fn db(&self, database: &str, pool: u32) -> Db {
        let pool = pool.to_string();
        let config = settings(&[
            ("VOCUC_DATABASE_URL", &self.url(database)),
            ("VOCUC_DB_POOL", &pool),
        ])
        .expect("valid settings");
        Db::connect(&config).await.expect("connect")
    }
}

// --- settings --------------------------------------------------------------------

pub fn direct_url(database: &str) -> String {
    let mut url = admin_url();
    url.set_path(&format!("/{database}"));
    url.to_string()
}

/// The two settings that every program needs, and those given.
pub fn settings(more: &[(&str, &str)]) -> Result<Config, platform::ConfigError> {
    let mut map = HashMap::from([
        ("VOCUC_DATABASE_URL", "postgres://u@127.0.0.1:1/x"),
        ("VOCUC_PUBLIC_ORIGIN", "https://thuvienvocuc.example"),
    ]);
    map.extend(more.iter().copied());
    let owned = map
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect();
    Config::from_map(&owned)
}

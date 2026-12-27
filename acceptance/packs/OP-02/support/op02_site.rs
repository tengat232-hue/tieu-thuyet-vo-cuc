//! A site with nothing wrong, an alerter that remembers, and a clock that the
//! tests move.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::get;
use kernel::{Clock, FixedClock, Timestamp};
use platform::Db;
use platform::ports::{Alert, Alerter, PortError};
use platform::testing::TestDb;
use serde_json::{Value, json};
use server::alerts::{Alerts, Disk, RequestCounts, Sources};
use sqlx::types::time::OffsetDateTime;
use tower::ServiceExt;

pub const HOUR: i64 = 3_600;
pub const DAY: i64 = 24 * HOUR;

/// What Telegram does with an alert.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    Never,
}

/// Takes the place of Telegram.
pub struct Phone {
    sent: Mutex<Vec<String>>,
    asked: Mutex<Vec<String>>,
    /// The first rule whose word is in the text decides; otherwise yes.
    rules: Mutex<Vec<(&'static str, Answer)>>,
}

#[async_trait::async_trait]
impl Alerter for Phone {
    async fn alert(&self, alert: Alert) -> Result<(), PortError> {
        let rules = self.rules.lock().unwrap().clone();
        let answer = rules
            .iter()
            .find(|(word, _)| alert.text.contains(word))
            .map_or(Answer::Yes, |(_, answer)| *answer);
        self.asked.lock().unwrap().push(alert.text.clone());
        match answer {
            Answer::Yes => {
                self.sent.lock().unwrap().push(alert.text);
                Ok(())
            }
            Answer::No => Err(PortError::Unavailable("Telegram: HTTP 503".to_owned())),
            Answer::Never => std::future::pending().await,
        }
    }
}

impl Phone {
    pub fn rule(&self, rules: &[(&'static str, Answer)]) {
        *self.rules.lock().unwrap() = rules.to_vec();
    }

    /// The first lines of what arrived since the last call.
    pub fn take(&self) -> Vec<String> {
        let texts = std::mem::take(&mut *self.sent.lock().unwrap());
        let mut heads: Vec<String> = texts
            .iter()
            .map(|text| {
                assert!(text.chars().count() <= 1_000, "too long: {text}");
                text.lines().next().unwrap_or_default().to_owned()
            })
            .collect();
        heads.sort();
        heads
    }

    /// The second line of the newest message.
    pub fn detail(&self) -> String {
        let asked = self.asked.lock().unwrap();
        let text = asked.last().expect("a message");
        text.lines().nth(1).unwrap_or_default().to_owned()
    }

    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

pub struct Site {
    pub test: TestDb,
    pub clock: Arc<FixedClock>,
    pub phone: Arc<Phone>,
    pub dir: PathBuf,
    disk: Arc<Mutex<Option<Disk>>>,
}

impl Drop for Site {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Site {
    pub async fn new() -> Self {
        Self::at(serde_json::from_value(json!("2027-01-15T10:00:00Z")).unwrap()).await
    }

    pub async fn at(start: Timestamp) -> Self {
        let test = TestDb::new().await;
        let dir = std::env::temp_dir().join(format!("op02-{}", test.name()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let site = Self {
            test,
            clock: Arc::new(FixedClock::new(start)),
            phone: Arc::new(Phone {
                sent: Mutex::default(),
                asked: Mutex::default(),
                rules: Mutex::default(),
            }),
            dir,
            disk: Arc::default(),
        };
        site.set_disk(Some((100, 1_000)));
        site.reports();
        site
    }

    /// The host has just written its two files, and all is well.
    pub fn reports(&self) {
        self.write("backup.json", &self.backup(HOUR, Some(60), 0));
        self.write("certificate.json", &self.certificate(60 * DAY));
    }

    pub fn write(&self, file: &str, content: &str) {
        std::fs::write(self.dir.join(file), content).unwrap();
    }

    /// A moment so many seconds from now, as text.
    pub fn moment(&self, seconds: i64) -> Value {
        let then = self.clock.now().as_offset().unix_timestamp() + seconds;
        let then = OffsetDateTime::from_unix_timestamp(then).unwrap();
        serde_json::to_value(Timestamp::from_offset(then)).unwrap()
    }

    pub fn backup(&self, age: i64, collected: Option<i64>, waiting: u64) -> String {
        json!({
            "backup_at": self.moment(-age),
            "collected_at": collected.map(|age| self.moment(-age)),
            "waiting_bytes": waiting,
        })
        .to_string()
    }

    pub fn certificate(&self, left: i64) -> String {
        json!({ "expires_at": self.moment(left) }).to_string()
    }

    /// (used, capacity); `None`: the disk cannot be read.
    pub fn set_disk(&self, disk: Option<(u64, u64)>) {
        *self.disk.lock().unwrap() = disk.map(|(used, capacity)| Disk { used, capacity });
    }

    /// The checks as one process has them. Every call is a new process.
    pub fn alerts(&self) -> Alerts {
        self.alerts_with(self.test.db.clone())
    }

    pub fn alerts_with(&self, db: Db) -> Alerts {
        let disk = Arc::clone(&self.disk);
        let sources = Sources {
            state_dir: Some(self.dir.clone()),
            disk: Arc::new(move || {
                let disk = *disk.lock().unwrap();
                disk.ok_or_else(|| std::io::Error::other("mount point of bi-mat"))
            }),
        };
        let phone: Arc<dyn Alerter> = self.phone.clone();
        let clock: Arc<dyn Clock> = self.clock.clone();
        Alerts::new(db, phone, clock, sources)
    }

    /// One round of checks after a restart, and what the owner gets.
    pub async fn round(&self) -> Vec<String> {
        self.alerts().round().await.expect("the round works");
        self.phone.take()
    }

    pub fn wait(&self, seconds: u64) {
        self.clock.advance(Duration::from_secs(seconds));
    }

    /// SQL with `$1` = now.
    pub async fn sql(&self, sql: &str) {
        sqlx::query(sql)
            .bind(self.clock.now().as_offset())
            .execute(self.test.db.pool())
            .await
            .expect(sql);
    }

    /// An urgent job that has waited too long.
    pub async fn stuck_job(&self) {
        self.sql(
            "insert into platform.jobs (kind, lane, run_at)
             values ('op02.stuck', 0, $1::timestamptz - interval '10 minutes')",
        )
        .await;
    }

    pub async fn job_done(&self) {
        self.sql("update platform.jobs set finished_at = $1 where kind = 'op02.stuck'")
            .await;
    }

    pub fn counts(&self) -> Arc<RequestCounts> {
        let clock: Arc<dyn Clock> = self.clock.clone();
        Arc::new(RequestCounts::new(clock))
    }

    /// So many requests in this minute, `errors` of them with a 500, and stored.
    pub async fn traffic(&self, errors: usize, total: usize) {
        let counts = self.counts();
        let app = counts.count(answers());
        ask(&app, "/broken", errors).await;
        ask(&app, "/good", total - errors).await;
        counts.flush(&self.test.db).await.expect("stored");
    }
}

/// Every kind of answer; `/health` and `/ready` are the probes.
pub fn answers() -> Router {
    Router::new()
        .route("/good", get(|| async { "good" }))
        .route("/health", get(|| async { "good" }))
        .route("/ready", get(|| async { StatusCode::SERVICE_UNAVAILABLE }))
        .route(
            "/broken",
            get(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
        )
        .route("/busy", get(|| async { StatusCode::SERVICE_UNAVAILABLE }))
        .route("/missing", get(|| async { StatusCode::NOT_FOUND }))
}

pub async fn ask(app: &Router, path: &str, times: usize) {
    for _ in 0..times {
        let request = Request::get(path).body(Body::empty()).unwrap();
        app.clone().oneshot(request).await.unwrap();
    }
}

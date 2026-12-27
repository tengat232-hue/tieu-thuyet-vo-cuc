//! Shared by the acceptance tests of MD-01 in `media` and in `server`: a site with a
//! database, a clock, a store that writes down what it is asked, and people who send
//! pictures.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/MD-01/`.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes, to_bytes};
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Request, request};
use kernel::{Actor, Capability, Clock, FixedClock, RoleKey, Timestamp, UserId};
use platform::jobs::{
    JobContext, JobError, JobHandlerDef, WorkerOptions, run_worker_with_registry,
};
use platform::ports::{FakeObjectStore, ObjectKey, ObjectStore, PortError};
use platform::testing::TestDb;
use platform::{AppState, Config, ModuleDef, Ports, Registry, SubscriptionDef};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

use crate::app;

pub const ORIGIN: &str = "https://vocuc.example";
pub const HOUR: u64 = 3_600;
pub const DAY: u64 = 24 * HOUR;
/// 5 MB, as PL-02 counts them.
pub const LARGEST: usize = 5 * 1024 * 1024;

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

pub fn start() -> Timestamp {
    serde_json::from_str("\"2027-01-15T10:00:00Z\"").unwrap()
}

// ---------------------------------------------------------------------------------------
// People

#[derive(Clone)]
pub struct Person {
    pub id: UserId,
    capabilities: Vec<Capability>,
    verified: bool,
}

/// Like `chi` and `dung`: may send pictures. A new account each time.
pub fn author() -> Person {
    Person {
        id: UserId::new(),
        capabilities: vec![Capability::MediaUpload],
        verified: true,
    }
}

/// Like `binh`: logged in, but no author.
pub fn reader() -> Person {
    Person {
        capabilities: Vec::new(),
        ..author()
    }
}

/// Like `lan`: the address is not confirmed.
pub fn unverified() -> Person {
    Person {
        verified: false,
        ..author()
    }
}

/// A request from the browser of this person; `None` is a guest.
pub fn from(method: &str, uri: &str, person: Option<&Person>) -> request::Builder {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header("origin", ORIGIN)
        .header("cookie", "__Host-vc_csrf=acc-token")
        .header("x-csrf-token", "acc-token")
        .extension(ConnectInfo(SocketAddr::from(([203, 0, 113, 7], 9))));
    match person {
        None => request,
        Some(person) => request.extension(Actor::User {
            id: person.id,
            roles: vec![RoleKey("author".to_owned())],
            capabilities: person.capabilities.iter().copied().collect(),
            verified: person.verified,
            mfa_at: None,
            is_owner: false,
        }),
    }
}

/// An upload with a length and a hash of the caller's choice.
pub fn upload(person: &Person, length: usize, hash: &str, body: Body) -> Request<Body> {
    from("POST", "/api/v1/media?purpose=cover", Some(person))
        .header("content-type", "application/octet-stream")
        .header("content-length", length)
        .header("x-content-sha256", hash)
        .body(body)
        .unwrap()
}

/// A body that must not be read.
pub fn untouchable() -> Body {
    type Part = Option<Result<Bytes, axum::Error>>;
    let parts = futures::stream::poll_fn(|_| -> Poll<Part> { panic!("the body was read") });
    Body::from_stream(parts)
}

// ---------------------------------------------------------------------------------------
// The store

/// Holds the first call of one kind until the test lets it go.
pub struct Gate {
    call: &'static str,
    waiting: AtomicBool,
    first: Mutex<Option<String>>,
    reached: Notify,
    open: Notify,
}

impl Gate {
    /// The key of the call that stands here.
    pub async fn reached(&self) -> String {
        soon(self.call, self.reached.notified()).await;
        self.first.lock().unwrap().clone().unwrap()
    }

    pub fn open(&self) {
        self.open.notify_one();
    }

    async fn stand(&self, call: &str, key: &ObjectKey) {
        if call == self.call && self.waiting.swap(false, Ordering::SeqCst) {
            *self.first.lock().unwrap() = Some(key.as_str().to_owned());
            self.reached.notify_one();
            self.open.notified().await;
        }
    }
}

pub struct Shelf {
    inner: Arc<dyn ObjectStore>,
    asked: Mutex<Vec<String>>,
    pub broken: AtomicBool,
    pub full: AtomicBool,
    gate: Mutex<Option<Arc<Gate>>>,
}

impl Shelf {
    pub fn new(inner: Arc<dyn ObjectStore>) -> Arc<Self> {
        Arc::new(Self {
            inner,
            asked: Mutex::default(),
            broken: AtomicBool::new(false),
            full: AtomicBool::new(false),
            gate: Mutex::default(),
        })
    }

    /// Stops the first `call`: `put`, `after put` (the file is there) or `delete`.
    pub fn gate(&self, call: &'static str) -> Arc<Gate> {
        let gate = Arc::new(Gate {
            call,
            waiting: AtomicBool::new(true),
            first: Mutex::default(),
            reached: Notify::new(),
            open: Notify::new(),
        });
        *self.gate.lock().unwrap() = Some(gate.clone());
        gate
    }

    /// What was asked since the last call, like `get v/…`.
    pub fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }

    fn ask(&self, what: &str, key: &str) -> Result<(), PortError> {
        self.asked.lock().unwrap().push(format!("{what} {key}"));
        if self.broken.load(Ordering::SeqCst) {
            return Err(PortError::Unavailable("the disk is gone".to_owned()));
        }
        if what == "put" && self.full.load(Ordering::SeqCst) {
            return Err(PortError::StorageFull);
        }
        Ok(())
    }

    async fn stand(&self, call: &str, key: &ObjectKey) {
        let gate = self.gate.lock().unwrap().clone();
        if let Some(gate) = gate {
            gate.stand(call, key).await;
        }
    }

    /// Everything that is stored, without writing it down.
    pub async fn everything(&self) -> BTreeMap<String, Bytes> {
        let mut found = BTreeMap::new();
        for prefix in ["orig/", "v/"] {
            for key in self.inner.list(prefix).await.expect("list") {
                let bytes = self.inner.get(&key).await.expect("get").expect("a file");
                found.insert(key.as_str().to_owned(), bytes);
            }
        }
        found
    }

    /// The names of the files of one picture: `orig/<hash>` and `v/<hash>/…`.
    pub async fn files_of(&self, hash: &str) -> Vec<String> {
        let all = self.everything().await;
        all.into_keys().filter(|key| key.contains(hash)).collect()
    }
}

#[async_trait::async_trait]
impl ObjectStore for Shelf {
    async fn put(&self, key: &ObjectKey, bytes: Bytes) -> Result<(), PortError> {
        self.ask("put", key.as_str())?;
        self.stand("put", key).await;
        let done = self.inner.put(key, bytes).await;
        self.stand("after put", key).await;
        done
    }

    async fn get(&self, key: &ObjectKey) -> Result<Option<Bytes>, PortError> {
        self.ask("get", key.as_str())?;
        self.inner.get(key).await
    }

    async fn delete(&self, key: &ObjectKey) -> Result<(), PortError> {
        self.ask("delete", key.as_str())?;
        self.stand("delete", key).await;
        self.inner.delete(key).await
    }

    async fn list(&self, prefix: &str) -> Result<Vec<ObjectKey>, PortError> {
        self.ask("list", prefix)?;
        self.inner.list(prefix).await
    }
}

/// Nothing in these tests waits for ever.
pub async fn soon<F: Future>(name: &str, what: F) -> F::Output {
    tokio::time::timeout(Duration::from_secs(20), what)
        .await
        .unwrap_or_else(|_| panic!("{name}: still waiting after 20 s"))
}

// ---------------------------------------------------------------------------------------
// The site

pub struct Answer {
    pub status: u16,
    pub headers: HeaderMap,
    pub bytes: Bytes,
}

impl Answer {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.bytes).unwrap_or_default()
    }

    pub fn code(&self) -> String {
        let body = self.json();
        body["error"]["code"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }

    pub fn seen(&self) -> (u16, String) {
        (self.status, self.code())
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        let mut all = self.headers.get_all(name).iter();
        let first = all.next().map(|v| v.to_str().expect("text"));
        assert!(all.next().is_none(), "{name} is there twice");
        first
    }

    #[track_caller]
    pub fn assert_is(&self, status: u16, code: &str, name: &str) {
        let body = String::from_utf8_lossy(&self.bytes);
        assert_eq!(self.seen(), (status, code.to_owned()), "{name}: {body}");
    }
}

pub type Work = Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>>;

fn ear(_: JobContext, _: Value) -> Work {
    Box::pin(async { Ok(()) })
}

/// Listens to the event of this module, so that each one leaves a job behind.
const HEARD: &str = "md01.heard";
const EAR: ModuleDef = ModuleDef {
    name: "md01",
    routes: |r| r,
    openapi: utoipa::openapi::OpenApi::default,
    jobs: &[JobHandlerDef {
        kind: HEARD,
        handler: ear,
        timeout: Duration::from_secs(5),
    }],
    subscriptions: &[SubscriptionDef {
        event_kind: "media.processed.v1",
        handler_kind: HEARD,
    }],
    schedules: &[],
    error_codes: &[],
    background: &[],
};

pub struct Site {
    pub router: Router,
    pub clock: Arc<FixedClock>,
    pub state: AppState,
    pub shelf: Arc<Shelf>,
    _db: TestDb,
}

impl Site {
    pub async fn new() -> Self {
        Self::with(Arc::new(FakeObjectStore::default()), start()).await
    }

    pub async fn with(store: Arc<dyn ObjectStore>, now: Timestamp) -> Self {
        let db = TestDb::new().await;
        let settings = HashMap::from([
            (
                "VOCUC_DATABASE_URL".to_owned(),
                "postgres://app@127.0.0.1:1/vocuc".to_owned(),
            ),
            ("VOCUC_PUBLIC_ORIGIN".to_owned(), ORIGIN.to_owned()),
            ("VOCUC_COOKIE_KEY".to_owned(), "01".repeat(32)),
            ("VOCUC_MFA_KEY".to_owned(), "02".repeat(32)),
        ]);
        let mut modules = app::modules();
        modules.push(EAR);
        let shelf = Shelf::new(store);
        let clock = Arc::new(FixedClock::new(now));
        let state = AppState {
            db: db.db.clone(),
            ports: Arc::new(Ports {
                store: shelf.clone(),
                ..Ports::default()
            }),
            config: Arc::new(Config::from_map(&settings).expect("valid test config")),
            clock: clock.clone(),
            registry: Arc::new(Registry::build(&modules).expect("the parts fit together")),
        };
        Self {
            router: app::router(state.clone(), &modules),
            clock,
            state,
            shelf,
            _db: db,
        }
    }

    pub fn pass(&self, seconds: u64) {
        self.clock.advance(Duration::from_secs(seconds));
    }

    pub async fn send(&self, request: Request<Body>) -> Answer {
        send(self.router.clone(), request).await
    }

    pub async fn get(&self, uri: &str) -> Answer {
        let request = from("GET", uri, None).body(Body::empty()).unwrap();
        self.send(request).await
    }

    /// `GET /media/{id}` as this person.
    pub async fn look(&self, person: &Person, id: &str) -> Answer {
        let uri = format!("/api/v1/media/{id}");
        let request = from("GET", &uri, Some(person)).body(Body::empty());
        self.send(request.unwrap()).await
    }

    /// Sends a whole picture as it should be sent.
    pub async fn offer(&self, person: &Person, picture: &[u8]) -> Answer {
        let body = Body::from(picture.to_vec());
        self.send(upload(person, picture.len(), &sha(picture), body))
            .await
    }

    /// Sends a picture that must be accepted; its number.
    pub async fn accepted(&self, person: &Person, picture: &[u8]) -> String {
        let answer = self.offer(person, picture).await;
        answer.assert_is(202, "", "an upload");
        answer.json()["id"].as_str().expect("an id").to_owned()
    }

    /// The jobs of this module that wait, as (id, kind, payload).
    pub async fn waiting(&self) -> Vec<(i64, String, Value)> {
        sqlx::query_as(
            "select id, kind, payload from platform.jobs
             where finished_at is null and dead_at is null and kind like 'media.%' order by id",
        )
        .fetch_all(self.state.db.pool())
        .await
        .expect("jobs")
    }

    /// Does all jobs of this module that wait, with the clock of the test.
    pub async fn work(&self) {
        for _ in 0..20 {
            let jobs = self.waiting().await;
            if jobs.is_empty() {
                return;
            }
            for (id, kind, payload) in jobs {
                self.job(&kind, payload).await.expect("the job");
                sqlx::query("update platform.jobs set finished_at = now() where id = $1")
                    .bind(id)
                    .execute(self.state.db.pool())
                    .await
                    .expect("finish");
            }
        }
        panic!("each job makes a new job");
    }

    /// What the worker gives to a job, with the clock of the test.
    pub fn context(&self) -> JobContext {
        JobContext {
            db: self.state.db.clone(),
            clock: self.state.clock.clone(),
            job_id: 1,
            attempt: 1,
            ports: self.state.ports.clone(),
            registry: self.state.registry.clone(),
        }
    }

    /// The real handler of this job.
    pub fn begin(&self, kind: &str, payload: Value) -> Work {
        let handlers = self.state.registry.job_handlers();
        let job = handlers.iter().find(|h| h.kind == kind);
        let job = job.unwrap_or_else(|| panic!("no job {kind}"));
        (job.handler)(self.context(), payload)
    }

    /// One job of this module; an error is `Err(true)` if it should be tried again.
    pub async fn job(&self, kind: &str, payload: Value) -> Result<(), bool> {
        match soon(kind, self.begin(kind, payload)).await {
            Ok(()) => Ok(()),
            Err(JobError::Retry(_)) => Err(true),
            Err(JobError::Permanent(_)) => Err(false),
        }
    }

    pub async fn clean_up(&self) {
        let done = self.job("media.orphans", serde_json::json!({})).await;
        assert_eq!(done, Ok(()), "media.orphans");
    }

    /// Sends a picture and works on it; what `GET /media/{id}` then says.
    pub async fn processed(&self, person: &Person, picture: &[u8]) -> Value {
        let id = self.accepted(person, picture).await;
        self.work().await;
        let answer = self.look(person, &id).await;
        answer.assert_is(200, "", "the state");
        answer.json()
    }

    /// The bytes of one size of a picture that is ready, without the way over HTTP.
    pub async fn size(&self, picture: &Value, name: &str) -> Bytes {
        assert_eq!(picture["state"], "ready", "{picture}");
        let key = key_of(&url(picture, name));
        let mut all = self.shelf.everything().await;
        all.remove(&key).unwrap_or_else(|| panic!("no {key}"))
    }

    /// The payloads of `media.processed.v1` so far.
    pub async fn events(&self) -> Vec<Value> {
        let rows: Vec<(Value,)> =
            sqlx::query_as("select payload from platform.jobs where kind = $1 order by id")
                .bind(HEARD)
                .fetch_all(self.state.db.pool())
                .await
                .expect("events");
        rows.into_iter().map(|(p,)| p["data"].clone()).collect()
    }

    /// Runs the worker of the program until no job waits. It has its own clock.
    pub async fn real_worker(&self) {
        let stop = CancellationToken::new();
        let options = WorkerOptions {
            concurrency: 1,
            poll_interval: Duration::from_millis(20),
            lock_for: Duration::from_secs(60),
        };
        let worker = tokio::spawn(run_worker_with_registry(
            self.state.db.clone(),
            self.state.ports.clone(),
            self.state.registry.clone(),
            options,
            stop.clone(),
        ));
        soon("the jobs", async {
            // pack-lint: allow-sleep asks the database until the jobs are done
            while self.unfinished().await > 0 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        stop.cancel();
        soon("the end of the worker", worker).await.unwrap();
    }

    async fn unfinished(&self) -> i64 {
        sqlx::query_scalar(
            "select count(*) from platform.jobs where finished_at is null and dead_at is null",
        )
        .fetch_one(self.state.db.pool())
        .await
        .expect("count")
    }

    pub async fn rows(&self) -> i64 {
        sqlx::query_scalar("select count(*) from media.media")
            .fetch_one(self.state.db.pool())
            .await
            .expect("count")
    }

    /// Rows, waiting jobs and files. "Nothing changed" means that this stays the same.
    pub async fn stored(&self) -> (i64, usize, Vec<String>) {
        let files = self.shelf.everything().await;
        (
            self.rows().await,
            self.waiting().await.len(),
            files.into_keys().collect(),
        )
    }
}

pub async fn send(router: Router, request: Request<Body>) -> Answer {
    let answer = soon("the answer", router.oneshot(request)).await;
    let (head, body) = answer.expect("infallible").into_parts();
    let bytes = soon("the body", to_bytes(body, usize::MAX)).await;
    Answer {
        status: head.status.as_u16(),
        headers: head.headers,
        bytes: bytes.expect("the whole body"),
    }
}

/// The address of one size, which must have the form that CN-01 gives it.
pub fn url(picture: &Value, name: &str) -> String {
    let url = picture["variants"][name]
        .as_str()
        .unwrap_or_else(|| panic!("no size {name}: {picture}"));
    key_of(url);
    url.to_owned()
}

/// `/media/v/<hash>/<name>.webp` → `v/<hash>/<name>.webp`.
pub fn key_of(url: &str) -> String {
    let key = url.strip_prefix("/media/").expect("below /media/");
    assert!(key.starts_with("v/"), "{key}");
    let key = ObjectKey::parse(key).expect("a key of the store");
    key.as_str().to_owned()
}

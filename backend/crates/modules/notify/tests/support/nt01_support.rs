//! Shared by the acceptance tests of NT-01: the module on a database of its own, a worker that
//! the test moves by hand, a place where a transaction can be held, and a counter for SQL.
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this
//! file. CI installs it from `acceptance/packs/NT-01/`.
#![allow(dead_code)]

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, header};
use catalog::api::events::ChapterPublishedV1;
use kernel::{
    Actor, CapabilitySet, ChapterId, Event, FixedClock, RequestId, StoryId, Timestamp, UserId,
};
use platform::jobs::{JobContext, JobError};
use platform::testing::TestDb;
use platform::{AppState, Config, Db, ModuleDef, Ports, Registry};
use serde_json::Value;
use sqlx::postgres::PgConnectOptions;
use sqlx::{ConnectOptions, PgConnection};
use time::OffsetDateTime;
use time::macros::datetime;
use tokio::task::JoinHandle;
use tower::ServiceExt;
use uuid::Uuid;

/// 17:00 in Vietnam.
pub const NOW: OffsetDateTime = datetime!(2027-01-15 10:00 UTC);
/// Every wait ends after this time, so a wrong program fails and never hangs.
pub const DEADLINE: Duration = Duration::from_secs(20);

pub type Later<T> = Pin<Box<dyn Future<Output = T> + Send>>;
pub type Worked = Result<(), JobError>;

pub async fn run(conn: &mut PgConnection, sql: &str) {
    sqlx::raw_sql(sql)
        .execute(conn)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

pub async fn number(conn: &mut PgConnection, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(conn)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
}

/// Rows as text, in the order of the query.
pub async fn texts(conn: &mut PgConnection, sql: &str) -> Vec<String> {
    sqlx::query_scalar(sql)
        .fetch_all(conn)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
}

/// A connection that does not come from the pool of the program.
pub async fn beside(t: &TestDb) -> PgConnection {
    let url = std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL");
    let options: PgConnectOptions = url.parse().expect("valid test database URL");
    options
        .database(t.name())
        .connect()
        .await
        .expect("a connection beside the pool")
}

/// The result of this work, or a failure after the deadline.
pub async fn in_time<F: Future>(what: &str, work: F) -> F::Output {
    tokio::time::timeout(DEADLINE, work)
        .await
        .unwrap_or_else(|_| panic!("{what}: not done after {DEADLINE:?}"))
}

const BLOCKED: &str = "select count(*) from pg_stat_activity
     where datname = current_database() and wait_event_type = 'Lock'";

/// Waits until this many connections of the database wait for a lock.
pub async fn until_blocked(watcher: &mut PgConnection, wanted: i64) {
    let wait = async {
        let mut tick = tokio::time::interval(Duration::from_millis(10));
        loop {
            tick.tick().await;
            if number(watcher, BLOCKED).await >= wanted {
                return;
            }
        }
    };
    let ended = tokio::time::timeout(DEADLINE, wait).await.is_ok();
    assert!(ended, "fewer than {wanted} connections wait for a lock");
}

/// Waits until this many connections are blocked, or until this work has ended without a wait.
pub async fn until_blocked_or_done<T>(
    watcher: &mut PgConnection,
    wanted: i64,
    work: &JoinHandle<T>,
) {
    let wait = async {
        let mut tick = tokio::time::interval(Duration::from_millis(10));
        loop {
            tick.tick().await;
            if work.is_finished() || number(watcher, BLOCKED).await >= wanted {
                return;
            }
        }
    };
    let ended = tokio::time::timeout(DEADLINE, wait).await.is_ok();
    assert!(ended, "neither done nor {wanted} connections blocked");
}

/// Holds every transaction at one place: after `when` on `table` it waits until the end of the
/// pause, with all its writes done and nothing of them visible.
pub struct Pause {
    holder: PgConnection,
}

impl Pause {
    /// `when` is for example `after insert`.
    pub async fn at(t: &TestDb, when: &str, table: &str) -> Self {
        let mut holder = beside(t).await;
        let sql = format!(
            "create or replace function public.acc_pause() returns trigger language plpgsql
                 as $$ begin perform pg_advisory_xact_lock(4711); return null; end $$;
             create or replace trigger acc_pause {when} on {table}
                 for each statement execute function public.acc_pause();
             select pg_advisory_lock(4711)"
        );
        run(&mut holder, &sql).await;
        Self { holder }
    }

    pub async fn end(mut self) {
        run(&mut self.holder, "select pg_advisory_unlock(4711)").await;
    }
}

/// From now on nobody can add a row to this table.
pub async fn break_table(conn: &mut PgConnection, table: &str) {
    let sql = format!(
        "create or replace function public.acc_fail() returns trigger language plpgsql
             as $$ begin raise exception 'the test breaks this'; end $$;
         create trigger acc_fail before insert on {table}
             for each statement execute function public.acc_fail()"
    );
    run(conn, &sql).await;
}

pub async fn repair_table(conn: &mut PgConnection, table: &str) {
    run(conn, &format!("drop trigger acc_fail on {table}")).await;
}

/// The `n`th id of a list in which the ids grow with `n`.
pub fn id(n: usize) -> Uuid {
    Uuid::from_u128(0x0197_a000_0000_7000_8000_0000_0000_0000 + n as u128)
}

pub fn reader(n: usize) -> UserId {
    UserId::from_uuid(id(n))
}

fn plain(ids: &[UserId]) -> Vec<Uuid> {
    ids.iter().map(UserId::as_uuid).collect()
}

/// Accounts with these ids.
pub async fn accounts(conn: &mut PgConnection, ids: &[UserId]) {
    sqlx::query(
        "insert into identity.users (id, handle, email, display_name, status)
         select id, 'r' || replace(id::text, '-', ''), id::text || '@example.com', 'Bạn đọc',
             'active'
         from unnest($1::uuid[]) as t(id)",
    )
    .bind(plain(ids))
    .execute(conn)
    .await
    .expect("accounts");
}

pub async fn follow_story(conn: &mut PgConnection, story: StoryId, ids: &[UserId]) {
    sqlx::query(
        "insert into community.story_follows (user_id, story_id)
         select id, $2 from unnest($1::uuid[]) as t(id)",
    )
    .bind(plain(ids))
    .bind(story.as_uuid())
    .execute(conn)
    .await
    .expect("followers of a story");
}

pub async fn follow_author(conn: &mut PgConnection, author: UserId, ids: &[UserId]) {
    sqlx::query(
        "insert into community.author_follows (user_id, author_id)
         select id, $2 from unnest($1::uuid[]) as t(id)",
    )
    .bind(plain(ids))
    .bind(author.as_uuid())
    .execute(conn)
    .await
    .expect("followers of an author");
}

/// A story that readers can see. Its address is `s-{id}`.
pub async fn story(conn: &mut PgConnection, author: UserId, title: &str) -> StoryId {
    let id = StoryId::new();
    sqlx::query(
        "insert into catalog.stories (id, slug, author_id, title, review_state,
             published_chapter_count, first_published_at, last_chapter_at)
         values ($1, $2::citext, $3, $4, 'approved', 50, '2027-01-10 10:00Z',
             '2027-01-14 10:00Z')",
    )
    .bind(id.as_uuid())
    .bind(format!("s-{id}"))
    .bind(author.as_uuid())
    .bind(title)
    .execute(conn)
    .await
    .expect("a story");
    id
}

pub async fn chapter(conn: &mut PgConnection, story: StoryId, number: u32) -> ChapterId {
    let id = ChapterId::new();
    let sql = format!(
        "insert into catalog.chapters (id, story_id, number, title, state, published_at)
         values ('{id}', '{story}', {number}, 'zzTenChuong', 'published', '2027-01-14 10:00Z')"
    );
    run(conn, &sql).await;
    id
}

/// One row of `platform.jobs`.
#[derive(Clone, Debug)]
pub struct Job {
    pub id: i64,
    pub kind: String,
    pub payload: Value,
    pub run_at: OffsetDateTime,
    pub max_attempts: i32,
}

pub fn modules() -> Vec<ModuleDef> {
    let mut all = vec![notify::module()];
    all.extend_from_slice(notify::api::PARTS);
    all
}

/// Does jobs as the worker does, one call for one run. Its work can go on beside the test.
#[derive(Clone)]
pub struct Courier {
    pub db: Db,
    pub clock: Arc<FixedClock>,
    pub registry: Arc<Registry>,
}

impl Courier {
    pub fn run(&self, kind: &str, job_id: i64, payload: Value) -> Later<Worked> {
        let all = modules();
        let job = all
            .iter()
            .flat_map(|module| module.jobs)
            .find(|job| job.kind == kind)
            .unwrap_or_else(|| panic!("no job {kind}"));
        let context = JobContext {
            db: self.db.clone(),
            clock: self.clock.clone(),
            job_id,
            attempt: 1,
            ports: Arc::new(Ports::default()),
            registry: self.registry.clone(),
        };
        (job.handler)(context, payload)
    }

    pub fn work(&self, job: &Job) -> Later<Worked> {
        self.run(&job.kind, job.id, job.payload.clone())
    }

    /// The same beside the test.
    pub fn start(&self, job: &Job) -> JoinHandle<Worked> {
        tokio::spawn(self.work(job))
    }
}

pub fn fine(result: Worked) {
    match result {
        Ok(()) => {}
        Err(JobError::Retry(e)) => panic!("to be tried again: {e:#}"),
        Err(JobError::Permanent(e)) => panic!("given up: {e:#}"),
    }
}

/// `retry` or `permanent` for a failure, `ok` without one.
pub fn ending(result: &Worked) -> &'static str {
    match result {
        Ok(()) => "ok",
        Err(JobError::Retry(_)) => "retry",
        Err(JobError::Permanent(_)) => "permanent",
    }
}

/// The end of work that was started beside the test.
pub async fn ended<T>(work: JoinHandle<T>) -> T {
    in_time("work beside the test", work)
        .await
        .expect("the work does not panic")
}

pub struct Answer {
    pub status: u16,
    pub text: String,
}

impl Answer {
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or_else(|e| panic!("{e}: {}", self.text))
    }

    /// Status, code and fields of a refusal.
    pub fn refusal(&self) -> (u16, String, Value) {
        let error = &self.json()["error"];
        let code = error["code"].as_str().unwrap_or_default().to_owned();
        (self.status, code, error["fields"].clone())
    }
}

pub struct World {
    pub t: TestDb,
    pub conn: PgConnection,
    pub courier: Courier,
    /// The author of `story`.
    pub chi: UserId,
    pub story: StoryId,
    app: Router,
}

/// More ids than any test uses for its readers.
const CHI: usize = 1_000_000;

impl World {
    pub async fn new() -> Self {
        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        let chi = reader(CHI);
        accounts(&mut conn, &[chi]).await;
        let profile = format!(
            "insert into catalog.author_profiles (user_id, pen_name) values ('{chi}', 'Chi')"
        );
        run(&mut conn, &profile).await;
        let story = story(&mut conn, chi, "Kiếm Tôn Vô Cực 🐉 <script>").await;
        let registry = Arc::new(Registry::build(&modules()).expect("the parts fit together"));
        let clock = Arc::new(FixedClock::new(Timestamp::from_offset(NOW)));
        let config = Config::from_map(&HashMap::from([
            (
                "VOCUC_DATABASE_URL".to_owned(),
                "postgres://nobody@127.0.0.1:1/none".to_owned(),
            ),
            (
                "VOCUC_PUBLIC_ORIGIN".to_owned(),
                "https://thuvienvocuc.example".to_owned(),
            ),
            ("VOCUC_COOKIE_KEY".to_owned(), "01".repeat(32)),
            ("VOCUC_MFA_KEY".to_owned(), "02".repeat(32)),
        ]))
        .expect("valid test config");
        let state = AppState {
            db: t.db.clone(),
            ports: Arc::new(Ports::default()),
            config: Arc::new(config),
            clock: clock.clone(),
            registry: registry.clone(),
        };
        let routes = modules()
            .iter()
            .fold(Router::new(), |router, module| (module.routes)(router));
        let app = Router::new()
            .nest("/api/v1", routes)
            .layer(axum::Extension(RequestId("acc-nt-01".to_owned())))
            .with_state(state);
        let courier = Courier {
            db: t.db.clone(),
            clock,
            registry,
        };
        Self {
            t,
            conn,
            courier,
            chi,
            story,
            app,
        }
    }

    /// Sends the event as its module does. The job of its only listener.
    pub async fn send<E: Event>(&mut self, event: &E) -> Job {
        self.send_as(Uuid::now_v7(), event).await
    }

    pub async fn send_as<E: Event>(&mut self, event_id: Uuid, event: &E) -> Job {
        let listeners = self.courier.registry.subscribers(E::KIND);
        assert_eq!(listeners.len(), 1, "who listens to {}", E::KIND);
        let clock = self.courier.clock.clone();
        platform::emit_with_id(
            &mut self.conn,
            &self.courier.registry,
            &*clock,
            event_id,
            event,
        )
        .await
        .expect("send the event");
        self.waiting().await.pop().expect("a job for the listener")
    }

    /// A new chapter of `story`, and the job that its event makes.
    pub async fn publish(&mut self, number: u32) -> (ChapterId, Job) {
        let chapter_id = chapter(&mut self.conn, self.story, number).await;
        let event = ChapterPublishedV1 {
            story_id: self.story,
            chapter_id,
            number,
            author_id: self.chi,
        };
        (chapter_id, self.send(&event).await)
    }

    /// The jobs that are not done, the newest last.
    pub async fn waiting(&mut self) -> Vec<Job> {
        let rows: Vec<(i64, String, String, OffsetDateTime, i32)> = sqlx::query_as(
            "select id, kind, payload::text, run_at, max_attempts from platform.jobs
             where finished_at is null order by id",
        )
        .fetch_all(&mut self.conn)
        .await
        .expect("the jobs");
        rows.into_iter()
            .map(|(id, kind, payload, run_at, max_attempts)| Job {
                id,
                kind,
                payload: serde_json::from_str(&payload).expect("JSON"),
                run_at,
                max_attempts,
            })
            .collect()
    }

    /// The jobs that were made after this one and are not done.
    pub async fn after(&mut self, job: &Job) -> Vec<Job> {
        let mut jobs = self.waiting().await;
        jobs.retain(|other| other.id > job.id);
        jobs
    }

    /// The worker reports that the job has ended.
    pub async fn finish(&mut self, job: &Job) {
        let id = job.id;
        let sql = format!("update platform.jobs set finished_at = now() where id = {id}");
        run(&mut self.conn, &sql).await;
    }

    /// One good run. As in the worker, the row of the job is open while the handler works.
    pub async fn done(&mut self, job: &Job) {
        fine(in_time(&job.kind, self.courier.work(job)).await);
        self.finish(job).await;
    }

    /// Does all jobs and those that follow from them. How many there were.
    pub async fn settle(&mut self) -> usize {
        let mut count = 0;
        loop {
            let jobs = self.waiting().await;
            let Some(job) = jobs.first() else {
                return count;
            };
            self.done(job).await;
            count += 1;
            assert!(count < 500, "the jobs never end");
        }
    }

    /// A new chapter, and everybody who is to know it knows it.
    pub async fn tell_all(&mut self, number: u32) {
        self.publish(number).await;
        self.settle().await;
    }

    pub async fn rows(&mut self) -> i64 {
        number(&mut self.conn, "select count(*) from notify.notifications").await
    }

    /// The notices of a reader as `first last state`, the oldest first.
    pub async fn spans(&mut self, user: UserId) -> Vec<String> {
        let sql = format!(
            "select concat_ws(' ', payload->>'first', payload->>'last',
                 case when read_at is null then 'new' else 'read' end)
             from notify.notifications where user_id = '{user}' order by created_at, id"
        );
        texts(&mut self.conn, &sql).await
    }

    /// Who has notices, once for each of them, sorted.
    pub async fn told(&mut self) -> Vec<UserId> {
        let sql = "select user_id from notify.notifications order by 1";
        let rows: Vec<Uuid> = sqlx::query_scalar(sql)
            .fetch_all(&mut self.conn)
            .await
            .expect("the notices");
        rows.into_iter().map(UserId::from_uuid).collect()
    }

    /// `path` without `/api/v1`; `None` is a guest. The request can run beside the test.
    pub fn ask(&self, who: Option<UserId>, method: &str, path: &str, body: &str) -> Later<Answer> {
        let mut request = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"))
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(id) = who {
            // Without a confirmed address: an account is enough for the own notices.
            request = request.extension(Actor::User {
                id,
                roles: Vec::new(),
                capabilities: CapabilitySet::default(),
                verified: false,
                mfa_at: None,
                is_owner: false,
            });
        }
        let request = request
            .body(Body::from(body.to_owned()))
            .expect("a request");
        let app = self.app.clone();
        Box::pin(async move {
            let answer = app.oneshot(request).await.expect("an answer");
            let status = answer.status().as_u16();
            let bytes = to_bytes(answer.into_body(), 1 << 20).await.expect("a body");
            Answer {
                status,
                text: String::from_utf8(bytes.to_vec()).expect("UTF-8"),
            }
        })
    }

    /// One page of the notices. `query` is empty or begins with `?`.
    pub async fn page(&self, who: UserId, query: &str) -> Value {
        let path = format!("/me/notifications{query}");
        let answer = in_time("a page", self.ask(Some(who), "GET", &path, "")).await;
        assert_eq!(answer.status, 200, "{path}: {}", answer.text);
        answer.json()
    }

    pub fn read(&self, who: UserId, body: &str) -> Later<Answer> {
        self.ask(Some(who), "POST", "/me/notifications/read", body)
    }

    /// The number of the bell, perhaps an older one.
    pub async fn bell(&self, who: UserId) -> Value {
        let path = "/me/notifications/unread-count";
        let answer = in_time("the number", self.ask(Some(who), "GET", path, "")).await;
        assert_eq!(answer.status, 200, "{}", answer.text);
        answer.json()
    }

    /// The number of the bell, counted now.
    pub async fn fresh_bell(&self, who: UserId) -> Value {
        platform::cache().invalidate(&format!("notify:unread:{who}"));
        self.bell(who).await
    }
}

pub async fn marked(answer: Later<Answer>) {
    let answer = in_time("marking notices", answer).await;
    let seen = (answer.status, answer.text.as_str());
    assert_eq!(seen, (204, ""), "done, and nothing to say");
}

/// Random numbers (SplitMix64). The seed is printed, so that a failure can be repeated.
pub struct Random(u64);

impl Random {
    pub fn new() -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let seed = u64::try_from(now.as_nanos() & u128::from(u64::MAX)).unwrap();
        println!("seed {seed}");
        Self(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// 0 to `end` - 1
    pub fn below(&mut self, end: usize) -> usize {
        usize::try_from(self.next() % end as u64).unwrap()
    }

    /// True in about `percent` of 100 calls.
    pub fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    pub fn shuffle<T>(&mut self, list: &mut [T]) {
        for last in (1..list.len()).rev() {
            list.swap(last, self.below(last + 1));
        }
    }

    /// Not in the order of time.
    pub fn uuid(&mut self) -> Uuid {
        Uuid::from_u64_pair(self.next(), self.next())
    }
}

/// Counts what sqlx reports to `tracing`: one event for each statement.
#[derive(Clone, Default)]
struct Listener(Arc<AtomicUsize>);

impl tracing::Subscriber for Listener {
    fn enabled(&self, meta: &tracing::Metadata<'_>) -> bool {
        meta.target() == "sqlx::query"
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, _: &tracing::Event<'_>) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// Counts the SQL statements of this thread while it lives. For tests with one thread.
pub struct Statements {
    listener: Listener,
    /// With only one subscriber in the program, `tracing` asks the first thread that comes to
    /// an event and keeps its answer for all. With two it asks every time.
    _second: tracing::Dispatch,
    _guard: tracing::subscriber::DefaultGuard,
}

impl Statements {
    /// Proves on the way that it really counts.
    pub async fn count(conn: &mut PgConnection) -> Self {
        let listener = Listener::default();
        let second = tracing::Dispatch::new(listener.clone());
        let guard = tracing::subscriber::set_default(listener.clone());
        let counter = Self {
            listener,
            _second: second,
            _guard: guard,
        };
        for _ in 0..2 {
            sqlx::query("select 1").execute(&mut *conn).await.unwrap();
        }
        assert_eq!(counter.taken(), 2, "sqlx no longer reports its statements");
        counter
    }

    /// How many since the last call.
    pub fn taken(&self) -> usize {
        self.listener.0.swap(0, Ordering::SeqCst)
    }
}

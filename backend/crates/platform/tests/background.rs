//! `BackgroundTasks` (M0-31 contract, issue #96): start order, stop after cancel,
//! abort at the deadline, and panics.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use kernel::SystemClock;
use platform::testing::TestDb;
use platform::{AppState, BackgroundDef, BackgroundTasks, Config, ModuleDef, Ports, Registry};
use tokio_util::sync::CancellationToken;

fn state(t: &TestDb) -> AppState {
    let mut map = HashMap::new();
    map.insert(
        "VOCUC_DATABASE_URL".to_owned(),
        "postgres://app:pw@127.0.0.1:5432/vocuc".to_owned(),
    );
    map.insert(
        "VOCUC_PUBLIC_ORIGIN".to_owned(),
        "https://origin.from.state".to_owned(),
    );
    AppState {
        db: t.db.clone(),
        ports: Arc::new(Ports::default()),
        config: Arc::new(Config::from_map(&map).expect("valid test config")),
        clock: Arc::new(SystemClock),
        registry: Arc::new(Registry::build(&[]).expect("empty registry")),
    }
}

const fn module(name: &'static str, background: &'static [BackgroundDef]) -> ModuleDef {
    ModuleDef {
        name,
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background,
    }
}

// ---- start and stop in order

static ORDER: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn record(event: String) {
    ORDER.lock().unwrap().push(event);
}

fn polite_one(state: AppState, token: CancellationToken) -> BoxFuture<'static, ()> {
    Box::pin(async move {
        record(format!(
            "one started {}",
            state.config.public_origin.host_str().unwrap_or("")
        ));
        token.cancelled().await;
        record("one stopped".to_owned());
    })
}

fn polite_two(_state: AppState, token: CancellationToken) -> BoxFuture<'static, ()> {
    Box::pin(async move {
        record("two started".to_owned());
        token.cancelled().await;
        record("two stopped".to_owned());
    })
}

static POLITE_A: [BackgroundDef; 1] = [BackgroundDef {
    name: "a.one",
    run: polite_one,
}];
static POLITE_B: [BackgroundDef; 1] = [BackgroundDef {
    name: "b.two",
    run: polite_two,
}];

#[tokio::test]
async fn start_runs_every_task_and_stop_waits_for_them() {
    let t = TestDb::new().await;
    let modules = [
        module("a", &POLITE_A),
        module("empty", &[]),
        module("b", &POLITE_B),
    ];
    let tasks = BackgroundTasks::start(&modules, &state(&t));
    assert_eq!(tasks.names(), vec!["a.one", "b.two"]);

    // Both tasks start and keep running until the token is cancelled.
    let deadline = Instant::now() + Duration::from_secs(5);
    while ORDER.lock().unwrap().len() < 2 {
        assert!(Instant::now() < deadline, "tasks did not start");
        tokio::task::yield_now().await;
    }
    let started = ORDER.lock().unwrap().clone();
    assert!(
        started.contains(&"one started origin.from.state".to_owned()),
        "{started:?}"
    );
    assert!(started.contains(&"two started".to_owned()), "{started:?}");

    let unfinished = tasks.stop(Duration::from_secs(5)).await;
    assert!(unfinished.is_empty(), "{unfinished:?}");
    let all = ORDER.lock().unwrap().clone();
    assert!(all.contains(&"one stopped".to_owned()), "{all:?}");
    assert!(all.contains(&"two stopped".to_owned()), "{all:?}");
}

#[tokio::test]
async fn no_background_tasks_is_fine() {
    let t = TestDb::new().await;
    let tasks = BackgroundTasks::start(&[module("a", &[])], &state(&t));
    assert_eq!(tasks.names(), Vec::<&str>::new());
    assert_eq!(
        tasks.stop(Duration::from_millis(10)).await,
        Vec::<&str>::new()
    );
}

// ---- a task that ignores the token is aborted at the deadline

fn stubborn(_state: AppState, _token: CancellationToken) -> BoxFuture<'static, ()> {
    Box::pin(std::future::pending())
}

fn quick(_state: AppState, token: CancellationToken) -> BoxFuture<'static, ()> {
    Box::pin(async move { token.cancelled().await })
}

static MIXED: [BackgroundDef; 2] = [
    BackgroundDef {
        name: "x.stubborn",
        run: stubborn,
    },
    BackgroundDef {
        name: "x.quick",
        run: quick,
    },
];

#[tokio::test]
async fn stop_aborts_tasks_still_running_at_the_deadline() {
    let t = TestDb::new().await;
    let tasks = BackgroundTasks::start(&[module("x", &MIXED)], &state(&t));
    let started = Instant::now();
    let unfinished = tasks.stop(Duration::from_millis(200)).await;
    let waited = started.elapsed();
    assert_eq!(unfinished, vec!["x.stubborn"]);
    assert!(
        waited >= Duration::from_millis(200),
        "returned before the grace period: {waited:?}"
    );
    assert!(
        waited < Duration::from_secs(3),
        "the grace period is a total, not per task: {waited:?}"
    );
}

// ---- a panicking task counts as finished

fn panics(_state: AppState, _token: CancellationToken) -> BoxFuture<'static, ()> {
    Box::pin(async { panic!("background task panicked on purpose") })
}

static PANICS: [BackgroundDef; 1] = [BackgroundDef {
    name: "p.panics",
    run: panics,
}];

#[tokio::test]
async fn a_panicked_task_is_not_reported_as_unfinished() {
    let t = TestDb::new().await;
    let tasks = BackgroundTasks::start(&[module("p", &PANICS)], &state(&t));
    assert_eq!(tasks.stop(Duration::from_secs(5)).await, Vec::<&str>::new());
}

#[test]
fn background_def_debug_shows_the_name() {
    let text = format!("{:?}", POLITE_A[0]);
    assert!(
        text.contains("BackgroundDef") && text.contains("a.one"),
        "{text}"
    );
}

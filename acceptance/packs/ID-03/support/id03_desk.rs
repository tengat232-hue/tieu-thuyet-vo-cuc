//! Shared by the acceptance tests of ID-03 in `governance`: the parts of this crate with the
//! rights of `vocuc_app`, a fixed clock, an admin, and a worker for the jobs. The caller is
//! put into the request, as PL-02 allows it, because this crate may not know `identity`.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-03/`.
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::pin::Pin;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::Request;
use axum::http::HeaderMap;
use governance::api::PARTS;
use kernel::{Actor, Capability, Clock, FixedClock, RequestId, RoleKey, Timestamp, UserId};
use platform::http::ClientIp;
use platform::jobs::{
    JobContext, JobError, JobHandlerDef, NewJob, WorkerOptions, enqueue, run_worker_with_ports,
};
use platform::ports::{Call, FakeRevalidator};
use platform::testing::TestDb;
use platform::{AppState, Config, Db, ModuleDef, Ports, Registry};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::sync::{Mutex, Notify, OwnedMutexGuard};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

/// Nothing may take longer than this.
pub const LIMIT: Duration = Duration::from_secs(20);
/// The kind of the three jobs that refresh the banner.
pub const REFRESH: &str = "governance.refresh_banner";

/// Settings are cached for the whole process, so the tests run one after the other.
static ALONE: LazyLock<Arc<Mutex<()>>> = LazyLock::new(Arc::default);
/// Notified by [`marker`], the last job of a run.
static DONE: Notify = Notify::const_new();

fn marker(_: JobContext, _: Value) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async {
        DONE.notify_one();
        Ok(())
    })
}

pub fn at(text: &str) -> Timestamp {
    serde_json::from_value(json!(text)).expect("a time")
}

/// Percent-encoded, every byte.
pub fn encoded(text: &str) -> String {
    text.bytes().map(|b| format!("%{b:02X}")).collect()
}

/// One row of the audit log: action, target, before, after, reason, who.
pub type Row = (
    String,
    String,
    String,
    Option<Value>,
    Option<Value>,
    Option<String>,
    Option<uuid::Uuid>,
);

pub struct Answer {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Value,
}

impl Answer {
    /// Status and code; the code is empty when there is no error.
    pub fn seen(&self) -> (u16, &str) {
        let code = self.body["error"]["code"].as_str().unwrap_or_default();
        (self.status, code)
    }

    /// The names of the fields that an error blames.
    pub fn fields(&self) -> Vec<&str> {
        self.body["error"]["fields"]
            .as_object()
            .map(|fields| fields.keys().map(String::as_str).collect())
            .unwrap_or_default()
    }
}

pub struct Desk {
    router: Router,
    state: AppState,
    pub clock: Arc<FixedClock>,
    pub admin: UserId,
    /// When the admin's last code was accepted.
    pub code_at: Timestamp,
    /// The view of the test. The application has a pool of its own with fewer rights.
    pub look: PgPool,
    _db: TestDb,
    _alone: OwnedMutexGuard<()>,
}

impl Desk {
    pub async fn new() -> Self {
        let alone = ALONE.clone().lock_owned().await;
        let db = TestDb::new().await;
        let look = db.db.pool().clone();
        sqlx::raw_sql(
            "do $$ begin
                 perform pg_advisory_xact_lock(120012); -- tests run at the same time
                 if not exists (select from pg_roles where rolname = 'vocuc_app') then
                     create role vocuc_app;
                 end if;
             end $$;
             grant usage on schema governance, platform to vocuc_app;
             grant select, insert, update, delete
                 on all tables in schema governance, platform to vocuc_app;
             grant usage on all sequences in schema governance, platform to vocuc_app;
             revoke update, delete on governance.audit_log from vocuc_app",
        )
        .execute(&look)
        .await
        .expect("give the rights");
        let admin =
            std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL must be set");
        let mut url = url::Url::parse(&admin).expect("valid test database URL");
        url.set_path(db.name());
        url.query_pairs_mut()
            .append_pair("options", "-c role=vocuc_app");
        let settings = HashMap::from([
            ("VOCUC_DATABASE_URL".to_owned(), url.into()),
            ("VOCUC_DB_POOL".to_owned(), "5".to_owned()),
            (
                "VOCUC_PUBLIC_ORIGIN".to_owned(),
                "https://thuvienvocuc.example".to_owned(),
            ),
            ("VOCUC_COOKIE_KEY".to_owned(), "01".repeat(32)),
            ("VOCUC_MFA_KEY".to_owned(), "02".repeat(32)),
        ]);
        let config = Config::from_map(&settings).expect("valid test config");
        let mut modules: Vec<ModuleDef> = vec![governance::module()];
        modules.extend_from_slice(PARTS);
        let start = at("2027-01-15T10:00:00Z");
        let clock = Arc::new(FixedClock::new(start));
        let state = AppState {
            db: Db::connect(&config).await.expect("connect as vocuc_app"),
            ports: Arc::new(Ports::default()),
            config: Arc::new(config),
            clock: clock.clone(),
            registry: Arc::new(Registry::build(&modules).expect("the parts fit together")),
        };
        let mut api = Router::new();
        for module in &modules {
            api = (module.routes)(api);
        }
        Self {
            router: Router::new().nest("/api/v1", api).with_state(state.clone()),
            state,
            clock,
            admin: UserId::new(),
            code_at: start,
            look,
            _db: db,
            _alone: alone,
        }
    }

    pub fn now(&self) -> Timestamp {
        self.clock.now()
    }

    pub fn pass(&self, seconds: u64) {
        self.clock.advance(Duration::from_secs(seconds));
    }

    /// A request of the admin.
    pub fn request(&self, method: &str, path: &str, body: &Value) -> Request {
        let actor = Actor::User {
            id: self.admin,
            roles: vec![RoleKey("admin".to_owned())],
            capabilities: Capability::ALL.iter().copied().collect(),
            verified: true,
            mfa_at: Some(self.code_at),
            is_owner: false,
        };
        axum::http::Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"))
            .header("content-type", "application/json")
            .extension(actor)
            .extension(RequestId("acc-desk".to_owned()))
            .extension(ClientIp(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 7))))
            .body(if body.is_null() {
                Body::empty()
            } else {
                Body::from(body.to_string())
            })
            .expect("a request")
    }

    pub async fn send(&self, method: &str, path: &str, body: Value) -> Answer {
        answer(self.router.clone(), self.request(method, path, &body)).await
    }

    pub async fn get(&self, path: &str) -> Answer {
        self.send("GET", path, Value::Null).await
    }

    /// Two requests at the same moment.
    pub async fn both(&self, first: Request, second: Request) -> [Answer; 2] {
        let two = async {
            tokio::join!(
                answer(self.router.clone(), first),
                answer(self.router.clone(), second)
            )
        };
        let (first, second) = tokio::time::timeout(LIMIT, two)
            .await
            .expect("no request waits for the other one for ever");
        [first, second]
    }

    pub async fn sql(&self, sql: &str) {
        sqlx::raw_sql(sql)
            .execute(&self.look)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
    }

    /// From now on, or no longer, every new audit row is an error of the database.
    pub async fn close_audit_log(&self, closed: bool) {
        self.sql(if closed {
            "alter table governance.audit_log add constraint acc_full check (false) not valid"
        } else {
            "alter table governance.audit_log drop constraint acc_full"
        })
        .await;
    }

    /// Returns as soon as a request waits for the audit log.
    pub async fn somebody_waits(&self) {
        let waits = "select exists (select from pg_locks where not granted
             and relation = 'governance.audit_log'::regclass
             and database = (select oid from pg_database where datname = current_database()))";
        while !sqlx::query_scalar::<_, bool>(waits)
            .fetch_one(&self.look)
            .await
            .expect("the locks")
        {
            tokio::task::yield_now().await;
        }
    }

    /// The rows, each of them with the network of the caller.
    pub async fn audit(&self) -> Vec<Row> {
        let wrong: i64 = sqlx::query_scalar(
            "select count(*) from governance.audit_log
             where ip_prefix is distinct from '203.0.113.0/24' or request_id <> 'acc-desk'",
        )
        .fetch_one(&self.look)
        .await
        .expect("the audit log");
        assert_eq!(wrong, 0, "network and request id");

        sqlx::query_as(
            "select action, target_type, target_id, before, after, reason, actor_id
             from governance.audit_log order by id",
        )
        .fetch_all(&self.look)
        .await
        .expect("the audit log")
    }

    /// Settings, flags, banners, audit rows and jobs. Two equal texts: nothing changed.
    pub async fn picture(&self) -> String {
        sqlx::query_scalar(
            "select concat_ws(E'\\n',
                 (select string_agg(s::text, ';' order by key) from governance.settings s),
                 (select string_agg(f::text, ';' order by key) from governance.feature_flags f),
                 (select string_agg(a::text, ';' order by id) from governance.announcements a),
                 (select count(*) from governance.audit_log),
                 (select string_agg(j::text, ';' order by id) from platform.jobs j))",
        )
        .fetch_one(&self.look)
        .await
        .expect("read the tables")
    }

    /// Runs these jobs in a real worker and answers with what it refreshed.
    pub async fn work(&self, payloads: Vec<Value>) -> Vec<Call> {
        self.sql("delete from platform.jobs").await;
        let mut jobs: Vec<(&'static str, Value)> =
            payloads.into_iter().map(|p| (REFRESH, p)).collect();
        jobs.push(("acc.marker", json!({})));
        let long_ago = Timestamp::now().as_offset() - Duration::from_secs(3_600);
        let mut conn = self.look.acquire().await.expect("a connection");
        for (place, (kind, payload)) in (0_u64..).zip(jobs) {
            let job = NewJob {
                kind,
                payload,
                run_at: Some(Timestamp::from_offset(
                    long_ago + Duration::from_secs(place),
                )),
                ..NewJob::default()
            };
            enqueue(&mut conn, job).await.expect("enqueue");
        }
        drop(conn);
        let revalidator = Arc::new(FakeRevalidator::default());
        let ports = Arc::new(Ports {
            page_revalidator: revalidator.clone(),
            ..Ports::default()
        });
        let mut handlers = self.state.registry.job_handlers();
        handlers.push(JobHandlerDef {
            kind: "acc.marker",
            handler: marker,
            timeout: LIMIT,
        });
        let options = WorkerOptions {
            concurrency: 1,
            poll_interval: Duration::from_millis(10),
            ..WorkerOptions::default()
        };
        let stop = CancellationToken::new();
        let worker = tokio::spawn(run_worker_with_ports(
            self.state.db.clone(),
            ports,
            handlers,
            options,
            stop.clone(),
        ));
        tokio::time::timeout(LIMIT, DONE.notified())
            .await
            .expect("the jobs end");
        stop.cancel();
        tokio::time::timeout(LIMIT, worker)
            .await
            .expect("the worker ends")
            .expect("the worker does not panic");
        let calls = revalidator.calls.lock().expect("the calls");
        calls.clone()
    }
}

async fn answer(router: Router, request: Request) -> Answer {
    let response = router.oneshot(request).await.expect("an answer");
    let (parts, body) = response.into_parts();
    let bytes = to_bytes(body, 1 << 20).await.expect("the body");
    Answer {
        status: parts.status.as_u16(),
        headers: parts.headers,
        body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    }
}

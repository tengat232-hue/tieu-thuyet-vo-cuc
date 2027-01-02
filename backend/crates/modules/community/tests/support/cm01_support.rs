//! Shared by the acceptance tests of CM-01: one website with the routes of `community`, its
//! people and stories, and a few ways to stop a request exactly where it takes a lock.
//!
//! PROTECTED: a module branch must not change this file. CI installs it from
//! `acceptance/packs/CM-01/`.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` with a role that may create databases.
#![allow(dead_code)]

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::Request;
use community::api::{self, testing::forget_user};
use kernel::{
    Actor, Capability, CapabilitySet, ChapterId, Clock, CommentId, Ctx, FixedClock, RequestId,
    StoryId, Timestamp, UserId,
};
use platform::jobs::{JobContext, JobError, JobHandlerDef};
use platform::testing::TestDb;
use platform::{AppState, Config, Db, ModuleDef, Ports, Registry, SubscriptionDef};
use serde_json::{Value, json};
use sqlx::{PgConnection, Postgres, Transaction};
use time::OffsetDateTime;
use tokio::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};
use tokio::task::JoinHandle;
use tower::ServiceExt;
use uuid::Uuid;

/// 2027-01-15T10:00:00Z
pub const NOW: i64 = 1_800_007_200;
/// Nothing in a test may hang.
const LIMIT: Duration = Duration::from_secs(30);
const REQUEST: &str = "acc-cm-01";

pub const SECOND: Duration = Duration::from_secs(1);
pub const MINUTE: Duration = Duration::from_secs(60);
pub const MICRO: Duration = Duration::from_micros(1);

/// The flags and settings are kept for the whole process (CN-01), so a test that changes one
/// must be alone. **A test makes only one `World`**: a second one could wait for ever.
static SETTINGS: RwLock<()> = RwLock::const_new(());

enum Turn {
    Shared(RwLockReadGuard<'static, ()>),
    Alone(RwLockWriteGuard<'static, ()>),
}

fn ignore(_: JobContext, _: Value) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async { Ok(()) })
}

const fn listen(event_kind: &'static str) -> SubscriptionDef {
    SubscriptionDef {
        event_kind,
        handler_kind: "acc.listen",
    }
}

/// Stands for the modules that count: it hears both events about comments.
const LISTENER: ModuleDef = ModuleDef {
    name: "acc",
    routes: |r| r,
    openapi: utoipa::openapi::OpenApi::default,
    jobs: &[JobHandlerDef {
        kind: "acc.listen",
        handler: ignore,
        timeout: Duration::from_secs(1),
    }],
    subscriptions: &[
        listen("community.comment_created.v1"),
        listen("community.comment_visibility.v1"),
    ],
    schedules: &[],
    error_codes: &[],
    background: &[],
};

#[derive(Clone, Debug)]
pub struct Person {
    pub id: UserId,
    pub handle: String,
    capabilities: CapabilitySet,
    verified: bool,
    mfa: bool,
}

impl Person {
    fn actor(&self, now: Timestamp) -> Actor {
        Actor::User {
            id: self.id,
            roles: Vec::new(),
            capabilities: self.capabilities,
            verified: self.verified,
            mfa_at: self.mfa.then_some(now),
            is_owner: false,
        }
    }

    /// As an answer names this person.
    pub fn named(&self) -> Value {
        json!({
            "id": self.id,
            "handle": self.handle,
            "displayName": format!("Bạn {}", self.handle),
        })
    }

    pub fn without_mfa(mut self) -> Self {
        self.mfa = false;
        self
    }

    pub fn unverified(mut self) -> Self {
        self.verified = false;
        self
    }

    pub fn without(mut self, gone: Capability) -> Self {
        let old = self.capabilities;
        self.capabilities = Capability::ALL
            .iter()
            .copied()
            .filter(|c| old.contains(*c) && *c != gone)
            .collect();
        self
    }
}

const READER: &[Capability] = &[Capability::LibraryManage, Capability::CommentCreate];
const AUTHOR: &[Capability] = &[
    Capability::LibraryManage,
    Capability::CommentCreate,
    Capability::StoryCreate,
    Capability::CommentHideOwnStory,
    Capability::CommentReplyAsAuthor,
];
const STAFF: &[Capability] = &[
    Capability::LibraryManage,
    Capability::CommentCreate,
    Capability::CommentHideAny,
];

#[derive(Clone, Debug)]
pub struct Story {
    pub id: StoryId,
    pub slug: String,
    pub chapters: Vec<ChapterId>,
}

impl Story {
    pub fn whole(&self) -> Place {
        Place {
            story: self.id,
            chapter: None,
            paragraph: None,
        }
    }

    /// The chapter with this number, counted from 1.
    pub fn chapter(&self, number: usize) -> Place {
        Place {
            chapter: Some(self.chapters[number - 1]),
            ..self.whole()
        }
    }

    pub fn paragraph(&self, number: usize, paragraph: &'static str) -> Place {
        Place {
            paragraph: Some(paragraph),
            ..self.chapter(number)
        }
    }
}

/// Where a comment stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub story: StoryId,
    pub chapter: Option<ChapterId>,
    pub paragraph: Option<&'static str>,
}

impl Place {
    /// The body of `POST /comments`, without the fields that have no value.
    pub fn body(&self, parent: Option<CommentId>, text: &str) -> Value {
        let mut body = json!({"storyId": self.story, "body": text});
        if let Some(chapter) = self.chapter {
            body["chapterId"] = json!(chapter);
        }
        if let Some(paragraph) = self.paragraph {
            body["paragraphId"] = json!(paragraph);
        }
        if let Some(parent) = parent {
            body["parentId"] = json!(parent);
        }
        body
    }
}

#[derive(Clone, Debug)]
pub struct Answer {
    pub status: u16,
    /// The code of an error, else empty.
    pub code: String,
    /// The fields of an error, else null.
    pub fields: Value,
    pub body: Value,
    pub text: String,
    pub cache: Option<String>,
    pub retry_after: Option<String>,
}

impl Answer {
    #[track_caller]
    pub fn must_be(&self, status: u16, code: &str) -> &Self {
        let seen = (self.status, self.code.as_str());
        assert_eq!(seen, (status, code), "{}", self.text);
        self
    }

    #[track_caller]
    pub fn id(&self) -> CommentId {
        let id = self.body["id"].as_str().expect("an id");
        CommentId::from_uuid(id.parse().expect("a UUID"))
    }

    /// The ids of a page.
    #[track_caller]
    pub fn ids(&self) -> Vec<CommentId> {
        self.must_be(200, "");
        let items = self.body["items"].as_array().expect("items");
        items
            .iter()
            .map(|item| CommentId::from_uuid(item["id"].as_str().unwrap().parse().unwrap()))
            .collect()
    }

    /// The cursor as it stands in an address, or nothing on the last page.
    pub fn next(&self) -> Option<String> {
        self.body["nextCursor"].as_str().map(str::to_owned)
    }
}

async fn send(app: Router, request: Request) -> Answer {
    let name = format!("{} {}", request.method(), request.uri());
    let work = async {
        let response = app.oneshot(request).await.expect("an answer");
        let status = response.status().as_u16();
        let header = |name: &str| {
            let value = response.headers().get(name)?;
            Some(value.to_str().expect("a plain header").to_owned())
        };
        let (cache, retry_after) = (header("cache-control"), header("retry-after"));
        let kind = header("content-type").unwrap_or_default();
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let text = String::from_utf8(bytes.to_vec()).expect("UTF-8");
        let body: Value = serde_json::from_str(&text).unwrap_or_default();
        if !body.is_null() {
            assert_eq!(kind, "application/json", "{name}: never HTML");
        }
        Answer {
            status,
            code: body["error"]["code"].as_str().unwrap_or("").to_owned(),
            fields: body["error"]["fields"].clone(),
            body,
            text,
            cache,
            retry_after,
        }
    };
    tokio::time::timeout(LIMIT, work)
        .await
        .unwrap_or_else(|_| panic!("{name}: no answer within {LIMIT:?}"))
}

/// Every number that differs from a full count, every deleted comment that still has its text,
/// and every comment about which the counting modules have heard something that is not true now.
const WRONG: &str = "
    select 'replies of ' || p.id from community.comments p where p.reply_count <>
        (select count(*) from community.comments r where r.parent_id = p.id
            and r.state = 'visible')
    union all
    select concat_ws(' ', 'count of', chapter_id, paragraph_id, 'is', k.visible, 'not', c.n)
    from (select chapter_id, coalesce(paragraph_id, '') as paragraph_id, count(*) as n
          from community.comments where state = 'visible' and chapter_id is not null
          group by 1, 2) c
    full join community.comment_counts k using (chapter_id, paragraph_id)
    where coalesce(c.n, 0) <> coalesce(k.visible, 0)
    union all
    select 'text of deleted ' || id from community.comments where state = 'deleted' and body <> ''
    union all
    select 'events of ' || coalesce(c.id, told.id)
    from (select (payload->'data'->>'commentId')::uuid as id,
                 sum(case when payload->>'event' = 'community.comment_created.v1'
                            or (payload->'data'->>'visible')::boolean then 1 else -1 end) as net
          from platform.jobs where kind = 'acc.listen' group by 1) told
    full join community.comments c on c.id = told.id
    where coalesce(told.net, 0) <> case when c.state = 'visible' then 1 else 0 end";

/// Everything that a request could change. A count of 0 may have a row or none.
const EVERYTHING: &str = "
    select 'comment ' || c::text from community.comments c
    union all select 'count ' || k::text from community.comment_counts k where visible <> 0
    union all select 'vote ' || v::text from community.first_votes v
    union all select 'audit ' || a::text from governance.audit_log a
    union all select 'key ' || i::text from platform.idempotency_keys i
    union all select 'job ' || id || payload::text from platform.jobs
    order by 1";

pub struct World {
    /// The program under test uses this pool, the test the one of `t`.
    db: Db,
    pub app: Router,
    pub clock: Arc<FixedClock>,
    pub registry: Arc<Registry>,
    t: TestDb,
    _turn: Turn,
}

impl World {
    pub async fn new() -> Self {
        Self::build(Turn::Shared(SETTINGS.read().await)).await
    }

    /// For a test that changes a flag or a setting. It must put it back.
    pub async fn alone() -> Self {
        Self::build(Turn::Alone(SETTINGS.write().await)).await
    }

    async fn build(turn: Turn) -> Self {
        let t = TestDb::new().await;
        // Who waits 20 s for a lock gets an error, so a forgotten transaction ends the test.
        let limit = format!("alter database {} set lock_timeout = '20s'", t.name());
        run(&mut t.db.pool().acquire().await.unwrap(), &limit).await;
        let admin = std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL");
        let mut url = url::Url::parse(&admin).expect("valid test database URL");
        url.set_path(t.name());
        let settings = HashMap::from([
            ("VOCUC_DATABASE_URL".to_owned(), url.to_string()),
            ("VOCUC_DB_POOL".to_owned(), "12".to_owned()),
            (
                "VOCUC_PUBLIC_ORIGIN".to_owned(),
                "https://thuvienvocuc.example".to_owned(),
            ),
            ("VOCUC_COOKIE_KEY".to_owned(), "01".repeat(32)),
            ("VOCUC_MFA_KEY".to_owned(), "02".repeat(32)),
        ]);
        let config = Config::from_map(&settings).expect("valid test config");
        let db = Db::connect(&config).await.expect("connect the pool");
        let mut modules = vec![LISTENER, api::module()];
        modules.extend_from_slice(api::PARTS);
        let registry = Arc::new(Registry::build(&modules).expect("the parts fit together"));
        let now = OffsetDateTime::from_unix_timestamp(NOW).unwrap();
        let clock = Arc::new(FixedClock::new(Timestamp::from_offset(now)));
        let state = AppState {
            db: db.clone(),
            ports: Arc::new(Ports::default()),
            config: Arc::new(config),
            clock: clock.clone(),
            registry: registry.clone(),
        };
        let app = modules
            .iter()
            .fold(Router::new(), |router, module| (module.routes)(router))
            .with_state(state);
        Self {
            db,
            app,
            clock,
            registry,
            t,
            _turn: turn,
        }
    }

    // ------------------------------------------------------------ time

    pub fn now(&self) -> OffsetDateTime {
        self.clock.now().as_offset()
    }

    pub fn later(&self, by: Duration) {
        self.clock.advance(by);
    }

    // ------------------------------------------------------------ database

    pub async fn conn(&self) -> sqlx::pool::PoolConnection<Postgres> {
        self.t.db.pool().acquire().await.expect("a connection")
    }

    pub async fn run(&self, sql: &str) {
        run(&mut *self.conn().await, sql).await;
    }

    pub async fn texts(&self, sql: &str) -> Vec<String> {
        sqlx::query_scalar(sql)
            .fetch_all(&mut *self.conn().await)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"))
    }

    pub async fn number(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(&mut *self.conn().await)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"))
    }

    /// Every counter equals a full count, and the events say the same.
    pub async fn counters_are_right(&self, when: &str) {
        let wrong = self.texts(WRONG).await;
        assert!(wrong.is_empty(), "{when}: {wrong:?}");
    }

    pub async fn everything(&self) -> Vec<String> {
        self.texts(EVERYTHING).await
    }

    /// The events so far, oldest first: the fields of each and its kind as `event`.
    pub async fn events(&self) -> Vec<Value> {
        sqlx::query_scalar(
            "select jsonb_build_object('event', payload->'event') || (payload->'data')
             from platform.jobs where kind = 'acc.listen' order by id",
        )
        .fetch_all(&mut *self.conn().await)
        .await
        .expect("the events")
    }

    /// The state of a comment and who hid it, `-` for nobody.
    pub async fn state(&self, id: CommentId) -> String {
        let sql = format!(
            "select state || ' ' || coalesce(hidden_by, '-') from community.comments
             where id = '{id}'"
        );
        self.texts(&sql).await.join("")
    }

    /// A transaction that holds what `sql` locks.
    pub async fn hold(&self, sql: &str) -> Transaction<'static, Postgres> {
        let mut tx = self.t.db.pool().begin().await.expect("a transaction");
        run(&mut tx, sql).await;
        tx
    }

    pub async fn open(&self) -> Transaction<'static, Postgres> {
        self.hold("select 1").await
    }

    /// Holds the number of this paragraph, so that whoever changes it waits. The paragraph
    /// must have a visible comment.
    pub async fn hold_count(&self, place: Place) -> Transaction<'static, Postgres> {
        let (chapter, paragraph) = (place.chapter.unwrap(), place.paragraph.unwrap_or(""));
        let of = format!("where chapter_id = '{chapter}' and paragraph_id = '{paragraph}'");
        let there = format!("select count(*) from community.comment_counts {of}");
        assert_eq!(self.number(&there).await, 1, "no row to hold");
        self.hold(&format!(
            "select visible from community.comment_counts {of} for update"
        ))
        .await
    }

    /// Goes on as soon as `count` connections wait for a lock, or everything is `done` (then
    /// there is nothing to wait for, and the checks after it decide).
    pub async fn blocked(&self, count: i64, done: impl Fn() -> bool) {
        let mut conn = self.conn().await;
        let poll = async {
            let mut tick = tokio::time::interval(Duration::from_millis(10));
            loop {
                tick.tick().await;
                let waiting: i64 = sqlx::query_scalar(
                    "select count(*) from pg_stat_activity
                     where datname = current_database() and wait_event_type = 'Lock'",
                )
                .fetch_one(&mut *conn)
                .await
                .expect("the waiting connections");
                if waiting >= count || done() {
                    return;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(15), poll)
            .await
            .unwrap_or_else(|_| panic!("never saw {count} connections waiting for a lock"));
    }

    // ------------------------------------------------------------ people and stories

    async fn person(&self, handle: &str, capabilities: &[Capability], mfa: bool) -> Person {
        let id = UserId::new();
        sqlx::query(
            "insert into identity.users (id, handle, email, display_name, status, created_at)
             values ($1, $2, $2 || '@example.com', 'Bạn ' || $2, 'active', $3)",
        )
        .bind(id)
        .bind(handle)
        .bind(self.now() - time::Duration::days(30))
        .execute(&mut *self.conn().await)
        .await
        .unwrap_or_else(|e| panic!("insert {handle}: {e}"));
        Person {
            id,
            handle: handle.to_owned(),
            capabilities: capabilities.iter().copied().collect(),
            verified: true,
            mfa,
        }
    }

    pub async fn reader(&self, handle: &str) -> Person {
        self.person(handle, READER, false).await
    }

    /// An author has a pen name and no second factor.
    pub async fn author(&self, handle: &str) -> Person {
        let person = self.person(handle, AUTHOR, false).await;
        self.pen_name(&person).await;
        person
    }

    async fn pen_name(&self, person: &Person) {
        self.run(&format!(
            "insert into catalog.author_profiles (user_id, pen_name)
             values ('{}', 'Bút {}')",
            person.id, person.handle
        ))
        .await;
    }

    /// Moderates, and has given a code in this session.
    pub async fn staff(&self, handle: &str) -> Person {
        self.person(handle, STAFF, true).await
    }

    /// Every capability, a code in this session, and a pen name.
    pub async fn admin(&self, handle: &str) -> Person {
        let person = self.person(handle, Capability::ALL, true).await;
        self.pen_name(&person).await;
        person
    }

    /// The account was made so long ago.
    pub async fn joined(&self, person: &Person, ago: Duration) {
        sqlx::query("update identity.users set created_at = $2 where id = $1")
            .bind(person.id)
            .bind(self.now() - ago)
            .execute(&mut *self.conn().await)
            .await
            .expect("change the account");
    }

    /// As if this comment had been written just now.
    pub async fn written_now(&self, id: CommentId) {
        self.written_at(id, self.now()).await;
    }

    pub async fn written_at(&self, id: CommentId, at: OffsetDateTime) {
        sqlx::query("update community.comments set created_at = $2 where id = $1")
            .bind(id)
            .bind(at)
            .execute(&mut *self.conn().await)
            .await
            .expect("change the comment");
    }

    /// What ID-02 does before it sends its event.
    pub async fn close_account(&self, person: &Person) {
        self.run(&format!(
            "update identity.users set status = 'deleted', deleted_at = now() where id = '{}'",
            person.id
        ))
        .await;
    }

    /// A story in this state, with one chapter for each of these states. Every chapter has the
    /// paragraphs `p1`, `p2`, `p3` and one of its own, `c1` in the first, `c2` in the second.
    pub async fn story(
        &self,
        author: &Person,
        slug: &str,
        state: &str,
        chapters: &[&str],
    ) -> Story {
        let (id, by, mut conn) = (StoryId::new(), author.id, self.conn().await);
        let published = chapters.iter().filter(|c| **c == "published").count();
        let sql = format!(
            "insert into catalog.stories (id, slug, author_id, title, review_state,
                 published_chapter_count, last_chapter_at)
             values ('{id}', '{slug}', '{by}', 'Kiếm Tôn {slug} <b>', '{state}', {published},
                 '2027-01-15 08:00Z')"
        );
        run(&mut conn, &sql).await;
        let mut ids = Vec::new();
        for (place, state) in (1..).zip(chapters) {
            let (chapter, revision) = (ChapterId::new(), Uuid::now_v7());
            let public = matches!(*state, "published" | "hidden");
            let number = if public {
                place.to_string()
            } else {
                "null".to_owned()
            };
            let at = |yes: bool| if yes { "'2027-01-15 08:00Z'" } else { "null" };
            let (published, scheduled) = (at(public), at(*state == "scheduled"));
            let sql = format!(
                "insert into catalog.chapters (id, story_id, number, title, state, published_at,
                     scheduled_at, current_revision_id, word_count)
                 values ('{chapter}', '{id}', {number}, 'Hồi {place}', '{state}', {published},
                     {scheduled}, '{revision}', 4)"
            );
            run(&mut conn, &sql).await;
            let own = format!("c{place}");
            let paragraphs = ["p1", "p2", "p3", own.as_str()];
            revision_with(&mut conn, chapter, revision, by, 1, &paragraphs).await;
            ids.push(chapter);
        }
        Story {
            id,
            slug: slug.to_owned(),
            chapters: ids,
        }
    }

    /// A newer version of the chapter, with exactly these paragraphs.
    pub async fn rewrite(&self, chapter: ChapterId, by: &Person, paragraphs: &[&str]) {
        let (mut conn, revision) = (self.conn().await, Uuid::now_v7());
        revision_with(&mut conn, chapter, revision, by.id, 2, paragraphs).await;
        let sql = format!(
            "update catalog.chapters set current_revision_id = '{revision}'
             where id = '{chapter}'"
        );
        run(&mut conn, &sql).await;
    }

    // ------------------------------------------------------------ requests

    fn request(
        &self,
        who: Option<&Person>,
        method: &str,
        path: &str,
        body: Option<&Value>,
        key: Option<&str>,
    ) -> Request {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .extension(RequestId(REQUEST.to_owned()));
        if let Some(person) = who {
            request = request.extension(person.actor(self.clock.now()));
        }
        if let Some(key) = key {
            request = request.header("idempotency-key", key);
        }
        let body = body.map_or_else(Body::empty, |body| {
            Body::from(serde_json::to_vec(body).unwrap())
        });
        request
            .header("content-type", "application/json")
            .body(body)
            .expect("a request")
    }

    pub async fn ask(
        &self,
        who: Option<&Person>,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Answer {
        send(
            self.app.clone(),
            self.request(who, method, path, body, None),
        )
        .await
    }

    /// The same, at the same time as the test goes on.
    pub fn start(
        &self,
        who: &Person,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> JoinHandle<Answer> {
        let request = self.request(Some(who), method, path, body, None);
        tokio::spawn(send(self.app.clone(), request))
    }

    pub async fn get(&self, path: &str) -> Answer {
        self.ask(None, "GET", path, None).await
    }

    pub async fn post(&self, who: &Person, body: &Value) -> Answer {
        self.ask(Some(who), "POST", "/comments", Some(body)).await
    }

    pub async fn post_with_key(&self, who: &Person, body: &Value, key: &str) -> Answer {
        let request = self.request(Some(who), "POST", "/comments", Some(body), Some(key));
        send(self.app.clone(), request).await
    }

    pub async fn patch(&self, who: &Person, id: CommentId, text: &str) -> Answer {
        let path = format!("/comments/{id}");
        self.ask(Some(who), "PATCH", &path, Some(&json!({"body": text})))
            .await
    }

    /// `hide`, `restore` or `delete`, with the reason `spam` where a body is allowed.
    pub async fn act(&self, who: Option<&Person>, action: &str, id: CommentId) -> Answer {
        let (method, path, body) = action_on(action, id);
        self.ask(who, method, &path, body.as_ref()).await
    }

    pub fn start_act(&self, who: &Person, action: &str, id: CommentId) -> JoinHandle<Answer> {
        let (method, path, body) = action_on(action, id);
        self.start(who, method, &path, body.as_ref())
    }

    /// A comment that must be accepted, a good minute after the last one.
    pub async fn write(
        &self,
        who: &Person,
        place: Place,
        parent: Option<CommentId>,
        text: &str,
    ) -> CommentId {
        self.later(61 * SECOND);
        let answer = self.post(who, &place.body(parent, text)).await;
        answer.must_be(201, "").id()
    }

    /// Refused with this answer, and nothing in the database is different.
    pub async fn refused(
        &self,
        who: Option<&Person>,
        (method, path): (&str, &str),
        body: Option<&Value>,
        (status, code): (u16, &str),
    ) -> Answer {
        let before = self.everything().await;
        let answer = self.ask(who, method, path, body).await;
        let what = format!("{method} {path} {body:?}: {}", answer.text);
        assert_eq!(
            (answer.status, answer.code.as_str()),
            (status, code),
            "{what}"
        );
        assert_eq!(self.everything().await, before, "{what}");
        answer
    }

    pub fn ctx(&self, who: &Person) -> Ctx {
        Ctx {
            actor: who.actor(self.clock.now()),
            request_id: RequestId(REQUEST.to_owned()),
            now: self.clock.now(),
        }
    }

    /// The person leaves: the function that the handler calls, in a transaction of its own.
    pub fn start_forget(&self, who: &Person) -> JoinHandle<()> {
        let (pool, registry) = (self.t.db.pool().clone(), self.registry.clone());
        let (clock, id) = (self.clock.clone(), who.id);
        tokio::spawn(async move {
            let mut tx = pool.begin().await.expect("a transaction");
            forget_user(&mut tx, &registry, clock.as_ref(), id)
                .await
                .unwrap_or_else(|e| panic!("forget {id}: {e:?}"));
            tx.commit().await.expect("commit");
        })
    }

    /// Nothing of this person stands in any table of `community`.
    pub async fn no_trace_of(&self, who: &Person, when: &str) {
        for table in ["comments", "comment_counts", "first_votes"] {
            let sql = format!(
                "select count(*) from community.{table} t where strpos(t::text, '{}') > 0",
                who.id
            );
            assert_eq!(self.number(&sql).await, 0, "{when}: still in {table}");
        }
    }
}

fn action_on(action: &str, id: CommentId) -> (&'static str, String, Option<Value>) {
    match action {
        "delete" => ("DELETE", format!("/comments/{id}"), None),
        other => (
            "POST",
            format!("/comments/{id}/{other}"),
            Some(json!({"reason": "spam"})),
        ),
    }
}

/// Waits for a task, and passes on its panic.
pub async fn end<T>(task: JoinHandle<T>) -> T {
    let done = tokio::time::timeout(LIMIT, task).await;
    match done.unwrap_or_else(|_| panic!("no end within {LIMIT:?}")) {
        Ok(value) => value,
        Err(e) => std::panic::resume_unwind(e.into_panic()),
    }
}

pub async fn run(conn: &mut PgConnection, sql: &str) {
    sqlx::raw_sql(sql)
        .execute(conn)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

async fn revision_with(
    conn: &mut PgConnection,
    chapter: ChapterId,
    revision: Uuid,
    by: UserId,
    number: i32,
    paragraphs: &[&str],
) {
    let blocks: Vec<Value> = paragraphs
        .iter()
        .map(|id| json!({"id": id, "type": "paragraph", "text": "Lời văn.", "marks": []}))
        .collect();
    sqlx::query(
        "insert into catalog.chapter_revisions
             (id, chapter_id, revision_no, content, word_count, created_by)
         values ($1, $2, $3, $4, 4, $5)",
    )
    .bind(revision)
    .bind(chapter)
    .bind(number)
    .bind(json!({"version": 1, "blocks": blocks}))
    .bind(by)
    .execute(conn)
    .await
    .expect("insert a revision");
}

/// Random numbers (SplitMix64). The seed is printed, so that a failure can be repeated.
pub struct Random(u64);

impl Random {
    pub fn new() -> Self {
        // The low half of a UUIDv7 is random.
        let seed = Uuid::now_v7().as_u64_pair().1;
        println!("seed {seed}");
        Self(seed)
    }

    /// 0 to `end` - 1
    pub fn below(&mut self, end: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        usize::try_from((z ^ (z >> 31)) % end as u64).unwrap()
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
    /// With one subscriber in the program, `tracing` keeps the answer of the thread that comes
    /// first to an event, which may be another test. With two it asks the subscribers.
    _second: tracing::Dispatch,
    _guard: tracing::subscriber::DefaultGuard,
}

impl Statements {
    /// Proves on the way that it really counts.
    pub async fn count(world: &World) -> Self {
        let listener = Listener::default();
        let second = tracing::Dispatch::new(listener.clone());
        let guard = tracing::subscriber::set_default(listener.clone());
        let counter = Self {
            listener,
            _second: second,
            _guard: guard,
        };
        let mut conn = world.conn().await;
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

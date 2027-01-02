//! Acceptance tests for CM-02, parts `ratings` and `follows` of `community`.
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this
//! file. CI installs it from `acceptance/packs/CM-02/`.
//!
//! Needs `VOCUC_TEST_DATABASE_URL`.
#![allow(clippy::pedantic)]

#[path = "support/cm02_support.rs"]
mod support;

/// The routes of `community` on a database of their own, and the events that they send.
mod site {
    use std::collections::HashMap;
    use std::pin::Pin;
    use std::sync::Arc;
    use std::time::Duration;

    use axum::Router;
    use axum::body::{Body, to_bytes};
    use axum::http::{Request, header};
    use community::api::events::{FollowedV1, RatingChangedV1};
    use kernel::{Actor, Capability, Event, FixedClock, RequestId, StoryId, Timestamp, UserId};
    use platform::jobs::{JobContext, JobError, JobHandlerDef};
    use platform::testing::TestDb;
    use platform::{AppState, Config, ModuleDef, Ports, Registry, SubscriptionDef};
    use serde_json::Value;
    use sqlx::PgConnection;
    use tower::ServiceExt;

    use crate::support::{NOW, beside, person, run, story, texts};

    type Later<T> = Pin<Box<dyn Future<Output = T> + Send>>;

    fn ignore(_: JobContext, _: Value) -> Later<Result<(), JobError>> {
        Box::pin(async { Ok(()) })
    }

    /// Stands for the modules that count.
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
            SubscriptionDef {
                event_kind: RatingChangedV1::KIND,
                handler_kind: "acc.listen",
            },
            SubscriptionDef {
                event_kind: FollowedV1::KIND,
                handler_kind: "acc.listen",
            },
        ],
        schedules: &[],
        error_codes: &[],
        background: &[],
    };

    pub struct Answer {
        pub status: u16,
        pub text: String,
    }

    impl Answer {
        pub fn json(&self) -> Value {
            serde_json::from_str(&self.text).unwrap_or_else(|e| panic!("{e}: {}", self.text))
        }

        /// Status and code of a refusal.
        pub fn refusal(&self) -> (u16, String) {
            let code = self.json()["error"]["code"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            (self.status, code)
        }
    }

    pub struct Site {
        pub t: TestDb,
        pub clock: Arc<FixedClock>,
        pub registry: Arc<Registry>,
        pub conn: PgConnection,
        pub chi: UserId,
        pub binh: UserId,
        pub story: StoryId,
        app: Router,
    }

    /// A reader with a confirmed address and the rights of everybody.
    pub fn reader(id: UserId) -> Actor {
        actor(id, true, &[Capability::RatingCreate])
    }

    pub fn actor(id: UserId, verified: bool, capabilities: &[Capability]) -> Actor {
        Actor::User {
            id,
            roles: Vec::new(),
            capabilities: capabilities.iter().copied().collect(),
            verified,
            mfa_at: None,
            is_owner: false,
        }
    }

    impl Site {
        pub async fn new() -> Self {
            let t = TestDb::new().await;
            let mut conn = beside(&t).await;
            let chi = person(&mut conn, "chi", Some("Chi")).await;
            let binh = person(&mut conn, "binh", None).await;
            let story = story(&mut conn, chi).await;
            let clock = Arc::new(FixedClock::new(Timestamp::from_offset(NOW)));
            let mut modules = vec![community::module(), LISTENER];
            modules.extend_from_slice(community::api::PARTS);
            let registry = Arc::new(Registry::build(&modules).expect("the parts fit together"));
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
            let routes = modules
                .iter()
                .fold(Router::new(), |router, module| (module.routes)(router));
            let app = Router::new()
                .nest("/api/v1", routes)
                .layer(axum::Extension(RequestId("acc-cm-02".to_owned())))
                .with_state(state);
            Self {
                t,
                clock,
                registry,
                conn,
                chi,
                binh,
                story,
                app,
            }
        }

        /// `path` without `/api/v1`. The request can run beside the test.
        pub fn send(&self, who: Actor, method: &str, path: &str, body: &str) -> Later<Answer> {
            let request = Request::builder()
                .method(method)
                .uri(format!("/api/v1{path}"))
                .header(header::CONTENT_TYPE, "application/json")
                .extension(who)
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

        pub fn rate(&self, who: UserId, story: StoryId, score: u8) -> Later<Answer> {
            let path = format!("/stories/{story}/rating");
            self.send(reader(who), "PUT", &path, &format!("{{\"score\":{score}}}"))
        }

        pub fn unrate(&self, who: UserId, story: StoryId) -> Later<Answer> {
            let path = format!("/stories/{story}/rating");
            self.send(reader(who), "DELETE", &path, "")
        }

        /// `target` is `stories/{id}` or `authors/{id}`.
        pub fn follow(&self, who: UserId, method: &str, target: &str) -> Later<Answer> {
            self.send(reader(who), method, &format!("/{target}/follow"), "")
        }

        /// The data of the events since the last call, in the order in which they were sent.
        pub async fn events(&mut self) -> Vec<Value> {
            let sql = "with gone as (delete from platform.jobs where kind = 'acc.listen'
                           returning id, payload)
                       select payload::text from gone order by id";
            texts(&mut self.conn, sql)
                .await
                .iter()
                .map(|text| serde_json::from_str(text).expect("JSON"))
                .collect()
        }

        /// From now on no event can be stored.
        pub async fn break_events(&mut self) {
            let sql = "create function public.acc_fail() returns trigger language plpgsql
                           as $$ begin raise exception 'the test breaks this'; end $$;
                       create trigger acc_fail before insert on platform.jobs
                           for each row execute function public.acc_fail()";
            run(&mut self.conn, sql).await;
        }

        pub async fn repair_events(&mut self) {
            run(&mut self.conn, "drop trigger acc_fail on platform.jobs").await;
        }
    }

    pub async fn done(answer: Later<Answer>) {
        let answer = answer.await;
        let seen = (answer.status, answer.text.as_str());
        assert_eq!(seen, (204, ""), "done, and nothing to say");
    }

    /// More readers with an account.
    pub async fn more_people(site: &mut Site, count: usize) -> Vec<UserId> {
        let mut people = Vec::new();
        for i in 0..count {
            people.push(person(&mut site.conn, &format!("reader{i}"), None).await);
        }
        people
    }
}

mod ratings {
    use std::time::Duration;

    use kernel::{Actor, StoryId, UserId};
    use serde_json::{Value, json};

    use crate::site::{Site, actor, done, reader};
    use crate::support::{beside, in_time, number, run, story, texts, until_blocked};

    /// What a rating adds: count, sum, square sum.
    fn worth(score: &Value) -> [i64; 3] {
        score.as_i64().map_or([0; 3], |r| [1, r, r * r])
    }

    fn change(event: &Value) -> [i64; 3] {
        let (old, new) = (worth(&event["data"]["old"]), worth(&event["data"]["new"]));
        [new[0] - old[0], new[1] - old[1], new[2] - old[2]]
    }

    fn told(event: &Value) -> (Value, Value, bool) {
        let data = &event["data"];
        let first = data["first"].as_bool().expect("first");
        (data["old"].clone(), data["new"].clone(), first)
    }

    async fn stored(site: &mut Site) -> Vec<String> {
        let sql = "select story_id || ' ' || user_id || ' ' || score || ' '
                       || to_char(created_at at time zone 'UTC', 'HH24:MI') || ' '
                       || to_char(updated_at at time zone 'UTC', 'HH24:MI')
                   from community.ratings order by 1";
        texts(&mut site.conn, sql).await
    }

    /// Each event begins where the one before ended, and the last one ends at what is stored.
    fn chain(events: &[Value], mut from: Value, stored: &Value) {
        for event in events {
            let (old, new, _) = told(event);
            assert_eq!(old, from, "{events:?}");
            assert_ne!(old, new, "an event without a change: {events:?}");
            from = new;
        }
        assert_eq!(&from, stored, "{events:?}");
    }

    async fn score(site: &mut Site, who: UserId) -> Value {
        let sql = format!("select score::text from community.ratings where user_id = '{who}'");
        let found = texts(&mut site.conn, &sql).await;
        found
            .first()
            .map_or(Value::Null, |score| json!(score.parse::<i64>().unwrap()))
    }

    #[tokio::test]
    async fn delta_vector() {
        let mut site = Site::new().await;
        let (binh, id) = (site.binh, site.story);
        done(site.rate(binh, id, 3)).await;
        assert_eq!(
            stored(&mut site).await,
            [format!("{id} {binh} 3 10:00 10:00")]
        );
        site.clock.advance(Duration::from_secs(60));
        done(site.rate(binh, id, 5)).await;
        site.clock.advance(Duration::from_secs(60));
        done(site.rate(binh, id, 5)).await;
        assert_eq!(
            stored(&mut site).await,
            [format!("{id} {binh} 5 10:00 10:01")]
        );
        done(site.unrate(binh, id)).await;
        done(site.unrate(binh, id)).await;
        assert!(stored(&mut site).await.is_empty());
        done(site.rate(binh, id, 4)).await;

        let events = site.events().await;
        let changes: Vec<[i64; 3]> = events.iter().map(change).collect();
        assert_eq!(changes, [[1, 3, 9], [0, 2, 16], [-1, -5, -25], [1, 4, 16]]);
        let seen: Vec<(Value, Value, bool)> = events.iter().map(told).collect();
        let wanted = [
            (Value::Null, json!(3), true),
            (json!(3), json!(5), false),
            (json!(5), Value::Null, false),
            (Value::Null, json!(4), false),
        ];
        assert_eq!(seen, wanted, "one hot vote in total");
        for event in &events {
            assert_eq!(event["event"], "community.rating_changed.v1");
            assert_eq!(event["data"]["storyId"], id.to_string());
            assert_eq!(event["data"]["userId"], binh.to_string());
        }
        let times: Vec<&Value> = events.iter().map(|event| &event["occurredAt"]).collect();
        let (start, later) = ("2027-01-15T10:00:00Z", "2027-01-15T10:01:00Z");
        assert_eq!(times[..2], [&json!(start), &json!(later)]);

        // Another reader and another story have their own rating and their own hot vote.
        let mai = crate::site::more_people(&mut site, 1).await[0];
        let other = story(&mut site.conn, site.chi).await;
        done(site.rate(mai, id, 1)).await;
        done(site.rate(binh, other, 2)).await;
        let firsts: Vec<bool> = site.events().await.iter().map(|e| told(e).2).collect();
        assert_eq!(firsts, [true, true]);
        assert_eq!(stored(&mut site).await.len(), 3);
    }

    #[tokio::test]
    async fn two_changes_at_once() {
        let mut site = Site::new().await;
        let (binh, id) = (site.binh, site.story);
        let (mut holder, mut watcher) = (beside(&site.t).await, beside(&site.t).await);
        for round in 0..3 {
            done(site.unrate(binh, id)).await;
            done(site.rate(binh, id, 3)).await;
            site.events().await;
            let sql = "begin; select 1 from community.ratings for update";
            run(&mut holder, sql).await;
            let one = tokio::spawn(site.rate(binh, id, 5));
            let two = tokio::spawn(if round == 0 {
                site.rate(binh, id, 4)
            } else {
                site.unrate(binh, id)
            });
            until_blocked(&mut watcher, 2).await;
            run(&mut holder, "commit").await;
            for work in [one, two] {
                let answer = in_time("a rating", work).await.expect("it ends");
                assert_eq!(answer.status, 204, "{}", answer.text);
            }
            let events = site.events().await;
            assert_eq!(events.len(), 2, "{events:?}");
            let now = score(&mut site, binh).await;
            chain(&events, json!(3), &now);
        }
        // Removed twice at once is removed once.
        done(site.rate(binh, id, 2)).await;
        site.events().await;
        let sql = "begin; select 1 from community.ratings for update";
        run(&mut holder, sql).await;
        let works = [(); 2].map(|()| tokio::spawn(site.unrate(binh, id)));
        until_blocked(&mut watcher, 2).await;
        run(&mut holder, "commit").await;
        for work in works {
            let answer = in_time("a removal", work).await.expect("it ends");
            assert_eq!(answer.status, 204, "{}", answer.text);
        }
        let events = site.events().await;
        assert_eq!(events.len(), 1, "{events:?}");
        chain(&events, json!(2), &Value::Null);
    }

    /// Two first ratings of one reader meet while there is no row yet.
    #[tokio::test]
    async fn first_rating_twice_at_once() {
        let mut site = Site::new().await;
        let (binh, id) = (site.binh, site.story);
        let (mut holder, mut watcher) = (beside(&site.t).await, beside(&site.t).await);
        let sql = format!(
            "begin; insert into community.ratings (story_id, user_id, score)
                 values ('{id}', '{binh}', 1)"
        );
        run(&mut holder, &sql).await;
        let works = [3, 5].map(|score| tokio::spawn(site.rate(binh, id, score)));
        until_blocked(&mut watcher, 2).await;
        run(&mut holder, "rollback").await;
        for work in works {
            let answer = in_time("a first rating", work).await.expect("it ends");
            assert_eq!(answer.status, 204, "{}", answer.text);
        }
        let events = site.events().await;
        let firsts: Vec<bool> = events.iter().map(|e| told(e).2).collect();
        assert_eq!(firsts, [true, false], "one hot vote");
        let now = score(&mut site, binh).await;
        chain(&events, Value::Null, &now);
    }

    #[tokio::test]
    async fn refused_changes_nothing() {
        let mut site = Site::new().await;
        let (chi, binh, id) = (site.chi, site.binh, site.story);
        let path = format!("/stories/{id}/rating");
        // The limits themselves are good.
        done(site.rate(binh, id, 1)).await;
        done(site.rate(binh, id, 5)).await;
        site.events().await;
        let before = stored(&mut site).await;
        for (body, reason) in [
            ("{\"score\":0}", "too_small"),
            ("{\"score\":6}", "too_large"),
            ("{\"score\":4294967295}", "too_large"),
            ("{\"score\":2.5}", "invalid"),
            ("{\"score\":-1}", "invalid"),
            ("{\"score\":\"5\"}", "invalid"),
            ("{\"score\":null}", "invalid"),
            ("{\"score\":4,\"text\":\"hay\"}", "invalid"),
            ("{}", "invalid"),
            ("", "invalid"),
            ("[4", "invalid"),
        ] {
            let answer = site.send(reader(binh), "PUT", &path, body).await;
            let wanted = (422, "rating.invalid".to_owned());
            assert_eq!(answer.refusal(), wanted, "{body}");
            let fields = &answer.json()["error"]["fields"];
            assert_eq!(*fields, json!({"score": reason}), "{body}");
        }
        let guest = || Actor::Guest { device: None };
        let rights = [kernel::Capability::RatingCreate];
        for method in ["PUT", "DELETE"] {
            for (who, status, code) in [
                (guest(), 401, "auth.required"),
                (actor(binh, true, &[]), 403, "auth.forbidden"),
                (actor(binh, false, &rights), 403, "auth.verify_email"),
            ] {
                // Who may not rate learns nothing about the body.
                let answer = site.send(who, method, &path, "{\"score\":9}").await;
                assert_eq!(answer.refusal(), (status, code.to_owned()), "{method}");
            }
        }
        let own = site.rate(chi, id, 5).await;
        assert_eq!(own.refusal(), (403, "rating.own_story".to_owned()));

        let missing = (404, "catalog.story_not_found".to_owned());
        for closed in [
            "review_state = 'hidden'",
            "review_state = 'draft'",
            "deleted_at = now()",
            "published_chapter_count = 0",
        ] {
            let other = story(&mut site.conn, chi).await;
            let sql = format!("update catalog.stories set {closed} where id = '{other}'");
            run(&mut site.conn, &sql).await;
            // Not even the author learns here that it exists.
            for who in [binh, chi] {
                let answer = site.rate(who, other, 4).await;
                assert_eq!(answer.refusal(), missing, "{closed}");
            }
        }
        let unknown = site.rate(binh, StoryId::new(), 4).await;
        assert_eq!(unknown.refusal(), missing);
        let no_id = "/stories/kiem-ton/rating";
        let answer = site.send(reader(binh), "PUT", no_id, "{\"score\":4}").await;
        assert_eq!(answer.refusal(), missing);
        assert_eq!(stored(&mut site).await, before);
        assert!(site.events().await.is_empty());
    }

    /// Whoever rated a story before it was hidden can still take the rating back.
    #[tokio::test]
    async fn removed_from_a_hidden_story() {
        let mut site = Site::new().await;
        let (binh, id) = (site.binh, site.story);
        done(site.rate(binh, id, 2)).await;
        site.events().await;
        let sql = "update catalog.stories set review_state = 'hidden'";
        run(&mut site.conn, sql).await;
        done(site.unrate(binh, id)).await;
        let events = site.events().await;
        assert_eq!(events.len(), 1);
        assert_eq!(told(&events[0]), (json!(2), Value::Null, false));
        done(site.unrate(binh, StoryId::new())).await;
        assert!(site.events().await.is_empty());
    }

    #[tokio::test]
    async fn twenty_a_day() {
        let mut site = Site::new().await;
        let binh = site.binh;
        let mut stories = Vec::new();
        for _ in 0..23 {
            stories.push(story(&mut site.conn, site.chi).await);
        }
        for id in &stories[..20] {
            done(site.rate(binh, *id, 4)).await;
        }
        let full = (429, "rating.daily_limit".to_owned());
        let answer = site.rate(binh, stories[20], 4).await;
        assert_eq!(answer.refusal(), full);
        assert_eq!(site.events().await.len(), 20, "the last one sent nothing");
        // A change is no new rating, and another reader has a day of their own.
        done(site.rate(binh, stories[0], 1)).await;
        let mai = crate::site::more_people(&mut site, 1).await[0];
        done(site.rate(mai, stories[20], 4)).await;
        // A rating that is taken back makes room for one.
        done(site.unrate(binh, stories[1])).await;
        done(site.rate(binh, stories[20], 4)).await;
        assert_eq!(site.rate(binh, stories[21], 4).await.refusal(), full);

        // 16:59:59 UTC is still the same day in Vietnam, 17:00:00 is the next one.
        site.clock.advance(Duration::from_secs(7 * 3600 - 1));
        assert_eq!(site.rate(binh, stories[21], 4).await.refusal(), full);
        site.clock.advance(Duration::from_secs(1));
        done(site.rate(binh, stories[21], 4)).await;
        let sql = format!("select count(*) from community.ratings where user_id = '{binh}'");
        assert_eq!(number(&mut site.conn, &sql).await, 21);
    }

    /// Four requests count while nobody can write; one place is left.
    #[tokio::test]
    async fn twenty_a_day_at_once() {
        let mut site = Site::new().await;
        let (chi, binh) = (site.chi, site.binh);
        for _ in 0..19 {
            let id = story(&mut site.conn, chi).await;
            done(site.rate(binh, id, 4)).await;
        }
        site.events().await;
        let (mut holder, mut watcher) = (beside(&site.t).await, beside(&site.t).await);
        let sql = "begin; lock table community.ratings in share row exclusive mode";
        run(&mut holder, sql).await;
        let mut works = Vec::new();
        for _ in 0..4 {
            let id = story(&mut site.conn, chi).await;
            works.push(tokio::spawn(site.rate(binh, id, 4)));
        }
        until_blocked(&mut watcher, 4).await;
        run(&mut holder, "commit").await;
        let mut seen = Vec::new();
        for work in works {
            seen.push(in_time("a rating", work).await.expect("it ends").status);
        }
        seen.sort_unstable();
        assert_eq!(seen, [204, 429, 429, 429]);
        let sql = "select count(*) from community.ratings";
        assert_eq!(number(&mut site.conn, sql).await, 20);
        assert_eq!(site.events().await.len(), 1);
    }

    #[tokio::test]
    async fn all_or_nothing() {
        let mut site = Site::new().await;
        let (binh, id) = (site.binh, site.story);
        site.break_events().await;
        assert_eq!(site.rate(binh, id, 3).await.status, 500);
        assert!(stored(&mut site).await.is_empty());
        let votes = "select count(*) from community.first_votes";
        assert_eq!(number(&mut site.conn, votes).await, 0);
        site.repair_events().await;
        done(site.rate(binh, id, 3)).await;
        let events = site.events().await;
        assert_eq!(told(&events[0]), (Value::Null, json!(3), true));
        site.break_events().await;
        assert_eq!(site.rate(binh, id, 4).await.status, 500);
        assert_eq!(site.unrate(binh, id).await.status, 500);
        assert_eq!(score(&mut site, binh).await, json!(3));
    }

    /// The limit asks for the ratings of one reader; without an index it reads all of them.
    #[tokio::test]
    async fn index_of_the_limit() {
        let mut site = Site::new().await;
        let sql = "select count(*) from pg_index i
                   where i.indrelid = 'community.ratings'::regclass and i.indpred is null
                     and pg_get_indexdef(i.indexrelid) like '%(user_id, created_at%'";
        assert_eq!(number(&mut site.conn, sql).await, 1);
    }
}

mod follows {
    use kernel::{Actor, StoryId, UserId};
    use serde_json::{Value, json};

    use crate::site::{Site, actor, done, more_people, reader};
    use crate::support::{beside, in_time, number, person, run, story, until_blocked};

    async fn rows(site: &mut Site) -> i64 {
        let sql = "select (select count(*) from community.story_follows)
                       + (select count(*) from community.author_follows)";
        number(&mut site.conn, sql).await
    }

    /// What the events say: followed or not, and whether it is a hot vote.
    fn told(events: &[Value]) -> Vec<(bool, bool)> {
        events
            .iter()
            .map(|event| {
                let data = &event["data"];
                let bit = |name: &str| data[name].as_bool().expect("a truth value");
                (bit("followed"), bit("first"))
            })
            .collect()
    }

    #[tokio::test]
    async fn repeat_one_event() {
        let mut site = Site::new().await;
        let (chi, binh, id) = (site.chi, site.binh, site.story);
        for (target, kind, name, hot) in [
            (format!("stories/{id}"), "story", id.to_string(), true),
            (format!("authors/{chi}"), "author", chi.to_string(), false),
        ] {
            let works: Vec<_> = (0..100)
                .map(|_| tokio::spawn(site.follow(binh, "PUT", &target)))
                .collect();
            for work in works {
                let answer = in_time("a follow", work).await.expect("it ends");
                assert_eq!(answer.status, 204, "{}", answer.text);
            }
            assert_eq!(rows(&mut site).await, 1);
            let events = site.events().await;
            assert_eq!(told(&events), [(true, hot)], "{kind}: one event");
            assert_eq!(events[0]["event"], "community.followed.v1");
            assert_eq!(events[0]["occurredAt"], "2027-01-15T10:00:00Z");
            let data = json!({"targetType": kind, "targetId": name, "userId": binh.to_string(),
                "followed": true, "first": hot});
            assert_eq!(events[0]["data"], data);

            // Both at the same time: row, number and events say the same after each round.
            let mut before = 1;
            for round in 0..50 {
                let on = tokio::spawn(site.follow(binh, "PUT", &target));
                let off = tokio::spawn(site.follow(binh, "DELETE", &target));
                for work in [on, off] {
                    let answer = in_time("one of both", work).await.expect("it ends");
                    assert_eq!(answer.status, 204, "{}", answer.text);
                }
                let after = rows(&mut site).await;
                let events = told(&site.events().await);
                let sum: i64 = events.iter().map(|(on, _)| if *on { 1 } else { -1 }).sum();
                assert_eq!(after - before, sum, "round {round}: {events:?}");
                assert!(events.iter().all(|(_, first)| !first), "{events:?}");
                before = after;
            }
            done(site.follow(binh, "DELETE", &target)).await;
            assert_eq!(rows(&mut site).await, 0);
            site.events().await;
        }
    }

    /// The same as above, but certain: both requests meet at one row.
    #[tokio::test]
    async fn twice_at_once() {
        let mut site = Site::new().await;
        let (chi, binh, id) = (site.chi, site.binh, site.story);
        let (mut holder, mut watcher) = (beside(&site.t).await, beside(&site.t).await);
        for (target, table, column, hot) in [
            (format!("stories/{id}"), "story_follows", "story_id", true),
            (
                format!("authors/{chi}"),
                "author_follows",
                "author_id",
                false,
            ),
        ] {
            let uuid = target.split('/').next_back().expect("the id").to_owned();
            let insert = format!(
                "begin; insert into community.{table} (user_id, {column})
                     values ('{binh}', '{uuid}')"
            );
            let lock = format!("begin; select 1 from community.{table} for update");
            for (method, start, end, wanted) in [
                ("PUT", &insert, "rollback", (true, hot)),
                ("DELETE", &lock, "commit", (false, false)),
            ] {
                run(&mut holder, start).await;
                let works = [(); 2].map(|()| tokio::spawn(site.follow(binh, method, &target)));
                until_blocked(&mut watcher, 2).await;
                run(&mut holder, end).await;
                for work in works {
                    let answer = in_time("one of both", work).await.expect("it ends");
                    assert_eq!(answer.status, 204, "{}", answer.text);
                }
                let events = told(&site.events().await);
                assert_eq!(events, [wanted], "{method} {target}");
            }
            assert_eq!(rows(&mut site).await, 0);
        }
    }

    #[tokio::test]
    async fn one_hot_vote() {
        let mut site = Site::new().await;
        let (chi, binh, id) = (site.chi, site.binh, site.story);
        let (one, author) = (format!("stories/{id}"), format!("authors/{chi}"));
        for target in [&one, &author] {
            for method in ["PUT", "DELETE", "DELETE", "PUT"] {
                done(site.follow(binh, method, target)).await;
            }
        }
        let events = told(&site.events().await);
        let story_events = [(true, true), (false, false), (true, false)];
        let author_events = [(true, false), (false, false), (true, false)];
        assert_eq!(events, [story_events, author_events].concat());
        // A rating of the same reader is a vote of its own, and so is another reader.
        done(site.rate(binh, id, 4)).await;
        assert_eq!(site.events().await[0]["data"]["first"], true);
        let mai = more_people(&mut site, 1).await[0];
        done(site.follow(mai, "PUT", &one)).await;
        // The author may follow their own story.
        done(site.follow(chi, "PUT", &one)).await;
        assert_eq!(told(&site.events().await), [(true, true), (true, true)]);
    }

    #[tokio::test]
    async fn refused_changes_nothing() {
        let mut site = Site::new().await;
        let (chi, binh, id) = (site.chi, site.binh, site.story);
        let (one, author) = (format!("stories/{id}"), format!("authors/{chi}"));
        // `lan` has no confirmed address and no capability, and may follow all the same.
        for target in [&one, &author] {
            let path = format!("/{target}/follow");
            done(site.send(actor(binh, false, &[]), "PUT", &path, "")).await;
            for method in ["PUT", "DELETE"] {
                let guest = Actor::Guest { device: None };
                let answer = site.send(guest, method, &path, "").await;
                let wanted = (401, "auth.required".to_owned());
                assert_eq!(answer.refusal(), wanted, "{method} {target}");
            }
        }
        site.events().await;
        let own = site.follow(chi, "PUT", &author).await;
        assert_eq!(own.refusal(), (403, "follow.self".to_owned()));
        // Somebody who reads only is no author, and neither is an unknown id or no id.
        let nobody = (404, "follow.author_not_found".to_owned());
        for target in [binh.to_string(), UserId::new().to_string(), "chi".into()] {
            let answer = site.follow(chi, "PUT", &format!("authors/{target}")).await;
            assert_eq!(answer.refusal(), nobody, "{target}");
        }
        let missing = (404, "catalog.story_not_found".to_owned());
        for target in [StoryId::new().to_string(), "kiem-ton".into()] {
            let answer = site.follow(chi, "PUT", &format!("stories/{target}")).await;
            assert_eq!(answer.refusal(), missing, "{target}");
        }
        let sql = "update catalog.stories set review_state = 'hidden'";
        run(&mut site.conn, sql).await;
        for who in [chi, binh] {
            let answer = site.follow(who, "PUT", &one).await;
            assert_eq!(answer.refusal(), missing, "a hidden story");
        }
        assert_eq!(rows(&mut site).await, 2);
        assert!(site.events().await.is_empty());
        // Who follows a hidden story can still stop.
        done(site.follow(binh, "DELETE", &one)).await;
        assert_eq!(told(&site.events().await), [(false, false)]);
    }

    async fn follows_of(site: &mut Site, who: UserId, stories: usize, authors: usize) {
        let sql = format!(
            "insert into community.story_follows (user_id, story_id)
                 select '{who}', gen_random_uuid() from generate_series(1, {stories});
             insert into community.author_follows (user_id, author_id)
                 select '{who}', gen_random_uuid() from generate_series(1, {authors})"
        );
        run(&mut site.conn, &sql).await;
    }

    /// Stories and authors count together.
    #[tokio::test]
    async fn five_thousand() {
        let mut site = Site::new().await;
        let (chi, binh, id) = (site.chi, site.binh, site.story);
        let (one, author) = (format!("stories/{id}"), format!("authors/{chi}"));
        let dung = person(&mut site.conn, "dung", Some("Dung")).await;
        let more = story(&mut site.conn, chi).await;
        let (more, dung) = (format!("stories/{more}"), format!("authors/{dung}"));
        follows_of(&mut site, binh, 2_999, 1_999).await;
        done(site.follow(binh, "PUT", &one)).await;
        done(site.follow(binh, "PUT", &author)).await;
        assert_eq!(site.events().await.len(), 2, "exactly 5,000");
        let full = (409, "follow.limit".to_owned());
        for target in [&more, &dung] {
            let answer = site.follow(binh, "PUT", target).await;
            assert_eq!(answer.refusal(), full, "{target}");
        }
        assert_eq!(rows(&mut site).await, 5_000);
        assert!(site.events().await.is_empty());
        // Who follows already is not refused, and another reader has places of their own.
        done(site.follow(binh, "PUT", &one)).await;
        done(site.follow(binh, "PUT", &author)).await;
        let mai = more_people(&mut site, 1).await[0];
        done(site.follow(mai, "PUT", &more)).await;
        done(site.follow(binh, "DELETE", &one)).await;
        done(site.follow(binh, "PUT", &dung)).await;
        assert_eq!(site.follow(binh, "PUT", &one).await.refusal(), full);
    }

    /// Three requests count while nobody can write; one place is left.
    #[tokio::test]
    async fn five_thousand_at_once() {
        let mut site = Site::new().await;
        let (chi, binh, id) = (site.chi, site.binh, site.story);
        let more = story(&mut site.conn, chi).await;
        follows_of(&mut site, binh, 2_500, 2_499).await;
        let (mut holder, mut watcher) = (beside(&site.t).await, beside(&site.t).await);
        let sql = "begin; lock table community.story_follows, community.author_follows
                       in share row exclusive mode";
        run(&mut holder, sql).await;
        let targets = [
            format!("stories/{id}"),
            format!("stories/{more}"),
            format!("authors/{chi}"),
        ];
        let works = targets.map(|target| tokio::spawn(site.follow(binh, "PUT", &target)));
        until_blocked(&mut watcher, 3).await;
        run(&mut holder, "commit").await;
        let mut seen = Vec::new();
        for work in works {
            seen.push(in_time("a follow", work).await.expect("it ends").status);
        }
        seen.sort_unstable();
        assert_eq!(seen, [204, 409, 409]);
        assert_eq!(rows(&mut site).await, 5_000);
        assert_eq!(site.events().await.len(), 1);
    }

    #[tokio::test]
    async fn state_of_an_author() {
        let mut site = Site::new().await;
        let (chi, binh) = (site.chi, site.binh);
        let mai = more_people(&mut site, 1).await[0];
        let author = format!("authors/{chi}");
        let path = format!("/{author}/follow");
        done(site.follow(mai, "PUT", &author)).await;
        for (method, following) in [("DELETE", false), ("PUT", true)] {
            done(site.follow(binh, method, &author)).await;
            let answer = site.follow(binh, "GET", &author).await;
            let seen = (answer.status, answer.json());
            assert_eq!(seen, (200, json!({"following": following})));
        }
        let unknown = format!("authors/{}", UserId::new());
        let answer = site.follow(binh, "GET", &unknown).await;
        assert_eq!(answer.json(), json!({"following": false}));
        let unverified = site.send(actor(mai, false, &[]), "GET", &path, "").await;
        assert_eq!(unverified.json(), json!({"following": true}));
        let guest = Actor::Guest { device: None };
        let answer = site.send(guest, "GET", &path, "").await;
        assert_eq!(answer.refusal(), (401, "auth.required".to_owned()));
        let id = site.story;
        let state = community::api::my_state(&mut site.conn, binh, id)
            .await
            .expect("the state of a reader");
        assert!(state.following_author && !state.following);
    }

    #[tokio::test]
    async fn all_or_nothing() {
        let mut site = Site::new().await;
        let (chi, binh, id) = (site.chi, site.binh, site.story);
        let targets = [format!("stories/{id}"), format!("authors/{chi}")];
        let votes = "select count(*) from community.first_votes";
        site.break_events().await;
        for target in &targets {
            assert_eq!(site.follow(binh, "PUT", target).await.status, 500);
        }
        assert_eq!(rows(&mut site).await, 0);
        assert_eq!(number(&mut site.conn, votes).await, 0);
        site.repair_events().await;
        for target in &targets {
            done(site.follow(binh, "PUT", target)).await;
        }
        let events = told(&site.events().await);
        assert_eq!(events, [(true, true), (true, false)]);
        site.break_events().await;
        for target in &targets {
            let answer = site.send(reader(binh), "DELETE", &format!("/{target}/follow"), "");
            assert_eq!(answer.await.status, 500);
        }
        assert_eq!(rows(&mut site).await, 2);
    }
}

mod leaving {
    use community::api::testing::forget_user;
    use platform::testing::TestDb;
    use serde_json::json;
    use sqlx::PgConnection;

    use crate::site::{Site, done, more_people};
    use crate::support::{beside, in_time, number, run, until_blocked};

    /// Every write of a person waits for the one lock of this person, before it reads or locks
    /// anything. Other people go on.
    #[tokio::test]
    async fn one_lock_for_a_person() {
        let mut site = Site::new().await;
        let (chi, binh, id) = (site.chi, site.binh, site.story);
        let mai = more_people(&mut site, 1).await[0];
        let (one, author) = (format!("stories/{id}"), format!("authors/{chi}"));
        let (mut holder, mut watcher) = two_more(&site.t).await;
        let lock = format!(
            "begin; select pg_advisory_xact_lock(
                 hashtextextended('community.person:' || '{binh}', 0))"
        );
        // A table that somebody has only read is not free for this lock either.
        let all_free = "begin; set local lock_timeout = '2s';
            lock table community.ratings, community.story_follows, community.author_follows,
                community.first_votes, community.comments, catalog.stories,
                catalog.author_profiles, platform.jobs in access exclusive mode;
            rollback";
        for (method, target) in [
            ("PUT", "rating"),
            ("DELETE", "rating"),
            ("PUT", one.as_str()),
            ("DELETE", one.as_str()),
            ("PUT", author.as_str()),
            ("DELETE", author.as_str()),
        ] {
            run(&mut holder, &lock).await;
            let work = tokio::spawn(match (method, target) {
                ("PUT", "rating") => site.rate(binh, id, 4),
                (_, "rating") => site.unrate(binh, id),
                _ => site.follow(binh, method, target),
            });
            until_blocked(&mut watcher, 1).await;
            run(&mut watcher, all_free).await;
            in_time("another person", done(site.rate(mai, id, 3))).await;
            in_time("another person", done(site.follow(mai, "PUT", &one))).await;
            run(&mut holder, "commit").await;
            let answer = in_time("the write", work).await.expect("it ends");
            assert_eq!(answer.status, 204, "{method} {target}: {}", answer.text);
        }
        run(&mut holder, &lock).await;
        let work = forget(&site, beside(&site.t).await);
        until_blocked(&mut watcher, 1).await;
        run(&mut watcher, all_free).await;
        run(&mut holder, "commit").await;
        in_time("the removal", work).await.expect("it ends");
    }

    fn forget(site: &Site, mut conn: PgConnection) -> tokio::task::JoinHandle<()> {
        let (registry, clock, who) = (site.registry.clone(), site.clock.clone(), site.binh);
        tokio::spawn(async move {
            forget_user(&mut conn, &registry, clock.as_ref(), who)
                .await
                .expect("the person is forgotten");
        })
    }

    async fn two_more(t: &TestDb) -> (PgConnection, PgConnection) {
        (beside(t).await, beside(t).await)
    }

    /// A change that commits while the person is being removed: the event takes away exactly
    /// what was counted, not what stood there a moment before.
    #[tokio::test]
    async fn takes_away_what_was_counted() {
        let mut site = Site::new().await;
        let (chi, binh, id) = (site.chi, site.binh, site.story);
        let (one, author) = (format!("stories/{id}"), format!("authors/{chi}"));
        done(site.rate(binh, id, 3)).await;
        done(site.follow(binh, "PUT", &one)).await;
        done(site.follow(binh, "PUT", &author)).await;
        site.events().await;
        let (mut holder, mut watcher) = two_more(&site.t).await;
        let change = "begin; update community.ratings set score = 5";
        run(&mut holder, change).await;
        let work = forget(&site, beside(&site.t).await);
        until_blocked(&mut watcher, 1).await;
        run(&mut holder, "commit").await;
        in_time("the removal", work).await.expect("it ends");
        let events = site.events().await;
        let ratings: Vec<_> = events
            .iter()
            .filter(|e| e["event"] == "community.rating_changed.v1")
            .map(|e| (e["data"]["old"].clone(), e["data"]["new"].clone()))
            .collect();
        assert_eq!(ratings, [(json!(5), json!(null))]);
        assert_eq!(events.len(), 3, "{events:?}");
    }

    /// The same for somebody who stops following at that moment: one event, not two.
    #[tokio::test]
    async fn stops_following_once() {
        for table in ["story_follows", "author_follows", "ratings"] {
            let mut site = Site::new().await;
            let (chi, binh, id) = (site.chi, site.binh, site.story);
            done(site.rate(binh, id, 3)).await;
            let targets = [format!("stories/{id}"), format!("authors/{chi}")];
            for target in &targets {
                done(site.follow(binh, "PUT", target)).await;
            }
            site.events().await;
            let (mut holder, mut watcher) = two_more(&site.t).await;
            let sql = format!("begin; delete from community.{table}");
            run(&mut holder, &sql).await;
            let work = forget(&site, beside(&site.t).await);
            until_blocked(&mut watcher, 1).await;
            run(&mut holder, "commit").await;
            in_time("the removal", work).await.expect("it ends");
            // The other transaction tells about its own row; this one about the other two.
            let events = site.events().await;
            assert_eq!(events.len(), 2, "{table}: {events:?}");
            let left = "select (select count(*) from community.ratings)
                            + (select count(*) from community.story_follows)
                            + (select count(*) from community.author_follows)
                            + (select count(*) from community.first_votes)";
            assert_eq!(number(&mut site.conn, left).await, 0);
        }
    }
}

mod facts {
    use community::api::{StoryFacts, story_facts};
    use kernel::StoryId;

    use crate::site::{Site, done, more_people};
    use crate::support::{run, story};

    /// The numbers that the nightly check compares with the counters.
    #[tokio::test]
    async fn of_stories() {
        let mut site = Site::new().await;
        let (chi, id) = (site.chi, site.story);
        let other = story(&mut site.conn, chi).await;
        let people = more_people(&mut site, 3).await;
        for (who, score) in people.iter().zip([1, 4, 5]) {
            done(site.rate(*who, id, score)).await;
        }
        for who in &people[..2] {
            done(site.follow(*who, "PUT", &format!("stories/{id}"))).await;
        }
        let author = format!("authors/{chi}");
        done(site.follow(people[0], "PUT", &author)).await;
        let comments = format!(
            "insert into community.comments (id, story_id, body, state, chapter_id) values
                 (gen_random_uuid(), '{id}', 'a', 'visible', null),
                 (gen_random_uuid(), '{id}', 'b', 'visible', gen_random_uuid()),
                 (gen_random_uuid(), '{id}', 'c', 'hidden', null),
                 (gen_random_uuid(), '{id}', '', 'deleted', null),
                 (gen_random_uuid(), '{other}', 'd', 'visible', null)"
        );
        run(&mut site.conn, &comments).await;
        let unknown = StoryId::new();
        let asked = [other, unknown, id];
        let found = story_facts(&mut site.conn, &asked)
            .await
            .expect("the facts");
        let none = |story, comments| StoryFacts {
            story,
            followers: 0,
            comments,
            rating_count: 0,
            rating_sum: 0,
            rating_sq_sum: 0,
        };
        let full = StoryFacts {
            story: id,
            followers: 2,
            comments: 2,
            rating_count: 3,
            rating_sum: 10,
            rating_sq_sum: 42,
        };
        assert_eq!(found, [none(other, 1), none(unknown, 0), full]);
        let nothing = story_facts(&mut site.conn, &[]).await.expect("no facts");
        assert!(nothing.is_empty());
    }
}

//! Acceptance tests for CM-02, part `votes` of `stats`: what becomes of the events of
//! `community`.
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this
//! file. CI installs it from `acceptance/packs/CM-02/`.
//!
//! Needs `VOCUC_TEST_DATABASE_URL`.
#![allow(clippy::pedantic)]

#[path = "support/cm02_support.rs"]
mod support;

/// The three crates on a database of their own, and a worker that the test moves by hand.
mod world {
    use std::pin::Pin;
    use std::sync::Arc;

    use community::api::events::{
        CommentCreatedV1, CommentVisibilityV1, FollowTarget, FollowedV1, RatingChangedV1,
    };
    use kernel::{CommentId, Event, FixedClock, StoryId, Timestamp, UserId};
    use platform::jobs::{JobContext, JobError};
    use platform::testing::TestDb;
    use platform::{Db, ModuleDef, Ports, Registry};
    use serde_json::{Value, json};
    use sqlx::PgConnection;
    use time::OffsetDateTime;
    use uuid::Uuid;

    use crate::support::{NOW, beside, person, run, story, texts};

    pub type Later<T> = Pin<Box<dyn Future<Output = T> + Send>>;
    pub const CHECK: &str = "stats.check_counters";

    pub fn modules() -> Vec<ModuleDef> {
        let mut all = vec![catalog::module(), community::module(), stats::module()];
        all.extend_from_slice(catalog::api::PARTS);
        all.extend_from_slice(community::api::PARTS);
        all.extend_from_slice(stats::api::PARTS);
        all
    }

    /// Does jobs as the worker does, one call for one job.
    #[derive(Clone)]
    pub struct Courier {
        pub db: Db,
        pub clock: Arc<FixedClock>,
        pub registry: Arc<Registry>,
    }

    impl Courier {
        pub fn work(&self, kind: &str, payload: Value) -> Later<Result<(), JobError>> {
            let all = modules();
            let job = all
                .iter()
                .flat_map(|module| module.jobs)
                .find(|job| job.kind == kind)
                .unwrap_or_else(|| panic!("no job {kind}"));
            let context = JobContext {
                db: self.db.clone(),
                clock: self.clock.clone(),
                job_id: 1,
                attempt: 1,
                ports: Arc::new(Ports::default()),
                registry: self.registry.clone(),
            };
            (job.handler)(context, payload)
        }

        /// One delivery of the event to its only listener.
        pub fn bring(&self, payload: &Value) -> Later<Result<(), JobError>> {
            let event = payload["event"].as_str().expect("the kind of the event");
            let listeners = self.registry.subscribers(event);
            assert_eq!(listeners.len(), 1, "who listens to {event}: {listeners:?}");
            self.work(listeners[0], payload.clone())
        }

        pub async fn done(&self, payload: &Value) {
            match self.bring(payload).await {
                Ok(()) => {}
                Err(JobError::Retry(e) | JobError::Permanent(e)) => panic!("{payload}: {e:#}"),
            }
        }
    }

    pub struct World {
        pub t: TestDb,
        pub conn: PgConnection,
        pub courier: Courier,
        pub chi: UserId,
        pub story: StoryId,
    }

    impl World {
        pub async fn new() -> Self {
            let t = TestDb::new().await;
            let mut conn = beside(&t).await;
            let chi = person(&mut conn, "chi", Some("Chi")).await;
            let story = story(&mut conn, chi).await;
            let registry = Registry::build(&modules()).expect("the parts fit together");
            let courier = Courier {
                db: t.db.clone(),
                clock: Arc::new(FixedClock::new(Timestamp::from_offset(NOW))),
                registry: Arc::new(registry),
            };
            Self {
                t,
                conn,
                courier,
                chi,
                story,
            }
        }

        /// Followers, comments, ratings, sum and square sum of a story.
        pub async fn counters(&mut self, story: StoryId) -> String {
            let sql = format!(
                "select concat_ws(' ', follower_count, comment_count, rating_count, rating_sum,
                     rating_sq_sum)
                 from catalog.story_counters where story_id = '{story}'"
            );
            let found = texts(&mut self.conn, &sql).await;
            found.first().map_or("0 0 0 0 0", String::as_str).to_owned()
        }

        /// The days on which something new came: `day follows comments ratings`.
        pub async fn days(&mut self, story: StoryId) -> Vec<String> {
            let sql = format!(
                "select concat_ws(' ', day, new_follows, new_comments, new_ratings)
                 from stats.story_stats_daily
                 where story_id = '{story}'
                   and (new_follows, new_comments, new_ratings) <> (0, 0, 0)
                 order by day"
            );
            texts(&mut self.conn, &sql).await
        }

        /// From now on nobody can write into this table.
        pub async fn break_table(&mut self, table: &str) {
            let sql = format!(
                "create or replace function public.acc_fail() returns trigger language plpgsql
                     as $$ begin raise exception 'the test breaks this'; end $$;
                 create trigger acc_fail before insert or update on {table}
                     for each row execute function public.acc_fail()"
            );
            run(&mut self.conn, &sql).await;
        }

        pub async fn repair_table(&mut self, table: &str) {
            let sql = format!("drop trigger acc_fail on {table}");
            run(&mut self.conn, &sql).await;
        }
    }

    fn sent<E: Event>(at: OffsetDateTime, event: &E) -> Value {
        json!({
            "event": E::KIND,
            "eventId": Uuid::now_v7(),
            "occurredAt": Timestamp::from_offset(at),
            "data": serde_json::to_value(event).expect("JSON"),
        })
    }

    pub fn story_follow(
        at: OffsetDateTime,
        story: StoryId,
        user_id: UserId,
        followed: bool,
        first: bool,
    ) -> Value {
        let event = FollowedV1 {
            target_type: FollowTarget::Story,
            target_id: story.as_uuid(),
            user_id,
            followed,
            first,
        };
        sent(at, &event)
    }

    pub fn author_follow(
        at: OffsetDateTime,
        author: UserId,
        user_id: UserId,
        followed: bool,
    ) -> Value {
        let event = FollowedV1 {
            target_type: FollowTarget::Author,
            target_id: author.as_uuid(),
            user_id,
            followed,
            first: false,
        };
        sent(at, &event)
    }

    pub fn rating(
        at: OffsetDateTime,
        story_id: StoryId,
        user_id: UserId,
        (old, new): (Option<u8>, Option<u8>),
        first: bool,
    ) -> Value {
        let event = RatingChangedV1 {
            story_id,
            user_id,
            old,
            new,
            first,
        };
        sent(at, &event)
    }

    pub fn comment(at: OffsetDateTime, story_id: StoryId, id: CommentId, first: bool) -> Value {
        let event = CommentCreatedV1 {
            comment_id: id,
            story_id,
            chapter_id: None,
            paragraph_id: None,
            parent_id: None,
            author_id: UserId::new(),
            is_author_reply: false,
            first,
        };
        sent(at, &event)
    }

    pub fn shown(at: OffsetDateTime, story_id: StoryId, id: CommentId, visible: bool) -> Value {
        let event = CommentVisibilityV1 {
            comment_id: id,
            story_id,
            chapter_id: None,
            paragraph_id: None,
            visible,
        };
        sent(at, &event)
    }
}

mod votes {
    use std::collections::{BTreeMap, HashMap, HashSet};

    use kernel::{CommentId, StoryId, Timestamp, UserId, vietnam_day};
    use platform::jobs::JobError;
    use serde_json::{Value, json};
    use time::OffsetDateTime;
    use time::macros::datetime;

    use crate::support::{
        Ear, NOW, Random, beside, close, in_time, log_sum, number, person, run, story, texts,
        until_blocked,
    };
    use crate::world::{World, author_follow, comment, rating, shown, story_follow};

    /// Hours since the epoch of the hot sums, 2026-01-01.
    fn hours(at: OffsetDateTime) -> f64 {
        (at - datetime!(2026-01-01 00:00 UTC)).as_seconds_f64() / 3600.0
    }

    async fn hot(w: &mut World, story: StoryId) -> [f64; 3] {
        let found: Option<(f64, f64, f64)> = sqlx::query_as(
            "select hot_l_follows, hot_l_comments, hot_l_ratings
             from catalog.story_counters where story_id = $1",
        )
        .bind(story.as_uuid())
        .fetch_optional(&mut w.conn)
        .await
        .expect("the hot sums");
        found.map_or([f64::NEG_INFINITY; 3], |sums| [sums.0, sums.1, sums.2])
    }

    /// What is true in the end, kept by a plain program.
    #[derive(Default)]
    struct Facts {
        follows: HashMap<(usize, usize), bool>,
        fans: HashMap<(usize, usize), bool>,
        ratings: HashMap<(usize, usize), Option<u8>>,
        comments: Vec<(usize, CommentId, bool)>,
        commented: HashSet<(usize, usize)>,
        /// Hot votes of a story: follows, comments, ratings.
        votes: HashMap<usize, [Vec<(f64, f64)>; 3]>,
        days: HashMap<usize, BTreeMap<time::Date, [u32; 3]>>,
    }

    impl Facts {
        fn new_today(&mut self, story: usize, kind: usize, at: OffsetDateTime) {
            let day = vietnam_day(Timestamp::from_offset(at));
            let days = self.days.entry(story).or_default();
            days.entry(day).or_default()[kind] += 1;
        }

        fn vote(&mut self, story: usize, kind: usize, at: OffsetDateTime) {
            let votes = self.votes.entry(story).or_default();
            votes[kind].push((hours(at), 1.0));
        }

        /// The next random step, and the event that `community` sends for it.
        fn step(
            &mut self,
            random: &mut Random,
            stories: &[StoryId],
            authors: &[UserId],
            readers: &[UserId],
        ) -> Value {
            let place = random.below(stories.len());
            let who = random.below(readers.len());
            let (story, reader) = (stories[place], readers[who]);
            let back = i64::try_from(random.below(3 * 86_400)).unwrap();
            let at = NOW - time::Duration::seconds(back);
            match random.below(5) {
                0 => {
                    let first = !self.follows.contains_key(&(place, who));
                    let on = self.follows.entry((place, who)).or_insert(false);
                    *on = !*on;
                    let on = *on;
                    if first {
                        self.vote(place, 0, at);
                        self.new_today(place, 0, at);
                    }
                    story_follow(at, story, reader, on, first)
                }
                1 => {
                    let author = place % authors.len();
                    let on = self.fans.entry((author, who)).or_insert(false);
                    *on = !*on;
                    author_follow(at, authors[author], reader, *on)
                }
                2 => {
                    let first = !self.ratings.contains_key(&(place, who));
                    let now = self.ratings.entry((place, who)).or_insert(None);
                    let old = *now;
                    let score = u8::try_from(random.below(6)).unwrap();
                    let new = (score > 0).then_some(score);
                    // Every event of a rating is a change, and the first one gives a score.
                    *now = if new == old || (first && new.is_none()) {
                        Some(if old == Some(5) { 1 } else { 5 })
                    } else {
                        new
                    };
                    let new = *now;
                    if first {
                        self.vote(place, 2, at);
                        self.new_today(place, 2, at);
                    }
                    rating(at, story, reader, (old, new), first)
                }
                3 if !self.comments.is_empty() => {
                    let one = random.below(self.comments.len());
                    let (place, id, visible) = &mut self.comments[one];
                    *visible = !*visible;
                    shown(at, stories[*place], *id, *visible)
                }
                _ => {
                    let id = CommentId::new();
                    self.comments.push((place, id, true));
                    let first = self.commented.insert((place, who));
                    self.new_today(place, 1, at);
                    if first {
                        self.vote(place, 1, at);
                    }
                    comment(at, story, id, first)
                }
            }
        }

        fn counters(&self, story: usize) -> String {
            let mut follows = 0;
            for ((place, _), on) in &self.follows {
                follows += i32::from(*place == story && *on);
            }
            let mut comments = 0;
            for (place, _, visible) in &self.comments {
                comments += i32::from(*place == story && *visible);
            }
            let scores: Vec<u32> = self
                .ratings
                .iter()
                .filter(|((s, _), _)| *s == story)
                .filter_map(|(_, score)| score.map(u32::from))
                .collect();
            format!(
                "{follows} {comments} {} {} {}",
                scores.len(),
                scores.iter().sum::<u32>(),
                scores.iter().map(|r| r * r).sum::<u32>()
            )
        }
    }

    #[tokio::test]
    async fn repeats_and_order() {
        let mut w = World::new().await;
        let dung = person(&mut w.conn, "dung", Some("Dung")).await;
        let authors = [w.chi, dung];
        let mut stories = vec![w.story];
        for _ in 0..3 {
            stories.push(story(&mut w.conn, dung).await);
        }
        let readers: Vec<UserId> = (0..8).map(|_| UserId::new()).collect();
        let mut random = Random::new();
        let mut facts = Facts::default();
        let events: Vec<Value> = (0..300)
            .map(|_| facts.step(&mut random, &stories, &authors, &readers))
            .collect();
        let mut deliveries: Vec<Value> = (0..3).flat_map(|_| events.clone()).collect();
        random.shuffle(&mut deliveries);

        let ear = Ear::listen();
        let mut workers = Vec::new();
        for part in deliveries.chunks(180) {
            let (courier, part) = (w.courier.clone(), part.to_vec());
            workers.push(tokio::spawn(async move {
                for payload in part {
                    courier.done(&payload).await;
                }
            }));
        }
        assert_eq!(workers.len(), 5);
        for worker in workers {
            let limit = std::time::Duration::from_secs(120);
            tokio::time::timeout(limit, worker)
                .await
                .expect("900 deliveries end")
                .expect("no delivery fails");
        }
        assert!(ear.taken().is_empty(), "an order of events is no error");

        for (place, id) in stories.iter().enumerate() {
            let wanted = facts.counters(place);
            assert_eq!(w.counters(*id).await, wanted, "story {place}");
            let votes = facts.votes.entry(place).or_default().clone();
            let seen = hot(&mut w, *id).await;
            for (kind, votes) in votes.iter().enumerate() {
                let wanted = log_sum(votes);
                let sum = seen[kind];
                assert!(close(sum, wanted), "hot sum {kind}: {sum} is not {wanted}");
            }
            let days: Vec<String> = facts
                .days
                .entry(place)
                .or_default()
                .iter()
                .map(|(day, [follows, comments, ratings])| {
                    format!("{day} {follows} {comments} {ratings}")
                })
                .collect();
            assert_eq!(w.days(*id).await, days, "story {place}");
        }
        for (i, author) in authors.iter().enumerate() {
            let sql = format!(
                "select follower_count::bigint from catalog.author_profiles
                 where user_id = '{author}'"
            );
            let fans = facts.fans.iter().filter(|((a, _), on)| *a == i && **on);
            let fans = i64::try_from(fans.count()).unwrap();
            assert_eq!(number(&mut w.conn, &sql).await, fans, "author {i}");
        }
    }

    /// The worker may bring the end of something before its start.
    #[tokio::test]
    async fn end_before_start() {
        let mut w = World::new().await;
        let (chi, id, binh) = (w.chi, w.story, UserId::new());
        let text = CommentId::new();
        let events = [
            shown(NOW, id, text, false),
            rating(NOW, id, binh, (Some(5), None), false),
            rating(NOW, id, binh, (Some(3), Some(5)), false),
            story_follow(NOW, id, binh, false, false),
            author_follow(NOW, chi, binh, false),
            comment(NOW, id, text, true),
            rating(NOW, id, binh, (None, Some(3)), true),
            story_follow(NOW, id, binh, true, true),
            author_follow(NOW, chi, binh, true),
        ];
        let low = "select count(*) from catalog.story_counters
                   where least(follower_count, comment_count, rating_count, rating_sum,
                       rating_sq_sum) < 0";
        let fans = "select sum(follower_count) from catalog.author_profiles";
        let ear = Ear::listen();
        for event in &events {
            w.courier.done(event).await;
            assert_eq!(number(&mut w.conn, low).await, 0, "below 0 after {event}");
            assert_eq!(number(&mut w.conn, fans).await, 0, "after {event}");
        }
        assert_eq!(w.counters(id).await, "0 0 0 0 0");
        assert!(ear.taken().is_empty(), "this is no error");
        // What comes later counts as always.
        w.courier.done(&author_follow(NOW, chi, binh, true)).await;
        w.courier
            .done(&story_follow(NOW, id, binh, true, false))
            .await;
        assert_eq!(w.counters(id).await, "1 0 0 0 0");
        assert_eq!(number(&mut w.conn, fans).await, 1);
    }

    #[tokio::test]
    async fn day_of_the_event() {
        let mut w = World::new().await;
        let (id, binh, mai) = (w.story, UserId::new(), UserId::new());
        // Handled on the 15th, two days later.
        let before = datetime!(2027-01-13 16:59:59 UTC);
        let after = datetime!(2027-01-13 17:00:00 UTC);
        for (at, who) in [(before, binh), (after, mai)] {
            let text = CommentId::new();
            for event in [
                story_follow(at, id, who, true, true),
                rating(at, id, who, (None, Some(4)), true),
                comment(at, id, text, true),
                comment(at, id, CommentId::new(), false),
                // Nothing new: these change counters, and no day.
                story_follow(at, id, who, false, false),
                story_follow(at, id, who, true, false),
                rating(at, id, who, (Some(4), Some(5)), false),
                rating(at, id, who, (Some(5), None), false),
                rating(at, id, who, (None, Some(2)), false),
                shown(at, id, text, false),
                shown(at, id, text, true),
                author_follow(at, w.chi, who, true),
            ] {
                w.courier.done(&event).await;
            }
        }
        assert_eq!(w.days(id).await, ["2027-01-13 1 2 1", "2027-01-14 1 2 1"]);
        assert_eq!(w.counters(id).await, "2 4 2 4 8");
        let wanted = log_sum(&[(hours(before), 1.0), (hours(after), 1.0)]);
        for sum in hot(&mut w, id).await {
            assert!(close(sum, wanted), "{sum} is not {wanted}");
        }
    }

    /// One event twice at the same moment, and two events of one story.
    #[tokio::test]
    async fn at_once() {
        let mut w = World::new().await;
        let (id, chi) = (w.story, w.chi);
        let (mut holder, mut watcher) = (beside(&w.t).await, beside(&w.t).await);
        let follow = || story_follow(NOW, id, UserId::new(), true, true);
        let fan = || author_follow(NOW, chi, UserId::new(), true);
        w.courier.done(&follow()).await;
        w.courier.done(&fan()).await;
        let (one, other) = (follow(), fan());
        for pair in [
            [one.clone(), one],
            [other.clone(), other],
            [follow(), follow()],
            [fan(), fan()],
        ] {
            let sql = "begin; select 1 from catalog.story_counters for update;
                       select 1 from catalog.author_profiles for no key update";
            run(&mut holder, sql).await;
            let works = pair.map(|event| {
                let courier = w.courier.clone();
                tokio::spawn(async move { courier.done(&event).await })
            });
            until_blocked(&mut watcher, 2).await;
            run(&mut holder, "commit").await;
            for work in works {
                in_time("a delivery", work).await.expect("it ends");
            }
        }
        assert_eq!(w.counters(id).await, "4 0 0 0 0");
        let fans = "select follower_count::bigint from catalog.author_profiles";
        assert_eq!(number(&mut w.conn, fans).await, 4);
        assert_eq!(w.days(id).await, ["2027-01-15 4 0 0"]);
    }

    /// A handler that fails leaves nothing, so the next try counts.
    #[tokio::test]
    async fn all_or_nothing() {
        let mut w = World::new().await;
        let (chi, id, binh) = (w.chi, w.story, UserId::new());
        let handled = "select count(*) from platform.handled_events";
        let fans = "select follower_count::bigint from catalog.author_profiles";
        for (table, event) in [
            (
                "catalog.story_counters",
                story_follow(NOW, id, binh, true, true),
            ),
            (
                "stats.story_stats_daily",
                rating(NOW, id, binh, (None, Some(4)), true),
            ),
            (
                "catalog.author_profiles",
                author_follow(NOW, chi, binh, true),
            ),
        ] {
            let before = (w.counters(id).await, w.days(id).await);
            let known = number(&mut w.conn, handled).await;
            w.break_table(table).await;
            let failed = w.courier.bring(&event).await;
            assert!(matches!(failed, Err(JobError::Retry(_))), "{table}");
            assert_eq!(number(&mut w.conn, handled).await, known, "{table}");
            assert_eq!((w.counters(id).await, w.days(id).await), before, "{table}");
            assert_eq!(number(&mut w.conn, fans).await, 0, "{table}");
            w.repair_table(table).await;
            w.courier.done(&event).await;
            w.courier.done(&event).await;
        }
        assert_eq!(w.counters(id).await, "1 0 1 4 16");
        assert_eq!(w.days(id).await, ["2027-01-15 1 0 1"]);
        assert_eq!(number(&mut w.conn, fans).await, 1);
    }

    #[tokio::test]
    async fn hidden_or_gone() {
        let mut w = World::new().await;
        let (chi, hidden, binh) = (w.chi, w.story, UserId::new());
        let deleted = story(&mut w.conn, chi).await;
        let sql = format!(
            "update catalog.stories set review_state = 'hidden' where id = '{hidden}';
             update catalog.stories set deleted_at = now() where id = '{deleted}'"
        );
        run(&mut w.conn, &sql).await;
        for id in [hidden, deleted] {
            w.courier
                .done(&story_follow(NOW, id, binh, true, true))
                .await;
            assert_eq!(w.counters(id).await, "1 0 0 0 0", "it counts on");
        }
        // Nothing to count for, and no reason to try for a day.
        let unknown = StoryId::new();
        w.courier
            .done(&story_follow(NOW, unknown, binh, true, true))
            .await;
        w.courier
            .done(&author_follow(NOW, UserId::new(), binh, true))
            .await;
        let rows = "select count(*) from catalog.story_counters";
        assert_eq!(number(&mut w.conn, rows).await, 2);
    }

    #[tokio::test]
    async fn unreadable_is_not_tried_again() {
        let mut w = World::new().await;
        let good = [
            story_follow(NOW, w.story, UserId::new(), true, true),
            rating(NOW, w.story, UserId::new(), (None, Some(4)), true),
            comment(NOW, w.story, CommentId::new(), true),
            shown(NOW, w.story, CommentId::new(), true),
        ];
        for event in good {
            for field in ["data", "eventId", "occurredAt"] {
                let mut bad = event.clone();
                bad[field] = json!({"nothing": 1});
                let failed = w.courier.bring(&bad).await;
                let permanent = matches!(failed, Err(JobError::Permanent(_)));
                assert!(permanent, "{field} of {event}");
            }
            w.courier.done(&event).await;
        }
        let handled = "select count(*) from platform.handled_events";
        assert_eq!(number(&mut w.conn, handled).await, 4);
        assert_eq!(w.counters(w.story).await, "1 2 1 4 16");
    }

    /// The sums behind the counters, which may be below 0 for a while.
    #[tokio::test]
    async fn sums_of_migration_0027() {
        let mut w = World::new().await;
        let sql = "select column_name || ' ' || data_type from information_schema.columns
                   where table_schema = 'stats' and table_name = 'vote_sums'
                     and is_nullable = 'NO' order by 1";
        let wanted = [
            "comments bigint",
            "followers bigint",
            "rating_count bigint",
            "rating_sq_sum bigint",
            "rating_sum bigint",
            "target_id uuid",
            "target_type text",
        ];
        assert_eq!(texts(&mut w.conn, sql).await, wanted);
        let insert = |kind: &str| {
            format!(
                "insert into stats.vote_sums (target_type, target_id, followers)
                 values ('{kind}', '{}', -1)",
                w.story
            )
        };
        let (story, author, other) = (insert("story"), insert("author"), insert("comment"));
        run(&mut w.conn, &story).await;
        run(&mut w.conn, &author).await;
        for (sql, code) in [(story, "23505"), (other, "23514")] {
            let failed = sqlx::raw_sql(&sql).execute(&mut w.conn).await;
            let error = failed.expect_err("it must be refused");
            let seen = error.as_database_error().and_then(|e| e.code());
            assert_eq!(seen.as_deref(), Some(code), "{sql}: {error}");
        }
    }
}

mod check {
    use std::time::Duration;

    use kernel::{StoryId, UserId};
    use serde_json::json;
    use tracing::Level;
    use uuid::Uuid;

    use crate::support::{DEADLINE, Ear, NOW, Random, beside, number, run, story_with_id, texts};
    use crate::world::{CHECK, World};

    /// An id that is looked at on the day with this number.
    fn id_of_day(random: &mut Random, day: i64) -> Uuid {
        let id = Uuid::from_u64_pair(random.next(), random.next() >> 8).as_u128();
        let wanted = u128::try_from(day.rem_euclid(100)).unwrap();
        Uuid::from_u128(id - id % 100 + wanted)
    }

    async fn check(w: &World) {
        let work = w.courier.work(CHECK, json!({}));
        let ended = tokio::time::timeout(DEADLINE, work).await;
        assert!(ended.expect("the check ends").is_ok(), "the check failed");
    }

    async fn stored(w: &mut World) -> Vec<String> {
        let sql = "select c::text from catalog.story_counters c order by 1";
        texts(&mut w.conn, sql).await
    }

    #[tokio::test]
    async fn logs_and_repairs_nothing() {
        let mut w = World::new().await;
        let mut random = Random::new();
        // 2027-01-15 in Vietnam.
        let today = i64::from(NOW.date().to_julian_day());
        let mut ids: Vec<StoryId> = Vec::new();
        for day in [today, today, today, today, today + 1, today - 1] {
            let id = id_of_day(&mut random, day);
            ids.push(story_with_id(&mut w.conn, w.chi, id).await);
        }
        let [right, wrong, empty, hidden, tomorrow, yesterday] = ids[..] else {
            panic!("six stories");
        };
        for id in [right, wrong] {
            let (one, two) = (UserId::new(), UserId::new());
            let sql = format!(
                "insert into community.story_follows (user_id, story_id) values ('{one}', '{id}');
                 insert into community.ratings (story_id, user_id, score)
                     values ('{id}', '{one}', 3), ('{id}', '{two}', 5);
                 insert into community.comments (id, story_id, body) values
                     (gen_random_uuid(), '{id}', 'a')"
            );
            run(&mut w.conn, &sql).await;
        }
        let sql = format!(
            "insert into catalog.story_counters (story_id, follower_count, comment_count,
                 rating_count, rating_sum, rating_sq_sum) values
                 ('{right}', 1, 1, 2, 8, 34), ('{wrong}', 2, 0, 3, 9, 34),
                 ('{hidden}', 7, 0, 0, 0, 0), ('{tomorrow}', 7, 0, 0, 0, 0),
                 ('{yesterday}', 7, 0, 0, 0, 0);
             update catalog.stories set review_state = 'hidden' where id = '{hidden}';
             insert into community.story_follows (user_id, story_id)
                 values (gen_random_uuid(), '{empty}')"
        );
        run(&mut w.conn, &sql).await;
        let before = stored(&mut w).await;

        let ear = Ear::listen();
        check(&w).await;
        let lines = ear.taken();
        let mut seen: Vec<String> = lines
            .iter()
            .map(|line| {
                assert_eq!(line.level, Level::WARN, "{line:?}");
                let field = |name: &str| line.fields.get(name).cloned().unwrap_or_default();
                format!(
                    "{} {} {} {}",
                    field("story"),
                    field("counter"),
                    field("stored"),
                    field("counted")
                )
            })
            .collect();
        seen.sort();
        let mut wanted = vec![
            format!("{wrong} follower_count 2 1"),
            format!("{wrong} comment_count 0 1"),
            format!("{wrong} rating_count 3 2"),
            format!("{wrong} rating_sum 9 8"),
            format!("{empty} follower_count 0 1"),
        ];
        wanted.sort();
        assert_eq!(seen, wanted);
        assert_eq!(stored(&mut w).await, before, "it repairs nothing");

        // The next day another hundredth has its turn. The day ends at 17:00 UTC.
        w.courier.clock.advance(Duration::from_secs(7 * 3600 - 1));
        check(&w).await;
        assert_eq!(ear.taken().len(), 5, "still the same day");
        w.courier.clock.advance(Duration::from_secs(1));
        check(&w).await;
        let seen = ear.named(Level::WARN, "story");
        assert_eq!(seen, [format!("{tomorrow} follower_count")]);
    }

    /// The check waits for nobody and holds nobody up.
    #[tokio::test]
    async fn beside_running_writes() {
        let mut w = World::new().await;
        let mut holder = beside(&w.t).await;
        let today = i64::from(NOW.date().to_julian_day());
        let id = id_of_day(&mut Random::new(), today);
        story_with_id(&mut w.conn, w.chi, id).await;
        let sql = format!("insert into catalog.story_counters (story_id) values ('{id}')");
        run(&mut holder, &sql).await;
        let sql = "begin; update catalog.story_counters set follower_count = 1;
                   lock table community.ratings, community.story_follows, community.comments
                       in share row exclusive mode";
        run(&mut holder, sql).await;
        check(&w).await;
        run(&mut holder, "rollback").await;
        let rows = "select count(*) from catalog.story_counters where follower_count = 0";
        assert_eq!(number(&mut holder, rows).await, 1);
    }

    #[tokio::test]
    async fn runs_every_night() {
        let w = World::new().await;
        let all = w.courier.registry.schedules();
        let own: Vec<_> = all.iter().filter(|plan| plan.kind == CHECK).collect();
        assert_eq!(own.len(), 1);
        // 03:30 in Vietnam.
        assert_eq!((own[0].cron_utc, own[0].every), (Some("30 20 * * *"), None));
    }
}

mod chain {
    use std::collections::HashMap;
    use std::sync::Arc;

    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, header};
    use kernel::{Actor, Capability, RequestId, UserId};
    use platform::{AppState, Config, Ports};
    use serde_json::Value;
    use tower::ServiceExt;

    use crate::support::{Random, in_time, person, story, texts};
    use crate::world::{World, modules};

    fn app(w: &World) -> Router {
        let settings = HashMap::from([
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
        ]);
        let state = AppState {
            db: w.t.db.clone(),
            ports: Arc::new(Ports::default()),
            config: Arc::new(Config::from_map(&settings).expect("valid test config")),
            clock: w.courier.clock.clone(),
            registry: w.courier.registry.clone(),
        };
        let routes = modules()
            .iter()
            .filter(|module| module.name == "community")
            .fold(Router::new(), |router, module| (module.routes)(router));
        Router::new()
            .nest("/api/v1", routes)
            .layer(axum::Extension(RequestId("acc-cm-02".to_owned())))
            .with_state(state)
    }

    fn request(who: UserId, method: &str, path: &str, body: &str) -> Request<Body> {
        let actor = Actor::User {
            id: who,
            roles: Vec::new(),
            capabilities: [Capability::RatingCreate].into_iter().collect(),
            verified: true,
            mfa_at: None,
            is_owner: false,
        };
        Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"))
            .header(header::CONTENT_TYPE, "application/json")
            .extension(actor)
            .body(Body::from(body.to_owned()))
            .expect("a request")
    }

    /// The jobs that wait, taken out of the queue.
    async fn take_jobs(w: &mut World) -> Vec<Value> {
        let sql = "with gone as (delete from platform.jobs
                       where payload->>'event' like 'community.%' returning payload)
                   select payload::text from gone";
        texts(&mut w.conn, sql)
            .await
            .iter()
            .map(|text| serde_json::from_str(text).expect("JSON"))
            .collect()
    }

    /// Readers click, four at a time; jobs are done late, twice and in any order; one reader
    /// leaves. In the end every number is what a full count gives.
    #[tokio::test]
    async fn clicks_to_counters() {
        let mut w = World::new().await;
        let dung = person(&mut w.conn, "dung", Some("Dung")).await;
        let authors = [w.chi, dung];
        let stories = [
            w.story,
            story(&mut w.conn, dung).await,
            story(&mut w.conn, dung).await,
        ];
        let mut readers = Vec::new();
        for i in 0..4 {
            readers.push(person(&mut w.conn, &format!("reader{i}"), None).await);
        }
        let app = app(&w);
        let mut random = Random::new();
        let mut waiting: Vec<Value> = Vec::new();
        for round in 0..100 {
            let mut works = Vec::new();
            for _ in 0..4 {
                let who = readers[random.below(readers.len())];
                let method = ["PUT", "PUT", "DELETE"][random.below(3)];
                let id = stories[random.below(3)];
                let (path, body) = match random.below(3) {
                    0 => {
                        let score = 1 + random.below(5);
                        let body = format!("{{\"score\":{score}}}");
                        (format!("/stories/{id}/rating"), body)
                    }
                    1 => (format!("/stories/{id}/follow"), String::new()),
                    _ => {
                        let author = authors[random.below(2)];
                        (format!("/authors/{author}/follow"), String::new())
                    }
                };
                let answer = app.clone().oneshot(request(who, method, &path, &body));
                works.push(tokio::spawn(answer));
            }
            for work in works {
                let answer = in_time("a click", work).await.expect("it ends");
                assert_eq!(answer.expect("an answer").status().as_u16(), 204);
            }
            if round == 60 {
                let gone = readers.pop().expect("a reader");
                community::api::testing::forget_user(
                    &mut w.conn,
                    &w.courier.registry,
                    w.courier.clock.as_ref(),
                    gone,
                )
                .await
                .expect("the reader is forgotten");
            }
            waiting.extend(take_jobs(&mut w).await);
            random.shuffle(&mut waiting);
            for _ in 0..random.below(8) {
                // Once now, and again at some later time.
                if let Some(job) = waiting.last() {
                    w.courier.done(job).await;
                    random.shuffle(&mut waiting);
                }
            }
        }
        random.shuffle(&mut waiting);
        assert!(waiting.len() > 50, "only {} events", waiting.len());
        for job in waiting.iter().chain(waiting.iter().rev()) {
            w.courier.done(job).await;
        }

        let counted = "select concat_ws(' ', s.id,
                 (select count(*) from community.story_follows f where f.story_id = s.id),
                 (select count(*) from community.ratings r where r.story_id = s.id),
                 (select coalesce(sum(score), 0) from community.ratings r
                   where r.story_id = s.id),
                 (select coalesce(sum(score * score), 0) from community.ratings r
                   where r.story_id = s.id))
             from catalog.stories s order by s.id";
        let stored = "select concat_ws(' ', s.id, coalesce(follower_count, 0),
                 coalesce(rating_count, 0), coalesce(rating_sum, 0), coalesce(rating_sq_sum, 0))
             from catalog.stories s left join catalog.story_counters k on k.story_id = s.id
             order by s.id";
        let wanted = texts(&mut w.conn, counted).await;
        assert_eq!(texts(&mut w.conn, stored).await, wanted);
        let counted = "select a.user_id || ' ' || (select count(*) from community.author_follows f
                 where f.author_id = a.user_id) from catalog.author_profiles a order by 1";
        let stored = "select user_id || ' ' || follower_count
             from catalog.author_profiles order by 1";
        let wanted = texts(&mut w.conn, counted).await;
        assert_eq!(texts(&mut w.conn, stored).await, wanted);
    }
}

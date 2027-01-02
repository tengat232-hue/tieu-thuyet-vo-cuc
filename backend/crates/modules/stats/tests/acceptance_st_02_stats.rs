//! Acceptance tests of ST-02 in `stats`: readers online, their samples, and the statistics
//! of the Studio.
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this file.
#![allow(clippy::pedantic)]

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderMap, Request};
use axum::{Extension, Router};
use http_body_util::BodyExt;
use kernel::{Actor, Capability, Clock, RequestId, UserId};
use platform::http::ClientIp;
use platform::testing::TestDb;
use platform::{AppState, Config, Ports, Registry};
use serde_json::Value;
use tower::ServiceExt;

#[path = "support/st02_support.rs"]
mod support;

const ORIGIN: &str = "https://truyen.example";

fn state(t: &TestDb, clock: Arc<dyn Clock>) -> AppState {
    let settings = [
        ("VOCUC_DATABASE_URL", "postgres://app@127.0.0.1:1/vocuc"),
        ("VOCUC_PUBLIC_ORIGIN", ORIGIN),
    ];
    let settings: HashMap<_, _> = settings
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .into();
    AppState {
        db: t.db.clone(),
        ports: Arc::new(Ports::default()),
        config: Arc::new(Config::from_map(&settings).expect("valid test config")),
        clock,
        registry: Arc::new(Registry::build(&[]).expect("an empty registry")),
    }
}

fn app(state: AppState) -> Router {
    let mut router = Router::new();
    for part in stats::api::PARTS {
        router = (part.routes)(router);
    }
    router
        .layer(Extension(RequestId("st02".to_owned())))
        .with_state(state)
}

fn person(id: UserId, capabilities: &[Capability], verified: bool) -> Actor {
    Actor::User {
        id,
        roles: Vec::new(),
        capabilities: capabilities.iter().copied().collect(),
        verified,
        mfa_at: None,
        is_owner: false,
    }
}

/// One request: the status, the headers and the body as text.
async fn send(app: &Router, request: Request<Body>) -> (u16, HeaderMap, String) {
    let response = app.clone().oneshot(request).await.expect("an answer");
    let (head, body) = response.into_parts();
    let bytes = body.collect().await.expect("a body").to_bytes();
    let text = String::from_utf8(bytes.to_vec()).expect("text");
    (head.status.as_u16(), head.headers, text)
}

mod presence {
    use std::collections::{BTreeMap, HashMap};
    use std::fmt::{Debug, Write as _};
    use std::sync::{Mutex, PoisonError};
    use std::time::{Duration, Instant};

    use axum::http::header;
    use kernel::{SystemClock, Timestamp};
    use platform::ModuleDef;
    use stats::api::{MAX_READERS, Presence, ViewerKey, readers_online};
    use tokio_util::sync::CancellationToken;
    use tracing::field::{Field, Visit};

    use super::support::{DEADLINE, NOW, Random, beside, number, sec, sql, ts};
    use super::*;

    fn reader(number: u64) -> ViewerKey {
        let mut key = [0; 16];
        key[..8].copy_from_slice(&number.to_le_bytes());
        ViewerKey(key)
    }

    /// `NOW` is a full minute; this many milliseconds later.
    fn ms(milliseconds: i64) -> Timestamp {
        ts(NOW + time::Duration::milliseconds(milliseconds))
    }

    /// The minute of each reader's last sign, counted in the plain way.
    #[derive(Default)]
    struct Naive(HashMap<u64, i64>);

    impl Naive {
        fn online(&self, at: i64) -> u32 {
            let first = at.div_euclid(60_000) - 5;
            let here = self.0.values().filter(|minute| **minute >= first);
            u32::try_from(here.count()).unwrap()
        }
    }

    #[test]
    fn matches_naive_set() {
        let mut random = Random::new();
        let (presence, mut naive) = (Presence::new(), Naive::default());
        assert_eq!(presence.online(ms(0)), 0);
        // 100,000 signs of 5,000 readers in about 20 minutes.
        let mut at = 0;
        for number in 0..100_000 {
            let minute = at / 60_000;
            at += i64::try_from(random.below(25)).unwrap();
            if at / 60_000 > minute {
                // To the millisecond at the change of the minute.
                for moment in [(minute + 1) * 60_000 - 1, (minute + 1) * 60_000] {
                    assert_eq!(presence.online(ms(moment)), naive.online(moment));
                }
            }
            // Fewer and fewer readers, so that some of them leave on the way.
            let id = random.below(5_000 - number / 25);
            presence.sign(reader(id), ms(at));
            naive.0.insert(id, at / 60_000);
            if number % 997 == 0 {
                assert_eq!(presence.online(ms(at)), naive.online(at), "sign {number}");
            }
        }
        assert!(naive.online(at) < 5_000 && naive.online(at) > 0);
        // Then nobody gives a sign any more.
        let end = at;
        while at <= end + 7 * 60_000 {
            assert_eq!(presence.online(ms(at)), naive.online(at), "silence");
            at += 1_000;
        }
        assert_eq!(presence.online(ms(at)), 0);
        assert_eq!(presence.len(), 0, "nobody is kept who is not online");
    }

    #[test]
    fn expires() {
        // (signs, the last millisecond online): gone 5 to 6 minutes after the last sign.
        let cases: [(&[i64], i64); 6] = [
            (&[0], 359_999),
            (&[59_999], 359_999),
            (&[60_000], 419_999),
            // Any sign counts from then on, also one in the same minute.
            (&[0, 30_000, 180_000], 539_999),
            // Requests overtake each other: an older sign takes nothing away.
            (&[180_000, 60_000], 539_999),
            (&[180_000, 0, 180_000], 539_999),
        ];
        for (signs, last) in cases {
            let presence = Presence::new();
            for at in signs {
                presence.sign(reader(1), ms(*at));
            }
            assert_eq!(presence.online(ms(last)), 1, "{signs:?}");
            assert_eq!(presence.online(ms(last + 1)), 0, "{signs:?}");
            assert_eq!(presence.len(), 0, "{signs:?}");
            // Who comes back is there again.
            presence.sign(reader(1), ms(last + 2));
            assert_eq!(presence.online(ms(last + 2)), 1, "{signs:?}");
        }
        // A sign that comes when its time is over already.
        let presence = Presence::new();
        presence.sign(reader(1), ms(600_000));
        presence.sign(reader(2), ms(299_999));
        assert_eq!(presence.online(ms(600_000)), 1);
        presence.sign(reader(3), ms(300_000));
        assert_eq!(presence.online(ms(600_000)), 2);
    }

    #[test]
    fn memory_bounded() {
        assert_eq!(MAX_READERS, 100_000);
        let started = Instant::now();
        let limit = MAX_READERS as u64;
        let presence = Presence::new();
        for id in 0..limit - 1 {
            presence.sign(reader(id), ms(0));
        }
        assert_eq!(presence.len(), MAX_READERS - 1);
        for id in limit - 1..limit + 50_000 {
            presence.sign(reader(id), ms(1_000));
        }
        assert_eq!(presence.len(), MAX_READERS);
        assert_eq!(presence.online(ms(1_000)), 100_000);
        // Invented ids push nobody out, and who is known stays known.
        for id in [0, limit - 1, limit, limit + 49_999] {
            presence.sign(reader(id), ms(120_000));
        }
        assert_eq!(presence.online(ms(359_999)), 100_000);
        assert_eq!(presence.online(ms(360_000)), 2);
        // The places of those who left are free again, also when nobody asked for the number.
        for id in 0..limit {
            presence.sign(reader(1_000_000 + id), ms(480_000));
        }
        assert_eq!(presence.len(), MAX_READERS);
        assert_eq!(presence.online(ms(839_999)), 100_000);
        let refilled = Presence::new();
        for (round, at) in [0, 360_000, 720_000].into_iter().enumerate() {
            for id in 0..limit + 1_000 {
                refilled.sign(reader(round as u64 * 1_000_000 + id), ms(at));
            }
            assert_eq!(refilled.len(), MAX_READERS, "round {round}");
        }
        // O(1) for a sign: the reference needs less than a second for all of this.
        assert!(started.elapsed() < Duration::from_secs(30));
    }

    #[test]
    fn many_threads() {
        let presence = Presence::new();
        std::thread::scope(|scope| {
            for thread in 0..8 {
                let presence = &presence;
                scope.spawn(move || {
                    for sign in 0..10_000 {
                        presence.sign(reader((sign * 7 + thread) % 1_000), ms(sign as i64 * 30));
                    }
                });
            }
        });
        assert_eq!(presence.online(ms(299_999)), 1_000);
        assert_eq!(presence.len(), 1_000);
    }

    /// Everything that the program logs, as text.
    #[derive(Clone, Default)]
    struct Ear(Arc<Mutex<String>>);

    struct Words<'a>(&'a mut String);

    impl Visit for Words<'_> {
        fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
            write!(self.0, " {}={value:?}", field.name()).expect("text");
        }
    }

    impl Ear {
        fn with<T>(&self, f: impl FnOnce(&mut String) -> T) -> T {
            f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
        }
    }

    impl tracing::Subscriber for Ear {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            self.with(|text| span.record(&mut Words(text)));
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, values: &tracing::span::Record<'_>) {
            self.with(|text| values.record(&mut Words(text)));
        }
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            self.with(|text| event.record(&mut Words(text)));
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    /// The only test that touches the counter of the process: `readers_online`.
    #[tokio::test]
    async fn route_counts_readers_not_requests() {
        struct Ask<'a> {
            what: &'a str,
            ip: &'a str,
            cookie: Option<&'a str>,
            origin: Option<&'a str>,
            body: &'a str,
            user: Option<UserId>,
            /// How many more readers are online afterwards.
            more: u32,
            /// Does the browser get a device?
            device: bool,
        }
        const FIRST: &str = "AAAAAAAAAAAAAAAAAAAAAQ";
        const SECOND: &str = "AAAAAAAAAAAAAAAAAAAAAg";
        let t = TestDb::new().await;
        let app = app(state(&t, Arc::new(SystemClock)));
        let chi = UserId::new();
        let ask = Ask {
            what: "a browser with a device",
            ip: "203.0.113.7",
            cookie: Some(FIRST),
            origin: Some(ORIGIN),
            body: "{}",
            user: None,
            more: 1,
            device: false,
        };
        #[rustfmt::skip]
        let asks = [
            Ask { ..ask },
            Ask { what: "the second tab", more: 0, ..ask },
            Ask { what: "the same device in the same network", ip: "203.0.113.99", more: 0, ..ask },
            Ask { what: "another device", cookie: Some(SECOND), ..ask },
            Ask { what: "no device yet", cookie: None, device: true, ..ask },
            Ask { what: "no device that can be read", cookie: Some("zz"), device: true, ..ask },
            Ask { what: "no origin", origin: None, ip: "198.51.100.1", ..ask },
            Ask { what: "another site", origin: Some("https://evil.example"), cookie: None, more: 0, ..ask },
            Ask { what: "no body", body: "", cookie: None, more: 0, ..ask },
            Ask { what: "no JSON", body: "{", cookie: None, more: 0, ..ask },
            Ask { what: "a list", body: "[]", cookie: None, more: 0, ..ask },
            Ask { what: "an unknown field", body: "{\"chapterId\":1}", cookie: None, more: 0, ..ask },
            Ask { what: "an account", user: Some(chi), cookie: None, ..ask },
            Ask { what: "the account elsewhere", user: Some(chi), cookie: Some(SECOND), ip: "192.0.2.1", more: 0, ..ask },
        ];
        let ear = Ear::default();
        let guard = tracing::subscriber::set_default(ear.clone());
        tracing::info!("the ear hears");
        let mut devices = Vec::new();
        let mut wanted = readers_online();
        assert_eq!(wanted, 0, "after a start nobody is online");
        for ask in &asks {
            let what = ask.what;
            let mut request = Request::post("/presence")
                .header(header::CONTENT_TYPE, "text/plain;charset=UTF-8")
                .extension(ClientIp(ask.ip.parse::<IpAddr>().unwrap()));
            if let Some(origin) = ask.origin {
                request = request.header(header::ORIGIN, origin);
            }
            if let Some(cookie) = ask.cookie {
                request = request.header(header::COOKIE, format!("a=b; vc_dev={cookie}"));
            }
            if let Some(user) = ask.user {
                request = request.extension(person(user, &[], true));
            }
            let request = request.body(Body::from(ask.body.to_owned())).unwrap();
            let (status, headers, body) = send(&app, request).await;
            assert_eq!((status, body.as_str()), (204, ""), "{what}");
            wanted += ask.more;
            assert_eq!(readers_online(), wanted, "{what}");
            let cookies: Vec<_> = headers.get_all(header::SET_COOKIE).iter().collect();
            assert_eq!(cookies.len(), usize::from(ask.device), "{what}");
            for cookie in cookies {
                let cookie = cookie.to_str().unwrap();
                let (device, rest) = cookie.split_once(';').unwrap();
                let device = device.strip_prefix("vc_dev=").expect("the device");
                assert_eq!(device.len(), 22, "{what}");
                assert_eq!(
                    rest,
                    " HttpOnly; Secure; SameSite=Lax; Path=/api/v1/presence; Max-Age=34560000"
                );
                devices.push(device.to_owned());
            }
        }
        assert!(devices.len() == 2 && devices[0] != devices[1]);
        // The device from the answer is the reader who was counted for it.
        let request = Request::post("/presence")
            .header(header::COOKIE, format!("vc_dev={}", devices[0]))
            .header(header::ORIGIN, ORIGIN)
            .extension(ClientIp("203.0.113.7".parse::<IpAddr>().unwrap()))
            .body(Body::from("{}"))
            .unwrap();
        assert_eq!(send(&app, request).await.0, 204);
        assert_eq!(readers_online(), wanted);
        drop(guard);

        let heard = ear.with(|text| text.clone());
        assert!(heard.contains("the ear hears"));
        let secrets = ["203.0.113", "198.51.100", "192.0.2", FIRST, SECOND];
        let user = chi.to_string();
        let named = secrets.into_iter().chain([user.as_str(), &devices[0]]);
        for secret in named {
            assert!(!heard.contains(secret), "{secret} is in the log: {heard}");
        }
    }

    #[tokio::test]
    async fn sample_every_five_minutes() {
        use stats::api::testing::sample_once;

        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        for second in [60, 59] {
            // Exactly 30 days before 10:01:00, and a second earlier.
            let at = sql(sec(second - 2_592_000));
            super::support::run(
                &mut conn,
                &format!("insert into stats.metrics_samples values ('readers_online', {at}, 7)"),
            )
            .await;
        }
        let presence = Presence::new();
        let started = ms(0);
        let sign = |range: std::ops::Range<u64>, at: i64| {
            for id in range {
                presence.sign(reader(id), ms(at));
            }
        };
        sign(0..3, 10);
        // Right after a start most readers have not given a sign yet: no number, not a low one.
        let taken = sample_once(&t.db, &presence, started, ms(59_999)).await;
        assert!(!taken.unwrap());
        assert_eq!(rows(&mut conn).await.len(), 2);
        let taken = sample_once(&t.db, &presence, started, ms(60_000)).await;
        assert!(taken.unwrap());
        let old = (60 - 2_592_000, 7);
        assert_eq!(rows(&mut conn).await, [old, (0, 3)], "30 days are kept");

        // Two processes during an update, or a second look: the greater number stays.
        let fewer = Presence::new();
        fewer.sign(reader(1), ms(61_000));
        let other = sample_once(&t.db, &fewer, started, ms(299_999)).await;
        assert!(other.unwrap());
        assert_eq!(rows(&mut conn).await.last(), Some(&(0, 3)));
        sign(3..5, 200_000);
        let more = sample_once(&t.db, &presence, started, ms(299_999)).await;
        assert!(more.unwrap());
        assert_eq!(rows(&mut conn).await.last(), Some(&(0, 5)));

        // The next five minutes get their own row, also with 0: a true 0 is no gap.
        sample_once(&t.db, &presence, started, ms(300_000))
            .await
            .unwrap();
        sample_once(&t.db, &presence, started, ms(900_000))
            .await
            .unwrap();
        let seen: BTreeMap<i64, i64> = rows(&mut conn).await.into_iter().collect();
        let tail: Vec<_> = seen.into_iter().filter(|(at, _)| *at >= 0).collect();
        assert_eq!(tail, [(0, 5), (300, 5), (900, 0)]);
    }

    /// The samples as (seconds after `NOW`, value), by time.
    async fn rows(conn: &mut sqlx::PgConnection) -> Vec<(i64, i64)> {
        sqlx::query_as(
            "select extract(epoch from at - timestamptz '2027-01-15 10:00Z')::int8, value::int8
             from stats.metrics_samples where key = 'readers_online' order by at",
        )
        .fetch_all(conn)
        .await
        .expect("the samples")
    }

    /// The number lives in the process of the API. A job runs in the worker, which would
    /// store 0 for ever.
    #[tokio::test]
    async fn sampler_runs_beside_the_counter() {
        let parts: Vec<&ModuleDef> = stats::api::PARTS.iter().collect();
        let task = parts
            .iter()
            .flat_map(|part| part.background)
            .find(|task| task.name == "stats.presence_sample")
            .expect("the background task stats.presence_sample");
        for part in &parts {
            let kinds = part.jobs.iter().map(|job| job.kind);
            let kinds = kinds.chain(part.schedules.iter().map(|schedule| schedule.kind));
            for kind in kinds {
                assert!(!kind.contains("presence"), "{kind} runs in the worker");
            }
        }
        let t = TestDb::new().await;
        let token = CancellationToken::new();
        let state = state(&t, Arc::new(SystemClock));
        let running = tokio::spawn((task.run)(state, token.clone()));
        // It has just started, so it stores nothing.
        let mut conn = beside(&t).await;
        let count = "select count(*) from stats.metrics_samples";
        assert_eq!(number(&mut conn, count).await, 0);
        assert!(!running.is_finished(), "it runs until it is told to stop");
        token.cancel();
        let ended = tokio::time::timeout(DEADLINE, running).await;
        ended.expect("it stops when it is told to").unwrap();
        assert_eq!(number(&mut conn, count).await, 0);
    }
}

mod studio_stats {
    use catalog::api::stories_of_author;
    use kernel::{ChapterId, FixedClock, PageRequest, StoryId, Timestamp};
    use serde_json::json;
    use sqlx::PgConnection;
    use stats::api::{ChapterHeat, chapter_heat, reads_on_day};
    use time::macros::date;
    use time::{Date, Duration};

    use super::support::{NOW, author, beside, chapter, run, sec, story, ts};
    use super::*;

    /// The Vietnam day of `NOW`.
    const TODAY: Date = date!(2027 - 01 - 15);

    async fn day(conn: &mut PgConnection, story: StoryId, ago: i64, numbers: [u32; 4]) {
        let day = TODAY - Duration::days(ago);
        let [reads, follows, comments, ratings] = numbers;
        run(
            conn,
            &format!(
                "insert into stats.story_stats_daily
                     (story_id, day, reads, new_follows, new_comments, new_ratings)
                 values ('{story}', '{day}', {reads}, {follows}, {comments}, {ratings})"
            ),
        )
        .await;
    }

    async fn ask(app: &Router, actor: Option<&Actor>, query: &str) -> (u16, Value) {
        let mut request = Request::get(format!("/studio/stats{query}"));
        if let Some(actor) = actor {
            request = request.extension(actor.clone());
        }
        let request = request.body(Body::empty()).unwrap();
        let (status, _, text) = send(app, request).await;
        (status, serde_json::from_str(&text).expect("JSON"))
    }

    async fn ok(app: &Router, actor: &Actor, query: &str) -> Value {
        let (status, body) = ask(app, Some(actor), query).await;
        assert_eq!(status, 200, "{query}: {body}");
        body
    }

    fn writer(id: UserId) -> Actor {
        person(id, &[Capability::StoryCreate], true)
    }

    fn at(t: &TestDb, now: Timestamp) -> Router {
        app(state(t, Arc::new(FixedClock::new(now))))
    }

    /// The series is every day of the range, the totals are its sums, only today is open.
    fn check_series(body: &Value, last: Date, days: i64) {
        let series = body["series"].as_array().expect("series");
        assert_eq!(series.len(), usize::try_from(days).unwrap());
        let mut sums = [0; 4];
        let names = ["reads", "follows", "comments", "ratings"];
        for (place, point) in (0..).zip(series) {
            let day = last - Duration::days(days - 1 - place);
            assert_eq!(point["day"], day.to_string());
            assert_eq!(point["complete"], day != last, "{day}");
            for (sum, name) in sums.iter_mut().zip(names) {
                *sum += point[name].as_u64().unwrap_or_else(|| panic!("{point}"));
            }
        }
        for (sum, name) in sums.iter().zip(names) {
            assert_eq!(body["totals"][name], *sum, "{name}");
        }
    }

    #[tokio::test]
    async fn no_missing_days() {
        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        let chi = author(&mut conn, "chi").await;
        let one = story(&mut conn, chi, "Kiếm Tôn", "approved").await;
        for (ago, reads) in [(0, 5), (1, 7), (13, 11), (29, 13)] {
            day(&mut conn, one, ago, [reads, 1, 2, 0]).await;
        }
        // Outside the two periods of 30 days.
        day(&mut conn, one, 60, [999, 999, 999, 999]).await;
        day(&mut conn, one, -1, [999, 999, 999, 999]).await;
        let (app, chi) = (at(&t, sec(0)), writer(chi));
        let query = format!("?storyId={one}&range=30d");
        let body = ok(&app, &chi, &query).await;
        check_series(&body, TODAY, 30);
        let series = body["series"].as_array().unwrap();
        let empty = series.iter().filter(|point| point["reads"] == 0).count();
        assert_eq!(empty, 26);
        assert_eq!(series[0]["reads"], 13);
        assert_eq!(series[16]["reads"], 11);
        assert_eq!(series[29]["reads"], 5);
        let totals = json!({"reads": 36, "follows": 4, "comments": 8, "ratings": 0});
        assert_eq!(body["totals"], totals);
        let nothing = json!({"reads": null, "follows": null, "comments": null, "ratings": null});
        assert_eq!(body["change"], nothing, "nothing to compare with");
        assert_eq!(body["heat"], json!([]), "a story without chapters");

        assert_eq!(ok(&app, &chi, &format!("?storyId={one}")).await, body);
        check_series(&ok(&app, &chi, "?range=7d").await, TODAY, 7);
        check_series(&ok(&app, &chi, "?range=90d").await, TODAY, 90);
    }

    #[tokio::test]
    async fn change_against_the_period_before() {
        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        let chi = author(&mut conn, "chi").await;
        let one = story(&mut conn, chi, "Kiếm Tôn", "approved").await;
        day(&mut conn, one, 0, [10, 1, 5, 0]).await;
        day(&mut conn, one, 6, [5, 0, 0, 0]).await;
        day(&mut conn, one, 7, [6, 2, 0, 3]).await;
        day(&mut conn, one, 13, [4, 2, 0, 0]).await;
        day(&mut conn, one, 14, [500, 500, 500, 500]).await;
        let body = ok(&at(&t, sec(0)), &writer(chi), "?range=7d").await;
        assert_eq!(body["totals"]["reads"], 15);
        let change = &body["change"];
        assert_eq!(change["reads"], 0.5);
        assert_eq!(change["follows"], -0.75);
        assert_eq!(change["comments"], Value::Null);
        assert_eq!(change["ratings"], -1.0);

        // A Vietnam day ends at 17:00 UTC.
        for (second, last) in [(6 * 3_600 + 3_599, 15), (7 * 3_600, 16)] {
            let app = at(&t, sec(second));
            let last = date!(2027 - 01 - 01) + Duration::days(last - 1);
            check_series(&ok(&app, &writer(chi), "?range=7d").await, last, 7);
        }
        // The reads of a day for the control room: all stories together.
        let dung = author(&mut conn, "dung").await;
        let two = story(&mut conn, dung, "Khác", "approved").await;
        day(&mut conn, two, 0, [32, 0, 0, 0]).await;
        assert_eq!(reads_on_day(&mut conn, TODAY).await.unwrap(), 42);
        let empty = TODAY + Duration::days(1);
        assert_eq!(reads_on_day(&mut conn, empty).await.unwrap(), 0);
    }

    /// Foreign, unknown and deleted look the same, and change no total.
    #[tokio::test]
    async fn only_own_stories() {
        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        let chi = author(&mut conn, "chi").await;
        let dung = author(&mut conn, "dung").await;
        let foreign = story(&mut conn, dung, "Khác", "approved").await;
        day(&mut conn, foreign, 1, [1_000, 0, 0, 0]).await;
        let deleted = story(&mut conn, chi, "Đã xóa", "deleted").await;
        day(&mut conn, deleted, 1, [2_000, 0, 0, 0]).await;
        // More than one page of `stories_of_author`, and the hidden one still belongs to them.
        let hidden = story(&mut conn, chi, "Ẩn", "hidden").await;
        day(&mut conn, hidden, 1, [3, 0, 0, 0]).await;
        for number in 0..55 {
            let id = story(&mut conn, chi, &format!("Truyện {number}"), "approved").await;
            day(&mut conn, id, 1, [1, 0, 0, 0]).await;
        }
        let page = stories_of_author(&mut conn, chi, PageRequest::new(Some(50))).await;
        assert!(page.unwrap().next_cursor.is_some());

        let (app, actor) = (at(&t, sec(0)), writer(chi));
        let all = ok(&app, &actor, "").await;
        assert_eq!(all["totals"]["reads"], 58);
        assert_eq!(all["heat"], json!([]), "heat is for one story");
        let own = ok(&app, &actor, &format!("?storyId={hidden}")).await;
        assert_eq!(own["totals"]["reads"], 3);
        let unknown = StoryId::new();
        let mut answers = Vec::new();
        for id in [
            foreign.to_string(),
            deleted.to_string(),
            unknown.to_string(),
            "khong-phai-id".to_owned(),
        ] {
            let (status, body) = ask(&app, Some(&actor), &format!("?storyId={id}")).await;
            assert_eq!(status, 404, "{id}");
            assert_eq!(body["error"]["code"], "catalog.story_not_found", "{id}");
            answers.push(body);
        }
        assert!(answers.iter().all(|body| *body == answers[0]));
        // Who has written nothing gets zeros.
        let nobody = ok(&app, &writer(UserId::new()), "").await;
        check_series(&nobody, TODAY, 30);
        assert_eq!(nobody["totals"]["reads"], 0);

        let wrong = [
            (None, "", 401, "auth.required"),
            (Some(person(chi, &[], true)), "", 403, "auth.forbidden"),
            (
                Some(person(chi, &[Capability::StoryCreate], false)),
                "",
                403,
                "auth.verify_email",
            ),
            (Some(writer(chi)), "?range=8d", 422, "stats.bad_filter"),
            (Some(writer(chi)), "?range=", 422, "stats.bad_filter"),
        ];
        for (actor, query, status, code) in wrong {
            let (seen, body) = ask(&app, actor.as_ref(), query).await;
            assert_eq!(seen, status, "{code}");
            assert_eq!(body["error"]["code"], code);
            if status == 422 {
                assert_eq!(body["error"]["fields"], json!({"range": "invalid"}));
            }
        }
    }

    async fn heat_row(conn: &mut PgConnection, id: ChapterId, ago: i64, reads: u32, again: u32) {
        let day = TODAY - Duration::days(ago);
        run(
            conn,
            &format!(
                "insert into stats.chapter_stats_daily (chapter_id, day, reads, rereads)
                 values ('{id}', '{day}', {reads}, {again})"
            ),
        )
        .await;
    }

    /// Chapters with (reads, rereads), and the levels that the page shows.
    async fn levels(t: &TestDb, conn: &mut PgConnection, chapters: &[(u32, u32)]) -> Vec<u64> {
        let handle = format!("a{}", UserId::new().as_uuid().simple());
        let writer_id = author(conn, &handle).await;
        let id = story(conn, writer_id, "Kiếm Tôn", "approved").await;
        for (number, (reads, again)) in (1..).zip(chapters) {
            let chapter = chapter(conn, id, number, "published", ts(NOW)).await;
            if *reads > 0 {
                heat_row(conn, chapter, 0, *reads, *again).await;
            }
        }
        let body = ok(&at(t, sec(0)), &writer(writer_id), &format!("?storyId={id}")).await;
        let heat = body["heat"].as_array().expect("heat");
        assert_eq!(heat.len(), chapters.len());
        for (number, (point, (reads, again))) in (1..).zip(heat.iter().zip(chapters)) {
            assert_eq!(point["number"], number);
            assert_eq!(point["title"], format!("Chương {number}"));
            assert_eq!(point["reads"], *reads);
            assert_eq!(point["rereads"], *again);
        }
        heat.iter()
            .map(|point| point["level"].as_u64().expect("a level"))
            .collect()
    }

    #[tokio::test]
    async fn heat_is_careful_with_few_reads() {
        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        // 1 of 1 among ordinary chapters glows less than 40 of 100.
        let mut chapters = vec![(1, 1), (100, 40)];
        chapters.extend([(100, 10); 10]);
        let seen = levels(&t, &mut conn, &chapters).await;
        assert_eq!(seen[..3], [2, 4, 1]);
        // Also when the story has only these two.
        let seen = levels(&t, &mut conn, &[(1, 1), (100, 40)]).await;
        assert_eq!(seen, [2, 2]);

        // A quarter of all reads are rereads, so β = 6: every limit, and just below it.
        #[rustfmt::skip]
        let edges = [
            (0, 0), (8, 0), (9, 0), (4, 1), (5, 1), (8, 4), (9, 4), (4, 4), (5, 4), (60, 10),
        ];
        let reads: u32 = edges.iter().map(|chapter| chapter.0).sum();
        let again: u32 = edges.iter().map(|chapter| chapter.1).sum();
        assert_eq!(reads, 4 * again);
        let seen = levels(&t, &mut conn, &edges).await;
        assert_eq!(seen, [0, 1, 0, 2, 1, 3, 2, 4, 3, 1]);
        // Nobody has read anything twice.
        assert_eq!(levels(&t, &mut conn, &[(50, 0), (0, 0)]).await, [0, 0]);
        assert_eq!(levels(&t, &mut conn, &[]).await, Vec::<u64>::new());
    }

    /// All days together, by number, with what was hidden and without what was deleted.
    #[tokio::test]
    async fn heat_of_all_days() {
        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        let chi = author(&mut conn, "chi").await;
        let id = story(&mut conn, chi, "Kiếm Tôn", "hidden").await;
        let other = story(&mut conn, chi, "Khác", "approved").await;
        for (story, number, state) in [
            (id, 11, "published"),
            (id, 2, "hidden"),
            (id, 3, "published"),
            (id, 4, "deleted"),
            (id, 5, "draft"),
            (other, 6, "published"),
        ] {
            let chapter = chapter(&mut conn, story, number, state, ts(NOW)).await;
            if number != 3 {
                heat_row(&mut conn, chapter, 0, number, 1).await;
                heat_row(&mut conn, chapter, 400, 100, 2).await;
            }
        }
        let wanted = [(2, 102, 3), (3, 0, 0), (11, 111, 3)];
        let wanted = wanted.map(|(number, reads, rereads)| ChapterHeat {
            number,
            reads,
            rereads,
        });
        assert_eq!(chapter_heat(&mut conn, id).await.unwrap(), wanted);
        let body = ok(&at(&t, sec(0)), &writer(chi), &format!("?storyId={id}")).await;
        let numbers: Vec<_> = body["heat"]
            .as_array()
            .unwrap()
            .iter()
            .map(|point| point["number"].as_u64().unwrap())
            .collect();
        assert_eq!(numbers, [2, 3, 11]);
        let none = chapter_heat(&mut conn, StoryId::new()).await.unwrap();
        assert_eq!(none, []);
    }
}

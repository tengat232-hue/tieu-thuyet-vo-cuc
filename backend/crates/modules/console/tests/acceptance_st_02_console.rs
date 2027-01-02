//! Acceptance tests of ST-02 in `console`: the numbers, the chart and the live list of the
//! control room.
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this file.
#![allow(clippy::pedantic)]

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Body;
use axum::http::Request;
use axum::{Extension, Router};
use http_body_util::BodyExt;
use kernel::{Actor, Capability, Clock, FixedClock, RequestId, UserId};
use platform::testing::TestDb;
use platform::{AppState, Config, Ports, Registry};
use serde_json::{Value, json};
use sqlx::PgConnection;
use tower::ServiceExt;

#[path = "support/st02_support.rs"]
mod support;

use support::{NOW, beside, sec, ts};

/// The control room with a clock that the test moves.
struct Room {
    t: TestDb,
    clock: Arc<FixedClock>,
    app: Router,
}

impl Room {
    async fn new() -> (Self, PgConnection) {
        let t = TestDb::new().await;
        let conn = beside(&t).await;
        let clock = Arc::new(FixedClock::new(ts(NOW)));
        let app = app(&t, clock.clone());
        (Self { t, clock, app }, conn)
    }

    fn later(&self, milliseconds: u64) {
        self.clock
            .advance(std::time::Duration::from_millis(milliseconds));
    }

    async fn ask(&self, actor: Option<&Actor>, uri: &str) -> (u16, Value) {
        ask(&self.app, actor, uri).await
    }

    async fn ok(&self, actor: &Actor, uri: &str) -> Value {
        let (status, body) = self.ask(Some(actor), uri).await;
        assert_eq!(status, 200, "{uri}: {body}");
        body
    }
}

fn app(t: &TestDb, clock: Arc<dyn Clock>) -> Router {
    let settings = [
        ("VOCUC_DATABASE_URL", "postgres://app@127.0.0.1:1/vocuc"),
        ("VOCUC_PUBLIC_ORIGIN", "https://truyen.example"),
    ];
    let settings: HashMap<_, _> = settings
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .into();
    let state = AppState {
        db: t.db.clone(),
        ports: Arc::new(Ports::default()),
        config: Arc::new(Config::from_map(&settings).expect("valid test config")),
        clock,
        registry: Arc::new(Registry::build(&[]).expect("an empty registry")),
    };
    let mut router = Router::new();
    for part in console::api::PARTS {
        router = (part.routes)(router);
    }
    router
        .layer(Extension(RequestId("st02".to_owned())))
        .with_state(state)
}

async fn ask(app: &Router, actor: Option<&Actor>, uri: &str) -> (u16, Value) {
    let mut request = Request::get(uri);
    if let Some(actor) = actor {
        request = request.extension(actor.clone());
    }
    let request = request.body(Body::empty()).unwrap();
    let response = app.clone().oneshot(request).await.expect("an answer");
    let status = response.status().as_u16();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).expect("JSON"))
}

fn staff(capabilities: &[Capability], mfa: bool) -> Actor {
    Actor::User {
        id: UserId::new(),
        roles: Vec::new(),
        capabilities: capabilities.iter().copied().collect(),
        verified: true,
        // An hour old is good enough: nothing is changed here.
        mfa_at: mfa.then(|| sec(-3_600)),
        is_owner: false,
    }
}

/// May see the control room, but not the audit log.
fn viewer() -> Actor {
    staff(&[Capability::AdminDashboardView], true)
}

mod kpis {
    use std::collections::BTreeSet;

    use futures::future::join_all;
    use kernel::SystemClock;
    use uuid::Uuid;

    use super::support::{DEADLINE, author, chapter, number, run, sql, story};
    use super::*;

    async fn open_case(conn: &mut PgConnection, due: &str) {
        let (id, target) = (Uuid::now_v7(), Uuid::now_v7());
        run(
            conn,
            &format!(
                "insert into moderation.moderation_cases
                     (id, kind, target_type, target_id, sla_minutes, due_at)
                 values ('{id}', 'content_report', 'story', '{target}', 60, '{due}')"
            ),
        )
        .await;
    }

    /// 42 reads today, 2 new chapters today, 3 open cases, 1 of them too late.
    async fn a_day(conn: &mut PgConnection) {
        let chi = author(conn, "chi").await;
        let one = story(conn, chi, "Kiếm Tôn", "approved").await;
        let two = story(conn, chi, "Khác", "approved").await;
        // The Vietnam day began at 17:00 UTC of the day before, 17 hours ago.
        let midnight = -17 * 3_600;
        chapter(conn, one, 1, "published", sec(midnight - 1)).await;
        chapter(conn, one, 2, "published", sec(midnight)).await;
        chapter(conn, two, 1, "published", sec(-1)).await;
        chapter(conn, two, 2, "hidden", sec(-1)).await;
        run(
            conn,
            &format!(
                "insert into stats.story_stats_daily (story_id, day, reads) values
                     ('{one}', '2027-01-15', 40), ('{two}', '2027-01-15', 2),
                     ('{one}', '2027-01-14', 900), ('{one}', '2027-01-16', 900)"
            ),
        )
        .await;
        for due in ["2000-01-01", "2100-01-01", "2100-01-01"] {
            open_case(conn, due).await;
        }
    }

    #[tokio::test]
    async fn shared_computation() {
        let (room, mut conn) = Room::new().await;
        let viewers: Vec<Actor> = (0..10).map(|_| viewer()).collect();
        let mut computed = BTreeSet::new();
        for second in 0..60_i64 {
            // One more case each second: the number tells when it was counted.
            open_case(&mut conn, "2100-01-01").await;
            let asked = viewers.iter().map(|actor| room.ok(actor, "/admin/kpis"));
            let answers = join_all(asked).await;
            assert!(answers.iter().all(|answer| *answer == answers[0]));
            let cases = answers[0]["openCases"].as_i64().expect("open cases");
            assert!(cases > second + 1 - 5 && cases <= second + 1, "{second}");
            let at = serde_json::to_value(sec(cases - 1)).unwrap();
            assert_eq!(answers[0]["at"], at, "the time of the count");
            computed.insert(cases);
            room.later(1_000);
        }
        assert!(computed.len() <= 13, "{computed:?}");

        // An answer is good for less than 5 s.
        room.later(60_000);
        let first = room.ok(&viewers[0], "/admin/kpis").await;
        open_case(&mut conn, "2100-01-01").await;
        room.later(4_999);
        assert_eq!(room.ok(&viewers[1], "/admin/kpis").await, first);
        room.later(1);
        let second = room.ok(&viewers[2], "/admin/kpis").await;
        assert_eq!(first["openCases"], 60);
        assert_eq!(second["openCases"], 61);
        // Another router has its own answer: nothing is kept in a static.
        let (other, _conn) = Room::new().await;
        assert_eq!(other.ok(&viewer(), "/admin/kpis").await["openCases"], 0);
    }

    /// Ten who ask while the answer is being computed wait for the same one.
    #[tokio::test]
    async fn one_computation_at_a_time() {
        let (room, mut conn) = Room::new().await;
        a_day(&mut conn).await;
        let mut watcher = beside(&room.t).await;
        run(
            &mut conn,
            "begin; lock table moderation.moderation_cases in access exclusive mode",
        )
        .await;
        let viewers: Vec<Actor> = (0..10).map(|_| viewer()).collect();
        let asked = viewers.iter().map(|actor| room.ok(actor, "/admin/kpis"));
        let asked = join_all(asked);
        let blocked = "select count(*) from pg_stat_activity
             where datname = current_database() and wait_event_type = 'Lock'";
        let look = async {
            let mut tick = tokio::time::interval(std::time::Duration::from_millis(10));
            while number(&mut watcher, blocked).await == 0 {
                tick.tick().await;
            }
            // All ten have begun. Time for more questions to reach the lock.
            for _ in 0..30 {
                tick.tick().await;
                assert_eq!(number(&mut watcher, blocked).await, 1, "one count for all");
            }
            run(&mut conn, "commit").await;
        };
        let both = async { tokio::join!(asked, look).0 };
        let answers = tokio::time::timeout(DEADLINE, both).await;
        let answers = answers.expect("the answers in time");
        assert!(answers.iter().all(|answer| *answer == answers[0]));
        assert_eq!(answers[0]["openCases"], 3);
    }

    #[tokio::test]
    async fn one_broken_source_leaves_the_others() {
        let all = json!({
            "readsToday": 42, "newChaptersToday": 2, "openCases": 3, "overdueCases": 1,
        });
        for (table, lost) in [
            ("", ""),
            ("stats.story_stats_daily", "readsToday"),
            ("catalog.chapters", "newChaptersToday"),
            ("moderation.moderation_cases", "openCases overdueCases"),
        ] {
            let (room, mut conn) = Room::new().await;
            a_day(&mut conn).await;
            if !table.is_empty() {
                run(&mut conn, &format!("drop table {table} cascade")).await;
            }
            let body = room.ok(&viewer(), "/admin/kpis").await;
            for (name, value) in all.as_object().unwrap() {
                let gone = lost.split(' ').any(|field| field == name);
                let wanted = if gone { &Value::Null } else { value };
                assert_eq!(body[name], *wanted, "{name} without {table}");
            }
            assert!(body["readersOnline"].is_u64(), "{body}");
            let keys: Vec<_> = body.as_object().unwrap().keys().cloned().collect();
            let wanted = [
                "at",
                "newChaptersToday",
                "openCases",
                "overdueCases",
                "readersOnline",
                "readsToday",
            ];
            assert_eq!(keys, wanted, "numbers and nothing else");
        }
    }

    /// The signs that the API has taken are the number in the control room. The only test of
    /// this program that gives signs.
    #[tokio::test]
    async fn readers_online_come_from_the_signs() {
        let t = TestDb::new().await;
        let mut router = app(&t, Arc::new(SystemClock));
        let before = ask(&router, Some(&system_viewer()), "/admin/kpis").await;
        assert_eq!(before.1["readersOnline"], 0);
        for id in 0..3 {
            stats::api::sign_of_life(stats::api::ViewerKey([id; 16]), SystemClock.now());
        }
        // A new router, so that no kept answer is in the way.
        router = app(&t, Arc::new(SystemClock));
        let after = ask(&router, Some(&system_viewer()), "/admin/kpis").await;
        assert_eq!(after.1["readersOnline"], 3);
    }

    /// As `viewer`, with a second factor that is not from the future for the real clock.
    fn system_viewer() -> Actor {
        let mut actor = viewer();
        if let Actor::User { mfa_at, .. } = &mut actor {
            *mfa_at = Some(ts(time::macros::datetime!(2026-12-01 10:00 UTC)));
        }
        actor
    }

    #[tokio::test]
    async fn gaps_stay_gaps() {
        let (room, mut conn) = Room::new().await;
        room.later(7 * 60_000 + 30_000);
        // A sample every 5 minutes from before the first step to now. Nothing from 12:00 to
        // 13:00 of the day before; from 14:00 to 15:00 there really was nobody.
        let mut rows = Vec::new();
        for step in -300..=1_i64 {
            let second = step * 300;
            let hour = (second + 86_400).div_euclid(3_600) + 10;
            let value = match hour {
                12 => continue,
                14 => 0,
                _ => 1_000 + step,
            };
            rows.push(format!("('readers_online', {}, {value})", sql(sec(second))));
        }
        let insert = "insert into stats.metrics_samples (key, at, value) values";
        run(&mut conn, &format!("{insert} {}", rows.join(", "))).await;
        // Two samples in the step of 15:15, one in the step of 15:30: 15:20 and 15:35, 15:40 fail.
        for before in [2_400, 1_500, 1_200] {
            let at = sql(sec(-18 * 3_600 - before));
            let delete = format!("delete from stats.metrics_samples where at = {at}");
            run(&mut conn, &delete).await;
        }

        let body = room.ok(&viewer(), "/admin/reads-24h").await;
        let points = body["points"].as_array().expect("points");
        assert_eq!(points.len(), 96);
        for (place, point) in (0..).zip(points) {
            // The last whole step ends at 10:00, so the first one begins 24 hours before.
            let second = (place - 96) * 900;
            let at = serde_json::to_value(sec(second)).unwrap();
            assert_eq!(point["at"], at, "{place}");
            let middle = 1_000 + second / 300 + 1;
            let wanted = match place {
                8..12 => Value::Null,
                16..20 => json!(0),
                // 15:15 and 15:25: the mean lies on a sample; 15:30 alone.
                21 => json!(middle),
                22 => json!(middle - 1),
                _ => json!(middle),
            };
            assert_eq!(point["value"], wanted, "{place}");
        }
        let gaps = points.iter().filter(|point| point["value"].is_null());
        assert_eq!(gaps.count(), 4);
    }

    /// The mean of a step in whole numbers, a half goes up.
    #[tokio::test]
    async fn steps_are_means() {
        let (room, mut conn) = Room::new().await;
        for (second, value) in [
            (-900, 1),
            (-600, 2),
            (-300, 2),
            (-1_800, 1),
            (-1_500, 1),
            (-1_200, 2),
            (-2_700, 1),
            (-2_400, 2),
            (0, 500),
        ] {
            let at = sql(sec(second));
            let row = format!("('readers_online', {at}, {value})");
            let insert = format!("insert into stats.metrics_samples (key, at, value) values {row}");
            run(&mut conn, &insert).await;
        }
        let body = room.ok(&viewer(), "/admin/reads-24h").await;
        let points = body["points"].as_array().expect("points");
        let values: Vec<&Value> = points[92..].iter().map(|point| &point["value"]).collect();
        assert_eq!(values, [&Value::Null, &json!(2), &json!(1), &json!(2)]);
    }

    /// Ready for ST-01: its rows appear as soon as `stats::api::unusual` is built.
    #[tokio::test]
    async fn unusual_traffic_of_a_day() {
        let (room, mut conn) = Room::new().await;
        let chi = author(&mut conn, "chi").await;
        let id = story(&mut conn, chi, "Kiếm Tôn", "approved").await;
        run(
            &mut conn,
            &format!(
                "insert into stats.unusual_traffic (story_id, day, test, reads, ratio) values
                     ('{id}', '2027-01-15', 'diversity', 1200, 0.125),
                     ('{id}', '2027-01-14', 'jump', 9000, null)"
            ),
        )
        .await;
        for (query, wanted) in [
            (
                "",
                json!({"storyId": id, "title": "Kiếm Tôn", "day": "2027-01-15",
                       "test": "diversity", "reads": 1200, "ratio": 0.125}),
            ),
            (
                "?day=2027-01-14",
                json!({"storyId": id, "title": "Kiếm Tôn", "day": "2027-01-14",
                       "test": "jump", "reads": 9000, "ratio": null}),
            ),
        ] {
            let uri = format!("/admin/unusual{query}");
            let (status, body) = room.ask(Some(&viewer()), &uri).await;
            if status == 501 {
                assert_eq!(body["error"]["code"], "server.not_built");
            } else {
                assert_eq!((status, body), (200, json!({"items": [wanted]})));
            }
        }
        for day in ["2027-02-30", "15.01.2027", "", "2027-1-5"] {
            let uri = format!("/admin/unusual?day={day}");
            let (status, body) = room.ask(Some(&viewer()), &uri).await;
            assert_eq!(status, 422, "{day}");
            assert_eq!(body["error"]["code"], "console.bad_filter");
            assert_eq!(body["error"]["fields"], json!({"day": "invalid"}));
        }
        let (status, body) = room.ask(Some(&viewer()), "/admin/unusual?limit=51").await;
        assert_eq!(status, 422);
        assert_eq!(body["error"]["fields"], json!({"limit": "too_large"}));
    }

    #[tokio::test]
    async fn only_for_the_control_room() {
        let (room, _conn) = Room::new().await;
        let every_other: Vec<Capability> = Capability::ALL
            .iter()
            .copied()
            .filter(|capability| *capability != Capability::AdminDashboardView)
            .collect();
        let without_code = staff(&[Capability::AdminDashboardView], false);
        for uri in [
            "/admin/kpis",
            "/admin/reads-24h",
            "/admin/activity",
            "/admin/unusual",
        ] {
            // An answer that is kept for others opens no door.
            let (status, _) = room.ask(Some(&viewer()), uri).await;
            assert!(status == 200 || uri == "/admin/unusual", "{uri}: {status}");
            for (actor, status, code) in [
                (None, 401, "auth.required"),
                (Some(staff(&[], true)), 403, "auth.forbidden"),
                (Some(staff(&every_other, true)), 403, "auth.forbidden"),
                (Some(without_code.clone()), 403, "auth.mfa_required"),
            ] {
                let (seen, body) = room.ask(actor.as_ref(), uri).await;
                assert_eq!(seen, status, "{uri} {code}");
                assert_eq!(body["error"]["code"], code, "{uri}");
            }
        }
    }
}

mod activity {
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use kernel::{StoryId, Timestamp};
    use uuid::Uuid;

    use super::support::{Random, author, chapter, number, person, run, sql, story};
    use super::*;

    const SECRET: &str = "zzghichú";

    /// May see everything.
    fn owner() -> Actor {
        let rights = [Capability::AdminDashboardView, Capability::AuditView];
        staff(&rights, true)
    }

    /// An entry with what it is sorted by: time, source, id.
    type Entry = ((time::OffsetDateTime, u8, u128), Value);

    fn entry(at: Timestamp, source: u8, id: u128, words: [Option<&str>; 3]) -> Entry {
        let [actor, action, title] = words;
        let (name, text) = match source {
            0 => ("decision", Uuid::from_u128(id).to_string()),
            1 => ("audit", id.to_string()),
            2 => ("chapter", Uuid::from_u128(id).to_string()),
            _ => ("account", Uuid::from_u128(id).to_string()),
        };
        let item = json!({
            "source": name, "id": text, "at": at, "actor": actor,
            "action": action, "title": title,
        });
        ((at.as_offset(), source, id), item)
    }

    /// People and a story from long ago.
    struct Past {
        ha: UserId,
        chi: UserId,
        story: StoryId,
    }

    async fn past(conn: &mut PgConnection) -> Past {
        let ha = person(conn, "ha", sec(-900_000)).await;
        let chi = author(conn, "chi").await;
        let story = story(conn, chi, "Kiếm Tôn", "approved").await;
        Past { ha, chi, story }
    }

    async fn decision(conn: &mut PgConnection, past: &Past, at: Timestamp) -> Entry {
        let story = past.story.to_string();
        let target = ("story", story.as_str());
        decide(conn, past, at, target, Some("Kiếm Tôn")).await
    }

    async fn decide(
        conn: &mut PgConnection,
        past: &Past,
        at: Timestamp,
        (kind, target): (&str, &str),
        title: Option<&str>,
    ) -> Entry {
        let (id, ha, when) = (Uuid::now_v7(), past.ha, sql(at));
        run(
            conn,
            &format!(
                "insert into moderation.moderation_cases (id, kind, target_type, target_id,
                     state, sla_minutes, due_at, decision, decision_reason, decision_note,
                     decided_by, decided_at)
                 values ('{id}', 'content_report', '{kind}', '{target}', 'resolved', 60,
                     '2027-01-16 10:00Z', 'hide', 'spam', '{SECRET}', '{ha}', {when})"
            ),
        )
        .await;
        entry(at, 0, id.as_u128(), [Some("Bạn ha"), Some("hide"), title])
    }

    async fn audit(conn: &mut PgConnection, past: &Past, at: Timestamp) -> Entry {
        let (ha, when) = (past.ha, sql(at));
        let id = number(
            conn,
            &format!(
                "insert into governance.audit_log
                     (at, actor_id, action, target_type, target_id, after, reason, ip_prefix)
                 values ({when}, '{ha}', 'user.suspend', 'user', 'bad@example.com',
                     '{{\"note\": \"{SECRET}\"}}', '{SECRET}', '203.0.113.0/24')
                 returning id"
            ),
        )
        .await;
        let words = [Some("Bạn ha"), Some("user.suspend"), None];
        entry(at, 1, u128::try_from(id).unwrap(), words)
    }

    async fn published(conn: &mut PgConnection, past: &Past, number: u32, at: Timestamp) -> Entry {
        let id = chapter(conn, past.story, number, "published", at).await;
        let words = [Some("Bạn chi"), Some("published"), Some("Kiếm Tôn")];
        entry(at, 2, id.as_uuid().as_u128(), words)
    }

    async fn joined(conn: &mut PgConnection, number: u32, at: Timestamp) -> Entry {
        let handle = format!("u{number}");
        let id = person(conn, &handle, at).await;
        let name = format!("Bạn {handle}");
        let words = [Some(name.as_str()), Some("registered"), None];
        entry(at, 3, id.as_uuid().as_u128(), words)
    }

    fn in_order(mut entries: Vec<Entry>) -> Vec<Value> {
        entries.sort_by_key(|entry| entry.0);
        entries.into_iter().map(|entry| entry.1).collect()
    }

    /// The items and the cursor, which is always there: the page asks again with it.
    async fn page(room: &Room, actor: &Actor, after: Option<&str>, limit: u32) -> Page {
        let after = after.map_or_else(String::new, |cursor| format!("&after={cursor}"));
        let uri = format!("/admin/activity?limit={limit}{after}");
        let body = room.ok(actor, &uri).await;
        let text = body.to_string();
        for word in ["@", SECRET, "203.0.113"] {
            assert!(!text.contains(word), "{word} in {text}");
        }
        let cursor = body["nextCursor"].as_str().expect("a cursor").to_owned();
        (body["items"].as_array().expect("items").clone(), cursor)
    }

    type Page = (Vec<Value>, String);

    #[tokio::test]
    async fn merge_equals_sort() {
        let (room, mut conn) = Room::new().await;
        let past = past(&mut conn).await;
        let boss = owner();
        // The two people of long ago are behind this cursor; the other sources are empty.
        let (items, start) = page(&room, &boss, None, 50).await;
        assert_eq!(items.len(), 2);
        // 500 entries of each source within 300 s: about 7 for each second.
        let mut random = Random::new();
        let mut entries = Vec::new();
        run(&mut conn, "begin").await;
        for place in 1..=500 {
            let mut at = || sec(i64::try_from(random.below(300)).unwrap());
            entries.push(decision(&mut conn, &past, at()).await);
            entries.push(audit(&mut conn, &past, at()).await);
            entries.push(published(&mut conn, &past, place, at()).await);
            entries.push(joined(&mut conn, place, at()).await);
        }
        run(&mut conn, "commit").await;
        room.later(400_000);
        let wanted = in_order(entries);

        for size in [7, 50] {
            let (mut found, mut cursor) = (Vec::new(), start.clone());
            loop {
                let (items, next) = page(&room, &boss, Some(&cursor), size).await;
                cursor = next;
                if items.is_empty() {
                    break;
                }
                let full = usize::try_from(size).unwrap();
                let left = wanted.len() - found.len();
                assert_eq!(items.len(), full.min(left), "pages are full");
                found.extend(items);
            }
            assert!(found == wanted, "pages of {size} equal one sorted list");
        }

        // Without a cursor the newest ones, the newest last; then only what is new.
        let (items, cursor) = page(&room, &boss, None, 7).await;
        assert_eq!(items, wanted[wanted.len() - 7..]);
        assert!(page(&room, &boss, Some(&cursor), 50).await.0.is_empty());
        let new = published(&mut conn, &past, 501, sec(350)).await.1;
        assert_eq!(page(&room, &boss, Some(&cursor), 50).await.0, [new]);
        // 20 when the page names no number.
        let body = room.ok(&boss, "/admin/activity").await;
        assert_eq!(body["items"].as_array().unwrap().len(), 20);
    }

    /// A transaction that commits late, with the time of its beginning.
    #[tokio::test]
    async fn late_commit_is_not_skipped() {
        let (room, mut conn) = Room::new().await;
        let past = past(&mut conn).await;
        let boss = owner();
        let (_, start) = page(&room, &boss, None, 50).await;
        let mut slow = beside(&room.t).await;
        run(&mut slow, "begin").await;
        let late = audit(&mut slow, &past, sec(0)).await;
        let early = decision(&mut conn, &past, sec(1)).await;
        // 1 s: one is not committed yet, and the other is too young to be shown.
        room.later(1_000);
        let (items, cursor) = page(&room, &boss, Some(&start), 50).await;
        assert!(items.is_empty());
        run(&mut slow, "commit").await;
        // An entry is shown exactly 2 s after its time.
        room.later(999);
        let (items, cursor) = page(&room, &boss, Some(&cursor), 50).await;
        assert!(items.is_empty());
        room.later(1);
        let (items, cursor) = page(&room, &boss, Some(&cursor), 50).await;
        assert_eq!(items, [late.1]);
        room.later(1_000);
        let (items, cursor) = page(&room, &boss, Some(&cursor), 50).await;
        assert_eq!(items, [early.1]);

        // Much later than 2 s: each source has its own place, so an entry of a source whose
        // place is behind it still comes, though newer ones of another source were shown.
        room.later(60_000);
        let chapter = published(&mut conn, &past, 1, sec(0)).await;
        let (items, _) = page(&room, &boss, Some(&cursor), 50).await;
        assert_eq!(items, [chapter.1]);
    }

    #[tokio::test]
    async fn audit_rows_only_with_the_right() {
        let (room, mut conn) = Room::new().await;
        let past = past(&mut conn).await;
        let (_, start) = page(&room, &owner(), None, 50).await;
        let first = audit(&mut conn, &past, sec(0)).await.1;
        let shown = decision(&mut conn, &past, sec(1)).await.1;
        room.later(10_000);
        // Also with a cursor of somebody who has the right.
        let (items, cursor) = page(&room, &viewer(), Some(&start), 50).await;
        assert_eq!(items, [shown.clone()]);
        let newest = page(&room, &viewer(), None, 2).await.0;
        assert_eq!(newest.last(), Some(&shown));
        assert!(newest.iter().all(|item| item["source"] != "audit"));
        let (items, _) = page(&room, &owner(), Some(&start), 50).await;
        assert_eq!(items, [first, shown]);
        // Who gets the right in between sees what comes, not everything since the beginning.
        let next = audit(&mut conn, &past, sec(9)).await.1;
        room.later(10_000);
        let (items, _) = page(&room, &owner(), Some(&cursor), 50).await;
        assert_eq!(items, [next]);
    }

    /// What an entry names, for each kind of target, and what is not shown any more.
    #[tokio::test]
    async fn names_and_titles() {
        let (room, mut conn) = Room::new().await;
        let past = past(&mut conn).await;
        let (_, start) = page(&room, &owner(), None, 50).await;
        let of_story = published(&mut conn, &past, 1, sec(0)).await;
        let chapter_id = of_story.1["id"].as_str().unwrap().to_owned();
        let hidden = chapter(&mut conn, past.story, 2, "hidden", sec(0)).await;
        let hidden = hidden.to_string();
        let other = Uuid::now_v7().to_string();
        let person_id = past.chi.to_string();
        let mut entries = vec![of_story];
        for (target, title) in [
            (("chapter", chapter_id.as_str()), Some("Kiếm Tôn")),
            (("chapter", hidden.as_str()), Some("Kiếm Tôn")),
            (("comment", other.as_str()), None),
            (("user", person_id.as_str()), None),
            (("story", other.as_str()), None),
        ] {
            entries.push(decide(&mut conn, &past, sec(1), target, title).await);
        }
        room.later(5_000);
        let (items, _) = page(&room, &owner(), Some(&start), 50).await;
        assert_eq!(items, in_order(entries));

        // Who has left has no name any more, and no action has no actor.
        let ha = past.ha;
        run(
            &mut conn,
            &format!(
                "update identity.users set status = 'deleted', deleted_at = now()
                 where id = '{ha}';
                 update moderation.moderation_cases set decided_by = null
                 where target_type = 'comment'"
            ),
        )
        .await;
        let (items, _) = page(&room, &owner(), Some(&start), 50).await;
        let mut actors = BTreeMap::new();
        for item in &items {
            *actors.entry(item["actor"].to_string()).or_insert(0) += 1;
        }
        let wanted = [
            ("\"Bạn chi\"".to_owned(), 1),
            ("\"Tài khoản đã xóa\"".to_owned(), 4),
            ("null".to_owned(), 1),
        ];
        assert_eq!(actors, BTreeMap::from(wanted));
    }

    #[tokio::test]
    async fn refused_questions() {
        let (room, _conn) = Room::new().await;
        for (query, reason) in [
            ("limit=0", "too_small"),
            ("limit=51", "too_large"),
            ("limit=x", "invalid"),
            ("after=x", ""),
            // Readable, but no cursor of this list: `{}` in base64url.
            ("after=e30", ""),
        ] {
            let uri = format!("/admin/activity?{query}");
            let (status, body) = room.ask(Some(&owner()), &uri).await;
            assert_eq!(status, 422, "{query}: {body}");
            if reason.is_empty() {
                assert_eq!(body["error"]["code"], "pagination.bad_cursor", "{query}");
            } else {
                assert_eq!(body["error"]["code"], "console.bad_filter", "{query}");
                assert_eq!(body["error"]["fields"], json!({"limit": reason}));
            }
        }
        // On an empty site there is a cursor too.
        let (items, cursor) = page(&room, &owner(), None, 1).await;
        assert!(items.is_empty() && !cursor.is_empty());
    }

    /// Counts the statements that sqlx sends on this thread.
    #[derive(Clone, Default)]
    struct Statements(Arc<AtomicUsize>);

    impl tracing::Subscriber for Statements {
        fn enabled(&self, meta: &tracing::Metadata<'_>) -> bool {
            meta.target().starts_with("sqlx::query")
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, _: &tracing::Event<'_>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    #[tokio::test]
    async fn queries_do_not_grow_with_the_page() {
        let (room, mut conn) = Room::new().await;
        let past = past(&mut conn).await;
        let (_, start) = page(&room, &owner(), None, 50).await;
        for place in 1..=13 {
            let at = sec(i64::from(place));
            decision(&mut conn, &past, at).await;
            audit(&mut conn, &past, at).await;
            published(&mut conn, &past, place, at).await;
            joined(&mut conn, place, at).await;
        }
        room.later(60_000);
        let mut counts = Vec::new();
        for size in [4, 50] {
            let ear = Statements::default();
            let guard = tracing::subscriber::set_default(ear.clone());
            let (items, _) = page(&room, &owner(), Some(&start), size).await;
            drop(guard);
            assert_eq!(items.len(), usize::try_from(size).unwrap());
            counts.push(ear.0.load(Ordering::Relaxed));
        }
        assert!(counts[0] >= 4, "the ear hears: {counts:?}");
        assert!(counts[0] <= 12, "{counts:?}");
        assert_eq!(counts[0], counts[1]);
    }
}

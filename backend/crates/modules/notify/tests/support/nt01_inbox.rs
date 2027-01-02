//! Part `inbox`: the list, the number of the bell, marking as read, and the cleanup.
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this
//! file. CI installs it from `acceptance/packs/NT-01/`.

use std::time::Duration;

use kernel::{CommentId, StoryId, UserId};
use serde_json::{Value, json};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::support::{
    NOW, Pause, Random, Statements, World, accounts, break_table, chapter, ending, fine, in_time,
    marked, number, reader, run, story, until_blocked,
};

const CLEANUP: &str = "notify.cleanup";

/// One notice as it lies in the table.
struct Row {
    id: Uuid,
    at: OffsetDateTime,
    read_at: Option<OffsetDateTime>,
}

async fn store(w: &mut World, who: UserId, row: &Row, kind: &str, payload: Value) {
    sqlx::query(
        "insert into notify.notifications
             (id, user_id, kind, payload, group_key, read_at, created_at)
         values ($1, $2, $3, $4::text::jsonb, $5, $6, $7)",
    )
    .bind(row.id)
    .bind(who.as_uuid())
    .bind(kind)
    .bind(payload.to_string())
    .bind(format!("acc {}", row.id))
    .bind(row.read_at)
    .bind(row.at)
    .execute(&mut w.conn)
    .await
    .expect("a notice");
}

/// A message of the site that came `age` seconds before the test began. Its id.
async fn message(w: &mut World, who: UserId, age: i64) -> Uuid {
    let row = Row {
        id: Uuid::now_v7(),
        at: NOW - time::Duration::seconds(age),
        read_at: None,
    };
    store(w, who, &row, "system", json!({"text": "Bảo trì lúc 2 giờ"})).await;
    row.id
}

/// `count` unread messages at once.
async fn messages(w: &mut World, who: UserId, count: usize) {
    let sql = format!(
        "insert into notify.notifications (id, user_id, kind, payload, group_key, created_at)
         select gen_random_uuid(), '{who}', 'system', '{{\"text\": \"x\"}}',
             gen_random_uuid()::text, '2027-01-14 10:00Z'::timestamptz - n * interval '1 second'
         from generate_series(1, {count}) as n"
    );
    run(&mut w.conn, &sql).await;
}

async fn unread(w: &mut World, who: UserId) -> i64 {
    let sql = format!(
        "select count(*) from notify.notifications where user_id = '{who}' and read_at is null"
    );
    number(&mut w.conn, &sql).await
}

/// Id and time of reading of all notices, by id.
async fn marks(w: &mut World) -> Vec<(Uuid, Option<OffsetDateTime>)> {
    sqlx::query_as("select id, read_at from notify.notifications order by id")
        .fetch_all(&mut w.conn)
        .await
        .expect("the notices")
}

fn ids(page: &Value) -> Vec<String> {
    let lines = page["items"].as_array().expect("lines");
    lines
        .iter()
        .map(|line| line["id"].as_str().expect("an id").to_owned())
        .collect()
}

#[tokio::test]
async fn all_up_to_seen() {
    let mut w = World::new().await;
    let (binh, mai) = (reader(1), reader(2));
    accounts(&mut w.conn, &[binh, mai]).await;
    messages(&mut w, binh, 150).await;
    messages(&mut w, mai, 3).await;
    let foreign = message(&mut w, mai, 0).await;
    let page = w.page(binh, "").await;
    let seen = ids(&page);
    assert_eq!(seen.len(), 20);
    assert_eq!(w.bell(binh).await, json!({"count": 99}));

    // Ids of another reader, and ids that nobody has: the same answer, and nothing happens.
    let before = marks(&mut w).await;
    for id in [foreign, Uuid::now_v7()] {
        marked(w.read(binh, &json!({"upTo": id}).to_string())).await;
        marked(w.read(binh, &json!({"ids": [id]}).to_string())).await;
        assert!(marks(&mut w).await == before, "{id} changes something");
    }

    // A new one arrives after the page was read.
    let new = message(&mut w, binh, 0).await;
    marked(w.read(binh, &json!({"upTo": seen[0]}).to_string())).await;
    assert_eq!(unread(&mut w, binh).await, 1, "only the new one is unread");
    assert_eq!(unread(&mut w, mai).await, 4, "those of another reader");
    let page = w.page(binh, "").await;
    assert_eq!(ids(&page)[0], new.to_string());
    let states: Vec<&Value> = page["items"]
        .as_array()
        .expect("lines")
        .iter()
        .map(|line| &line["read"])
        .collect();
    assert_eq!(states[0], &json!(false));
    assert!(states[1..].iter().all(|read| **read == json!(true)));
    assert_eq!(w.bell(binh).await, json!({"count": 1}), "at once");

    // Single ones, one of them foreign, one twice.
    let body = json!({"ids": [new, foreign, new]}).to_string();
    marked(w.read(binh, &body)).await;
    assert_eq!(unread(&mut w, binh).await, 0);
    assert_eq!(unread(&mut w, mai).await, 4);
    assert_eq!(w.bell(binh).await, json!({"count": 0}), "at once");
}

/// The order is time and then id, in the list and in `upTo`, also when the ids say otherwise.
#[tokio::test]
async fn one_order_everywhere() {
    let mut random = Random::new();
    let mut w = World::new().await;
    let (binh, mai) = (reader(1), reader(2));
    let mut rows = Vec::new();
    for place in 0..60 {
        let row = Row {
            id: random.uuid(),
            at: NOW - time::Duration::hours(random.below(6) as i64),
            read_at: (place % 3 == 0).then_some(NOW - time::Duration::HOUR),
        };
        store(&mut w, binh, &row, "system", json!({"text": "x"})).await;
        rows.push(row);
        message(&mut w, mai, place * 600).await;
    }
    rows.sort_by_key(|row| std::cmp::Reverse((row.at, row.id)));
    let wanted: Vec<String> = rows.iter().map(|row| row.id.to_string()).collect();
    for (limit, pages) in [("", 3), ("&limit=1", 60), ("&limit=7", 9), ("&limit=50", 2)] {
        let (mut seen, mut cursor, mut count) = (Vec::new(), String::new(), 0);
        loop {
            let start = if cursor.is_empty() {
                String::new()
            } else {
                format!("&cursor={cursor}")
            };
            let page = w.page(binh, &format!("?a=b{limit}{start}")).await;
            seen.extend(ids(&page));
            count += 1;
            assert!(count <= pages, "{limit}: too many pages");
            match &page["nextCursor"] {
                Value::String(next) => cursor.clone_from(next),
                end => {
                    assert_eq!(end, &Value::Null);
                    break;
                }
            }
        }
        assert_eq!(count, pages, "{limit}: a full last page is the last");
        assert!(seen == wanted, "{limit}: not each line once, in order");
    }

    // The cursor of another reader shows only the own lines.
    let cursor = w.page(binh, "?limit=50").await["nextCursor"].clone();
    let cursor = cursor.as_str().expect("a cursor");
    let page = w.page(mai, &format!("?cursor={cursor}")).await;
    assert!(ids(&page).iter().all(|id| !wanted.contains(id)));

    for round in 0..25 {
        let place = random.below(rows.len());
        w.courier.clock.advance(Duration::from_secs(60));
        let now = NOW + time::Duration::minutes(round + 1);
        let body = json!({"upTo": rows[place].id}).to_string();
        marked(w.read(binh, &body)).await;
        for row in &mut rows[place..] {
            row.read_at = row.read_at.or(Some(now));
        }
        let seen = marks(&mut w).await;
        for row in &rows {
            let (_, read_at) = seen.iter().find(|(id, _)| *id == row.id).expect("a row");
            assert_eq!(*read_at, row.read_at, "round {round}, place {place}");
        }
        let left = rows.iter().filter(|row| row.read_at.is_none()).count();
        assert_eq!(w.fresh_bell(binh).await, json!({"count": left}));
        // Some become new again, so that every round has something to do.
        for row in &mut rows {
            if random.chance(30) {
                row.read_at = None;
                let sql = format!(
                    "update notify.notifications set read_at = null where id = '{}'",
                    row.id
                );
                run(&mut w.conn, &sql).await;
            }
        }
    }
    assert_eq!(unread(&mut w, mai).await, 60, "those of another reader");
}

/// What a line shows is looked up when it is read.
#[tokio::test]
async fn lines_are_looked_up() {
    let mut w = World::new().await;
    let binh = reader(1);
    accounts(&mut w.conn, &[binh]).await;
    let chi = w.chi;
    let mut stories = Vec::new();
    for title in ["Một", "zzAn", "zzXoa", "zzTuChoi"] {
        stories.push(story(&mut w.conn, chi, title).await);
    }
    chapter(&mut w.conn, stories[0], 41).await;
    let unknown = StoryId::new();
    let mut wanted = Vec::new();
    for (place, story) in stories.iter().chain([&unknown]).enumerate() {
        let row = Row {
            id: Uuid::now_v7(),
            at: NOW - time::Duration::minutes(place as i64),
            read_at: (place == 1).then_some(NOW),
        };
        let payload = json!({"storyId": story, "first": 41, "last": 50});
        store(&mut w, binh, &row, "new_chapters", payload).await;
        let time = ["10:00", "09:59", "09:58", "09:57", "09:56"][place];
        let time = format!("2027-01-15T{time}:00Z");
        wanted.push(json!({
            "id": row.id, "kind": "new_chapters", "at": time,
            "read": place == 1, "title": null, "path": null, "first": null, "last": null,
            "action": null, "text": null,
        }));
    }
    let text = "Bảo trì lúc 2 giờ <script>🐉";
    let row = Row {
        id: Uuid::now_v7(),
        at: NOW - time::Duration::hours(1),
        read_at: None,
    };
    store(&mut w, binh, &row, "system", json!({"text": text})).await;
    wanted.push(json!({
        "id": row.id, "kind": "system", "at": "2027-01-15T09:00:00Z", "read": false,
        "title": null, "path": null, "first": null, "last": null, "action": null, "text": text,
    }));
    let sql = format!(
        "update catalog.stories set review_state = 'hidden' where id = '{}';
         update catalog.stories set deleted_at = now() where id = '{}';
         update catalog.stories set review_state = 'rejected' where id = '{}'",
        stories[1], stories[2], stories[3]
    );
    run(&mut w.conn, &sql).await;

    for (title, slug) in [("Một", format!("s-{}", stories[0])), ("Hai", "hai".to_owned())] {
        let sql = format!(
            "update catalog.stories set title = '{title}', slug = '{slug}' where id = '{}'",
            stories[0]
        );
        run(&mut w.conn, &sql).await;
        wanted[0]["title"] = json!(title);
        wanted[0]["path"] = json!(format!("/truyen/{slug}/chuong-41"));
        (wanted[0]["first"], wanted[0]["last"]) = (json!(41), json!(50));
        let page = w.page(binh, "").await;
        assert_eq!(page, json!({"items": wanted, "nextCursor": null}));
        assert!(!page.to_string().contains("zz"), "a title leaks: {page}");
    }
    assert_eq!(
        w.fresh_bell(binh).await,
        json!({"count": 5}),
        "every unread line counts, also without a link"
    );

    // Shown again when the story is back.
    run(
        &mut w.conn,
        "update catalog.stories set review_state = 'approved'",
    )
    .await;
    let page = w.page(binh, "").await;
    assert_eq!(page["items"][1]["title"], "zzAn");
    assert_eq!(page["items"][2]["title"], Value::Null, "deleted for ever");
}

#[tokio::test]
async fn two_queries() {
    let mut w = World::new().await;
    let (binh, mai, chi) = (reader(1), reader(2), w.chi);
    for place in 0..50 {
        let story = story(&mut w.conn, chi, "Truyện").await;
        let row = |id: Uuid| Row {
            id,
            at: NOW - time::Duration::minutes(place),
            read_at: None,
        };
        let (kind, payload) = if place % 2 == 0 {
            let payload = json!({"storyId": story, "first": 1, "last": 2});
            ("new_chapters", payload)
        } else {
            let payload = json!({"action": "approve", "targetType": "story", "targetId": story,
                                 "reason": null});
            ("decision", payload)
        };
        store(&mut w, binh, &row(Uuid::now_v7()), kind, payload).await;
        let (target_type, target) = if place % 2 == 0 {
            let chapter = chapter(&mut w.conn, story, 1).await;
            ("chapter", chapter.as_uuid())
        } else {
            let id = CommentId::new();
            let sql = format!(
                "insert into community.comments (id, story_id, user_id, body)
                 values ('{id}', '{story}', '{mai}', 'Hay quá')"
            );
            run(&mut w.conn, &sql).await;
            ("comment", id.as_uuid())
        };
        let payload = json!({"action": "approve", "targetType": target_type, "targetId": target,
                             "reason": null});
        store(&mut w, mai, &row(Uuid::now_v7()), "decision", payload).await;
    }
    let counter = Statements::count(&mut w.conn).await;
    for limit in [1, 2, 50] {
        let page = w.page(binh, &format!("?limit={limit}")).await;
        assert_eq!(ids(&page).len(), limit);
        assert_eq!(counter.taken(), 2, "{limit} lines about stories");
    }
    for limit in [2, 50] {
        let page = w.page(mai, &format!("?limit={limit}")).await;
        assert_eq!(ids(&page).len(), limit);
        let lines = page["items"].as_array().expect("lines");
        assert!(lines.iter().all(|line| line["title"] == "Truyện"));
        assert_eq!(counter.taken(), 4, "{limit} lines, chapters and comments");
    }
    assert!(w.page(reader(3), "").await["items"] == json!([]));
    assert_eq!(counter.taken(), 1, "nothing to look up");
}

#[tokio::test]
async fn number_is_the_full_count() {
    let mut w = World::new().await;
    for (place, count) in [0, 1, 98, 99, 100, 150].into_iter().enumerate() {
        let who = reader(place);
        messages(&mut w, who, count).await;
        let shown = json!({"count": count.min(99)});
        assert_eq!(w.bell(who).await, shown, "{count} unread");
    }

    // For a short time the number is kept, for each reader alone.
    let (binh, mai) = (reader(10), reader(11));
    messages(&mut w, binh, 3).await;
    assert_eq!(w.bell(binh).await, json!({"count": 3}));
    messages(&mut w, binh, 2).await;
    messages(&mut w, mai, 1).await;
    let counter = Statements::count(&mut w.conn).await;
    assert_eq!(w.bell(binh).await, json!({"count": 3}), "kept for 15 s");
    assert_eq!(counter.taken(), 0, "the bell rings often");
    assert_eq!(w.bell(mai).await, json!({"count": 1}));
    assert_eq!(counter.taken(), 1);
    assert_eq!(w.fresh_bell(binh).await, json!({"count": 5}));
    drop(counter);

    // Marking changes the number at once, and only the own one.
    let page = w.page(binh, "?limit=2").await;
    messages(&mut w, mai, 1).await;
    marked(w.read(binh, &json!({"ids": ids(&page)}).to_string())).await;
    assert_eq!(w.bell(binh).await, json!({"count": 3}));
    assert_eq!(w.bell(mai).await, json!({"count": 1}), "still the kept one");
}

/// The bell asks while the mark is not committed: the old number must not stay.
#[tokio::test]
async fn number_beside_a_mark() {
    let mut w = World::new().await;
    let binh = reader(1);
    messages(&mut w, binh, 3).await;
    let newest = ids(&w.page(binh, "").await)[0].clone();
    let pause = Pause::at(&w.t, "after update", "notify.notifications").await;
    let marking = tokio::spawn(w.read(binh, &json!({"upTo": newest}).to_string()));
    until_blocked(&mut w.conn, 1).await;
    assert_eq!(w.bell(binh).await, json!({"count": 3}), "not marked yet");
    pause.end().await;
    let answer = crate::support::ended(marking).await;
    assert_eq!(answer.status, 204, "{}", answer.text);
    assert_eq!(w.bell(binh).await, json!({"count": 0}), "an old number");
}

#[tokio::test]
async fn refused_requests() {
    let mut w = World::new().await;
    let binh = reader(1);
    messages(&mut w, binh, 3).await;
    let own = ids(&w.page(binh, "").await)[0].clone();
    let many = |count: usize| -> Vec<Uuid> { (0..count).map(|_| Uuid::now_v7()).collect() };
    let before = marks(&mut w).await;
    for (body, field, word) in [
        (json!({}), "ids", "required"),
        (json!({"ids": null, "upTo": null}), "ids", "required"),
        (json!({"ids": []}), "ids", "required"),
        (json!({"ids": [], "upTo": own}), "upTo", "not_allowed"),
        (json!({"ids": [own], "upTo": own}), "upTo", "not_allowed"),
        (json!({"ids": many(101)}), "ids", "too_many"),
        (json!({"all": true}), "body", "invalid"),
        (json!({"upTo": own, "all": true}), "body", "invalid"),
        (json!({"upTo": "x"}), "body", "invalid"),
        (json!({"ids": [own, "x"]}), "body", "invalid"),
        (json!({"ids": own}), "body", "invalid"),
        (json!([]), "body", "invalid"),
    ] {
        let body = body.to_string();
        let seen = w.read(binh, &body).await.refusal();
        let wanted = (422, "notice.bad_request".to_owned(), json!({field: word}));
        assert_eq!(seen, wanted, "{body}");
    }
    for body in ["", "{", "upTo"] {
        let seen = w.read(binh, body).await.refusal();
        let wanted = json!({"body": "invalid"});
        assert_eq!(seen, (422, "notice.bad_request".to_owned(), wanted));
    }
    assert!(marks(&mut w).await == before, "a refusal changes something");
    let mut hundred = many(99);
    hundred.push(own.parse().expect("an id"));
    marked(w.read(binh, &json!({"ids": hundred}).to_string())).await;
    assert_eq!(unread(&mut w, binh).await, 2, "100 ids are fine");

    for (query, word) in [
        ("limit=0", "too_small"),
        ("limit=51", "too_large"),
        ("limit=99999999999999999999999", "too_large"),
        ("limit=", "invalid"),
        ("limit=-1", "invalid"),
        ("limit=1.5", "invalid"),
        ("limit=x&cursor=x", "invalid"),
    ] {
        let path = format!("/me/notifications?{query}");
        let seen = w.ask(Some(binh), "GET", &path, "").await.refusal();
        let wanted = (422, "notice.bad_filter".to_owned(), json!({"limit": word}));
        assert_eq!(seen, wanted, "{query}");
    }
    // `e30` is `{}`, `MQ` is `1`.
    for cursor in ["", "x", "e30", "MQ", "%3Cscript%3E"] {
        let path = format!("/me/notifications?cursor={cursor}");
        let (status, code, _) = w.ask(Some(binh), "GET", &path, "").await.refusal();
        let seen = (status, code.as_str());
        assert_eq!(seen, (422, "pagination.bad_cursor"), "{cursor}");
    }

    for (method, path, body) in [
        ("GET", "/me/notifications", ""),
        ("GET", "/me/notifications?limit=0", ""),
        ("GET", "/me/notifications/unread-count", ""),
        ("POST", "/me/notifications/read", "{"),
    ] {
        let (status, code, _) = w.ask(None, method, path, body).await.refusal();
        let seen = (status, code.as_str());
        assert_eq!(seen, (401, "auth.required"), "{method} {path}");
    }
    for code in ["notice.bad_request", "notice.bad_filter"] {
        assert!(w.courier.registry.error_codes().contains(&code), "{code}");
    }
}

#[tokio::test]
async fn cleanup_after_ninety_days() {
    let mut w = World::new().await;
    let binh = reader(1);
    let limit = NOW - time::Duration::days(90);
    let mut stays = Vec::new();
    for (at, old) in [
        (limit + time::Duration::DAY, false),
        (limit, false),
        (limit - time::Duration::MICROSECOND, true),
        (limit - time::Duration::DAY, true),
    ] {
        for read_at in [None, Some(NOW - time::Duration::HOUR)] {
            let id = Uuid::now_v7();
            let row = Row { id, at, read_at };
            store(&mut w, binh, &row, "system", json!({"text": "x"})).await;
            if !old {
                stays.push((id, read_at));
            }
        }
    }
    stays.sort();
    let sql = format!(
        "insert into notify.notifications (id, user_id, kind, payload, group_key, created_at)
         select gen_random_uuid(), '{binh}', 'system', '{{}}', 'old ' || n,
             '2026-01-01 00:00Z'
         from generate_series(1, 2500) as n;
         create table public.acc_gone (tx bigint not null, rows bigint not null);
         create function public.acc_count() returns trigger language plpgsql as $$ begin
             insert into public.acc_gone select txid_current(), count(*) from gone;
             return null; end $$;
         create trigger acc_count after delete on notify.notifications
             referencing old table as gone
             for each statement execute function public.acc_count()"
    );
    run(&mut w.conn, &sql).await;
    fine(in_time("the cleanup", w.courier.run(CLEANUP, 1, json!({}))).await);
    assert!(marks(&mut w).await == stays, "older than 90 days, no more");
    let sql = "select max(sum)::bigint from
                   (select sum(rows) as sum from public.acc_gone group by tx) as steps";
    let most = number(&mut w.conn, sql).await;
    assert!(most <= 1_000, "{most} rows in one transaction");
    let all = "select sum(rows)::bigint from public.acc_gone";
    assert_eq!(number(&mut w.conn, all).await, 2_504);
    fine(in_time("nothing to do", w.courier.run(CLEANUP, 2, json!({}))).await);
    assert!(marks(&mut w).await == stays);

    let planned = w.courier.registry.schedules();
    let planned: Vec<_> = planned.iter().filter(|plan| plan.kind == CLEANUP).collect();
    assert_eq!(planned.len(), 1, "every day, once");
    assert_eq!(planned[0].cron_utc, Some("10 20 * * *"));
    assert_eq!(planned[0].every, None);

    // A failure is tried again. Here the table of the count is the one that fails.
    message(&mut w, binh, 91 * 86_400).await;
    break_table(&mut w.conn, "public.acc_gone").await;
    let result = in_time("a broken run", w.courier.run(CLEANUP, 3, json!({}))).await;
    assert_eq!(ending(&result), "retry");
}

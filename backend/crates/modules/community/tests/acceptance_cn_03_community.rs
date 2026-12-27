//! Acceptance tests for CN-03 (followers, what other modules read about comments, a person
//! who leaves, event types).
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/CN-03/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` with a role that may create roles and databases.
#![allow(clippy::pedantic)]

#[path = "support/cn03_support.rs"]
mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::pin::Pin;
use std::time::Duration;

use community::api::testing::forget_user;
use community::api::{
    self, CommentForCase, CommentRef, CommentState, HiddenBy, MyCommunityState, events,
};
use kernel::{AppError, ChapterId, CommentId, Event, FixedClock, StoryId, Timestamp, UserId};
use platform::jobs::{JobContext, JobError, JobHandlerDef};
use platform::{ModuleDef, Registry, SubscriptionDef};
use serde_json::{Value, json};
use sqlx::{Connection, PgConnection};
use support::{ProductionDb, Random, Statements, delete_through_worker, run, tables_with, user};
use uuid::Uuid;

/// 2027-01-15T10:00:00Z
const NOW: i64 = 1_800_007_200;

fn clock() -> FixedClock {
    let now = time::OffsetDateTime::from_unix_timestamp(NOW).unwrap();
    FixedClock::new(Timestamp::from_offset(now))
}

mod followers {
    use super::*;

    #[derive(Clone, Copy, Debug)]
    enum Of {
        Story(StoryId),
        Author(UserId),
    }

    impl Of {
        async fn page(
            self,
            conn: &mut PgConnection,
            after: Option<UserId>,
            limit: u32,
        ) -> Vec<UserId> {
            let page: Result<Vec<UserId>, AppError> = match self {
                Self::Story(id) => api::story_followers(conn, id, after, limit).await,
                Self::Author(id) => api::author_followers(conn, id, after, limit).await,
            };
            page.unwrap_or_else(|e| panic!("{self:?} after {after:?}: {e:?}"))
        }

        async fn add(self, conn: &mut PgConnection, people: &[Uuid]) {
            let (table, column, id) = self.place();
            // The time says nothing about the order of the ids.
            let sql = format!(
                "insert into community.{table} (user_id, {column}, created_at)
                 select u, '{id}', timestamptz '2027-01-01 00:00Z' + random() * interval '9 days'
                 from unnest($1::uuid[]) u"
            );
            let done = sqlx::query(&sql).bind(people).execute(conn).await;
            assert_eq!(done.unwrap().rows_affected(), people.len() as u64);
        }

        async fn remove(self, conn: &mut PgConnection, person: Uuid) {
            let (table, column, id) = self.place();
            let sql = format!(
                "delete from community.{table} where user_id = '{person}' and {column} = '{id}'"
            );
            run(conn, &sql).await;
        }

        fn place(self) -> (&'static str, &'static str, Uuid) {
            match self {
                Self::Story(id) => ("story_follows", "story_id", id.as_uuid()),
                Self::Author(id) => ("author_follows", "author_id", id.as_uuid()),
            }
        }
    }

    #[tokio::test]
    async fn sorted_and_complete() {
        let db = ProductionDb::new().await;
        let mut conn = db.connect("vocuc_app").await;
        let mut random = Random::new();
        for (of, other) in [
            (Of::Story(StoryId::new()), Of::Story(StoryId::new())),
            (Of::Author(UserId::new()), Of::Author(UserId::new())),
        ] {
            // Nobody follows yet.
            assert!(of.page(&mut conn, None, 10).await.is_empty(), "{of:?}");
            let people: Vec<Uuid> = (0..2_500).map(|_| random.uuid()).collect();
            of.add(&mut conn, &people).await;
            // Some follow both; those who follow only the other one never appear.
            let strangers: Vec<Uuid> = (0..50).map(|_| random.uuid()).collect();
            other.add(&mut conn, &strangers).await;
            other.add(&mut conn, &people[..50]).await;

            for limit in [1_u32, 7, 1_000] {
                let mut there: BTreeSet<Uuid> = people.iter().copied().collect();
                let mut always = there.clone();
                let mut seen: Vec<UserId> = Vec::new();
                let mut pages = 0;
                loop {
                    let after = seen.last().copied();
                    let page = of.page(&mut conn, after, limit).await;
                    // Exactly the next ones of those who follow at this moment.
                    let next: Vec<Uuid> = there
                        .iter()
                        .filter(|id| after.is_none_or(|a| **id > a.as_uuid()))
                        .take(limit as usize)
                        .copied()
                        .collect();
                    let got: Vec<Uuid> = page.iter().map(UserId::as_uuid).collect();
                    assert_eq!(got, next, "{of:?}, limit {limit}, page {pages}");
                    if page.is_empty() {
                        break;
                    }
                    seen.extend(page);
                    pages += 1;
                    // Between the first pages one leaves who is already told, and somebody
                    // comes who is still ahead. Once it is the person of the cursor.
                    if pages <= 3 {
                        let place = if pages == 1 {
                            seen.len() - 1
                        } else {
                            random.below(seen.len())
                        };
                        let leaves = seen[place].as_uuid();
                        if there.remove(&leaves) {
                            of.remove(&mut conn, leaves).await;
                            always.remove(&leaves);
                        }
                        let last = seen[seen.len() - 1].as_uuid().as_u128();
                        let ahead = u128::from(random.next()) << 32;
                        let comes = Uuid::from_u128(last.saturating_add(ahead).saturating_add(1));
                        if there.insert(comes) {
                            of.add(&mut conn, &[comes]).await;
                        }
                    }
                }
                assert!(
                    seen.windows(2)
                        .all(|two| two[0].as_uuid() < two[1].as_uuid())
                );
                let told: BTreeSet<Uuid> = seen.iter().map(UserId::as_uuid).collect();
                assert!(always.is_subset(&told), "{of:?}: somebody was left out");

                // Back to the 2,500 for the next size.
                let (table, column, id) = of.place();
                let sql = format!("delete from community.{table} where {column} = '{id}'");
                run(&mut conn, &sql).await;
                of.add(&mut conn, &people).await;
            }
        }
        drop(conn);
        db.drop().await;
    }
}

/// One comment as the tables hold it. `place`: chapter and paragraph.
struct Row {
    id: CommentId,
    story: StoryId,
    place: Option<(ChapterId, &'static str)>,
    parent: Option<CommentId>,
    writer: UserId,
    owner: UserId,
    state: &'static str,
    body: &'static str,
}

async fn write(conn: &mut PgConnection, row: &Row) {
    sqlx::query(
        "insert into community.comments (id, story_id, chapter_id, paragraph_id, parent_id,
             user_id, story_author_id, state, body, hidden_by)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, case $8 when 'hidden' then 'staff' end)",
    )
    .bind(row.id)
    .bind(row.story)
    .bind(row.place.map(|(chapter, _)| chapter))
    .bind(
        row.place
            .map(|(_, paragraph)| paragraph)
            .filter(|p| !p.is_empty()),
    )
    .bind(row.parent)
    .bind(row.writer)
    .bind(row.owner)
    .bind(row.state)
    .bind(row.body)
    .execute(conn)
    .await
    .unwrap_or_else(|e| panic!("{}: {e}", row.body));
}

/// The numbers beside the comments, counted again from the comments themselves.
const RECOUNT: &str = "
    update community.comments p set reply_count = (select count(*) from community.comments r
        where r.parent_id = p.id and r.state = 'visible');
    delete from community.comment_counts;
    insert into community.comment_counts (chapter_id, paragraph_id, visible)
    select chapter_id, coalesce(paragraph_id, ''), count(*) from community.comments
    where state = 'visible' and chapter_id is not null group by 1, 2";

/// Every number that differs from a new count.
const WRONG: &str = "
    select 'replies of ' || p.id from community.comments p where p.reply_count <>
        (select count(*) from community.comments r where r.parent_id = p.id
            and r.state = 'visible')
    union all
    select concat_ws(' ', 'count of', chapter_id, paragraph_id)
    from (select chapter_id, coalesce(paragraph_id, '') as paragraph_id, count(*) as n
          from community.comments where state = 'visible' and chapter_id is not null
          group by 1, 2) c
    full join community.comment_counts k using (chapter_id, paragraph_id)
    where coalesce(c.n, 0) <> coalesce(k.visible, 0)";

mod comment_refs {
    use super::*;

    #[tokio::test]
    async fn only_visible_ones_show_body_and_author() {
        let db = ProductionDb::new().await;
        let mut conn = db.connect("vocuc_app").await;
        let (binh, chi) = (UserId::new(), UserId::new());
        let (story, chapter) = (StoryId::new(), ChapterId::new());
        let mut rows = Vec::new();
        for number in 0..30 {
            rows.push(Row {
                id: CommentId::new(),
                story,
                place: (number % 2 == 0).then_some((chapter, "p1")),
                parent: None,
                writer: binh,
                owner: chi,
                state: ["visible", "hidden", "deleted"][number % 3],
                body: "Hay quá <script>🐉",
            });
        }
        for row in &rows {
            write(&mut conn, row).await;
        }

        // In the order asked, one of them twice; an unknown one is left out.
        let mut ids: Vec<CommentId> = rows.iter().rev().map(|row| row.id).collect();
        ids.insert(3, CommentId::new());
        ids.push(rows[0].id);
        let counter = Statements::count(&mut conn).await;
        let refs: Vec<CommentRef> = api::comment_refs(&mut conn, &ids).await.unwrap();
        assert_eq!(counter.taken(), 1, "one query for all");
        assert!(api::comment_refs(&mut conn, &[]).await.unwrap().is_empty());
        drop(counter);

        let wanted: Vec<&Row> = rows.iter().rev().chain([&rows[0]]).collect();
        assert_eq!(refs.len(), wanted.len());
        for (seen, row) in refs.iter().zip(wanted) {
            assert_eq!((seen.id, seen.story), (row.id, story));
            assert_eq!(seen.chapter, row.place.map(|(chapter, _)| chapter));
            let (state, shown) = match row.state {
                "visible" => (CommentState::Visible, true),
                "hidden" => (CommentState::Hidden, false),
                _ => (CommentState::Deleted, false),
            };
            assert_eq!(seen.state, state);
            assert_eq!(seen.author, shown.then_some(binh), "{}", row.state);
            assert_eq!(seen.body.as_deref(), shown.then_some(row.body));
        }
        drop(conn);
        db.drop().await;
    }
}

mod comment_for_case {
    use super::*;

    async fn read(conn: &mut PgConnection, id: CommentId) -> CommentForCase {
        let found = api::comment_for_case(conn, id).await.unwrap();
        found.unwrap_or_else(|| panic!("{id} was not found"))
    }

    #[tokio::test]
    async fn text_and_version_of_every_state() {
        let db = ProductionDb::new().await;
        let mut conn = db.connect("vocuc_app").await;
        let (binh, chi) = (UserId::new(), UserId::new());
        let (story, chapter) = (StoryId::new(), ChapterId::new());
        let row = |place, body| Row {
            id: CommentId::new(),
            story,
            place,
            parent: None,
            writer: binh,
            owner: chi,
            state: "visible",
            body,
        };
        let other = row(None, "another one");
        let asked = row(Some((chapter, "p1")), "first");
        write(&mut conn, &other).await;
        write(&mut conn, &asked).await;
        let id = asked.id;

        let nobody = api::comment_for_case(&mut conn, CommentId::new()).await;
        assert_eq!(nobody.unwrap(), None, "an unknown id");
        assert_eq!(read(&mut conn, other.id).await.chapter, None);

        // One change after the other, and what a moderator reads after it.
        let (visible, hidden) = (CommentState::Visible, CommentState::Hidden);
        let (author, staff) = (Some(HiddenBy::Author), Some(HiddenBy::Staff));
        let mut before = read(&mut conn, id).await;
        let first = CommentForCase {
            id,
            story,
            chapter: Some(chapter),
            state: visible,
            author: Some(binh),
            body: Some("first".to_owned()),
            hidden_by: None,
            version: before.version.clone(),
        };
        assert_eq!(before, first, "as it was written");
        #[rustfmt::skip]
        let steps = [
            ("an edit", "body = 'second', edited_at = '2027-01-15 10:00:00.000001Z'",
             visible, Some("second"), None),
            ("an edit at the same time", "body = 'third'", visible, Some("third"), None),
            ("an edit to the text of before",
             "body = 'second', edited_at = '2027-01-15 10:00:00.000002Z'",
             visible, Some("second"), None),
            ("hidden by the author", "state = 'hidden', hidden_by = 'author'",
             hidden, Some("second"), author),
            ("restored", "state = 'visible', hidden_by = null", visible, Some("second"), None),
            ("hidden by staff", "state = 'hidden', hidden_by = 'staff'",
             hidden, Some("second"), staff),
            ("restored again", "state = 'visible', hidden_by = null",
             visible, Some("second"), None),
            // The text may still be in the row; nobody gets it.
            ("deleted", "state = 'deleted'", CommentState::Deleted, None, None),
        ];
        for (what, change, state, body, hidden_by) in steps {
            let sql = format!("update community.comments set {change} where id = '{id}'");
            run(&mut conn, &sql).await;
            let now = read(&mut conn, id).await;
            assert_ne!(now.version, before.version, "{what}: a new version");
            let wanted = CommentForCase {
                state,
                body: body.map(str::to_owned),
                hidden_by,
                version: now.version.clone(),
                ..first.clone()
            };
            assert_eq!(now, wanted, "{what}");

            // Nothing else makes a new version: numbers, other comments, who reads and where.
            let sql = format!(
                "update community.comments set reply_count = reply_count + 1 where id = '{id}';
                 update community.comments set body = body || '!', edited_at = now()
                     where id = '{}'",
                other.id
            );
            run(&mut conn, &sql).await;
            let mut elsewhere = db.connect("vocuc_app").await;
            run(&mut elsewhere, "set time zone 'Asia/Ho_Chi_Minh'").await;
            assert_eq!(read(&mut elsewhere, id).await, now, "{what}: read again");
            before = now;
        }

        // The writer has left: no text, no person.
        let sql = format!(
            "update community.comments set body = '', user_id = null where id = '{id}'"
        );
        run(&mut conn, &sql).await;
        let gone = read(&mut conn, id).await;
        assert_eq!(
            (gone.state, gone.author, gone.body),
            (CommentState::Deleted, None, None)
        );
        drop(conn);
        db.drop().await;
    }
}

mod my_state {
    use super::*;

    #[tokio::test]
    async fn follows_and_rating_of_this_reader_only() {
        let db = ProductionDb::new().await;
        let mut root = db.connect("vocuc_migrator").await;
        let (binh, mai) = (user(&mut root, "binh").await, user(&mut root, "mai").await);
        let (chi, dung) = (user(&mut root, "chi").await, user(&mut root, "dung").await);
        let (one, _) = support::story(&mut root, chi, "truyen-1").await;
        let (two, _) = support::story(&mut root, dung, "truyen-2").await;
        let sql = format!(
            "insert into community.story_follows (user_id, story_id) values ('{binh}', '{one}');
             insert into community.author_follows (user_id, author_id) values ('{binh}', '{dung}');
             insert into community.ratings (story_id, user_id, score)
                 values ('{two}', '{binh}', 1), ('{one}', '{mai}', 5)"
        );
        run(&mut root, &sql).await;

        let mut conn = db.connect("vocuc_app").await;
        for (who, story, following, following_author, my_rating) in [
            (binh, one, true, false, None),
            (binh, two, false, true, Some(1)),
            (mai, one, false, false, Some(5)),
            (mai, two, false, false, None),
            (binh, StoryId::new(), false, false, None),
        ] {
            let state = api::my_state(&mut conn, who, story).await.unwrap();
            let wanted = MyCommunityState {
                following,
                following_author,
                my_rating,
            };
            assert_eq!(state, wanted, "{who} {story}");
        }
        drop((root, conn));
        db.drop().await;
    }
}

mod user_deleted {
    use super::*;

    fn ignore(
        _: JobContext,
        _: Value,
    ) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
        Box::pin(async { Ok(()) })
    }

    const fn listen(event_kind: &'static str) -> SubscriptionDef {
        SubscriptionDef {
            event_kind,
            handler_kind: "acc.listen",
        }
    }

    /// Stands for the modules that count: it hears every event of community.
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
            listen("community.followed.v1"),
            listen("community.rating_changed.v1"),
        ],
        schedules: &[],
        error_codes: &[],
        background: &[],
    };

    /// One event as text, its fields in the order of the alphabet.
    fn line(kind: &str, data: Value) -> String {
        let fields: BTreeMap<String, Value> = serde_json::from_value(data).unwrap();
        format!("{kind} {}", serde_json::to_string(&fields).unwrap())
    }

    /// The events that were sent, sorted.
    async fn sent(conn: &mut PgConnection) -> Vec<String> {
        let jobs: Vec<String> = sqlx::query_scalar(
            "select (payload->>'event') || ' ' || (payload->'data')::text
             from platform.jobs where kind = 'acc.listen'",
        )
        .fetch_all(conn)
        .await
        .unwrap();
        let mut events: Vec<String> = jobs
            .iter()
            .map(|job| {
                let (kind, data) = job.split_once(' ').unwrap();
                line(kind, serde_json::from_str(data).unwrap())
            })
            .collect();
        events.sort();
        events
    }

    /// Each of these events was sent once, and no other one.
    async fn heard(conn: &mut PgConnection, wanted: &[String]) {
        let events = sent(conn).await;
        for event in wanted {
            let times = events.iter().filter(|e| *e == event).count();
            assert_eq!(times, 1, "how often was it sent: {event}");
        }
        assert_eq!(events.len(), wanted.len(), "more than wanted: {events:?}");
    }

    async fn text(conn: &mut PgConnection, sql: &str) -> Vec<String> {
        sqlx::query_scalar(sql)
            .fetch_all(conn)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"))
    }

    struct World {
        lan: UserId,
        comments: Vec<Row>,
        /// What the counting modules must hear when Lan leaves.
        events: Vec<String>,
    }

    /// Lan writes, rates, follows, and has a story of their own on which others comment.
    async fn world(conn: &mut PgConnection, name: &str) -> World {
        let lan = user(conn, &format!("lan{name}")).await;
        let binh = user(conn, &format!("binh{name}")).await;
        let chi = user(conn, &format!("chi{name}")).await;
        let (of_chi, chapter) = support::story(conn, chi, &format!("chi{name}")).await;
        let (of_lan, own) = support::story(conn, lan, &format!("lan{name}")).await;
        let row = |place, parent, writer, state, body| Row {
            id: CommentId::new(),
            story: of_chi,
            place,
            parent,
            writer,
            owner: chi,
            state,
            body,
        };
        let there = Some((chapter, "p1"));
        let shell = row(there, None, lan, "visible", "LAN: with a reply");
        let others = row(there, None, binh, "visible", "binh: with two replies");
        let mut comments = vec![
            row(there, Some(shell.id), binh, "visible", "binh: a reply"),
            row(there, None, lan, "visible", "LAN: without a reply"),
            row(there, Some(others.id), lan, "visible", "LAN: a reply"),
            row(
                there,
                Some(others.id),
                binh,
                "visible",
                "binh: another reply",
            ),
            row(
                Some((chapter, "")),
                None,
                lan,
                "visible",
                "LAN: on the chapter",
            ),
            row(None, None, lan, "visible", "LAN: on the story"),
            row(there, None, lan, "hidden", "LAN: hidden by staff"),
            row(there, None, lan, "deleted", "LAN: deleted before"),
        ];
        comments.insert(0, shell);
        comments.insert(0, others);
        comments.push(Row {
            story: of_lan,
            place: Some((own, "p1")),
            owner: lan,
            ..row(None, None, binh, "visible", "binh: on the story of Lan")
        });
        for comment in &comments {
            write(conn, comment).await;
        }
        run(conn, RECOUNT).await;
        let sql = format!(
            "insert into community.ratings (story_id, user_id, score)
                 values ('{of_chi}', '{lan}', 4), ('{of_chi}', '{binh}', 5);
             insert into community.story_follows (user_id, story_id)
                 values ('{lan}', '{of_chi}'), ('{binh}', '{of_chi}'), ('{binh}', '{of_lan}');
             insert into community.author_follows (user_id, author_id)
                 values ('{lan}', '{chi}'), ('{binh}', '{chi}'), ('{binh}', '{lan}');
             insert into community.first_votes (user_id, story_id, kind)
                 values ('{lan}', '{of_chi}', 'comment'), ('{lan}', '{of_chi}', 'follow'),
                        ('{binh}', '{of_chi}', 'rating')"
        );
        run(conn, &sql).await;

        let mut events = vec![
            line(
                "community.rating_changed.v1",
                json!({"storyId": of_chi, "userId": lan, "old": 4, "new": null, "first": false}),
            ),
            line(
                "community.followed.v1",
                json!({"targetType": "story", "targetId": of_chi, "userId": lan,
                       "followed": false, "first": false}),
            ),
            line(
                "community.followed.v1",
                json!({"targetType": "author", "targetId": chi, "userId": lan,
                       "followed": false, "first": false}),
            ),
        ];
        for row in &comments {
            if row.writer == lan && row.state == "visible" {
                let paragraph = row.place.map(|(_, p)| p).filter(|p| !p.is_empty());
                let data = json!({
                    "commentId": row.id, "storyId": row.story,
                    "chapterId": row.place.map(|(chapter, _)| chapter),
                    "paragraphId": paragraph, "visible": false,
                });
                events.push(line("community.comment_visibility.v1", data));
            }
        }
        events.sort();
        assert_eq!(events.len(), 8);
        World {
            lan,
            comments,
            events,
        }
    }

    /// Everything but the comments of Lan is as before, and nothing of Lan is left.
    async fn check(conn: &mut PgConnection, world: &World) {
        for trace in [world.lan.to_string(), "LAN:".to_owned()] {
            let found = tables_with(conn, "community", &trace).await;
            assert!(found.is_empty(), "{trace} is still in {found:?}");
        }
        for row in &world.comments {
            let now: Option<(String, String, Option<Uuid>)> = sqlx::query_as(
                "select state::text, body, user_id from community.comments where id = $1",
            )
            .bind(row.id)
            .fetch_optional(&mut *conn)
            .await
            .unwrap();
            if row.writer != world.lan {
                let same = (
                    row.state.to_owned(),
                    row.body.to_owned(),
                    Some(row.writer.as_uuid()),
                );
                assert_eq!(now, Some(same), "{}", row.body);
            } else if row.body == "LAN: with a reply" {
                let shell = ("deleted".to_owned(), String::new(), None);
                assert_eq!(now, Some(shell), "it stays as a shell for the reply");
            } else if let Some((state, body, writer)) = now {
                let gone = (state.as_str(), body.as_str(), writer);
                assert_eq!(gone, ("deleted", "", None), "{}", row.body);
            }
        }
        assert_eq!(text(conn, WRONG).await, Vec::<String>::new());
    }

    /// All that belongs to others, to see that nobody else loses something.
    const OTHERS: &str = "
        select concat_ws(' ', 'rating', user_id, story_id, score) from community.ratings
        union all select concat_ws(' ', 'story', user_id, story_id) from community.story_follows
        union all select concat_ws(' ', 'author', user_id, author_id) from community.author_follows
        union all select concat_ws(' ', 'vote', user_id, story_id, kind) from community.first_votes
        order by 1";

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn nothing_is_left_and_counts_agree() {
        let db = ProductionDb::new().await;
        let mut root = db.connect("vocuc_migrator").await;
        let lan = world(&mut root, "1").await;
        let mai = world(&mut root, "2").await;
        assert_eq!(text(&mut root, WRONG).await, Vec::<String>::new());
        assert!(!tables_with(&mut root, "community", "LAN:").await.is_empty());
        let before = text(&mut root, OTHERS).await;

        // Rolled back: as if nothing had happened, and nobody has heard of it.
        let mut conn = db.connect("vocuc_app").await;
        let registry = Registry::build(&[LISTENER]).unwrap();
        let mut tx = conn.begin().await.unwrap();
        forget_user(&mut tx, &registry, &clock(), lan.lan)
            .await
            .unwrap();
        heard(&mut tx, &lan.events).await;
        tx.rollback().await.unwrap();
        assert!(sent(&mut root).await.is_empty());
        assert_eq!(text(&mut root, OTHERS).await, before);

        // Twice, as an event may come twice: each fact is told once. Lan of the second
        // world still shares the word "LAN:", so that world is emptied by the worker first.
        let app = db.app().await;
        let mut parts = vec![api::module()];
        parts.extend_from_slice(api::PARTS);
        delete_through_worker(&app, &parts, mai.lan).await;
        for _ in 0..2 {
            let mut tx = conn.begin().await.unwrap();
            forget_user(&mut tx, &registry, &clock(), lan.lan)
                .await
                .unwrap();
            tx.commit().await.unwrap();
            heard(&mut root, &lan.events).await;
            check(&mut root, &lan).await;
            check(&mut root, &mai).await;
        }
        let mut after = before;
        for gone in [lan.lan, mai.lan] {
            after.retain(|row| !row.contains(&gone.to_string()));
        }
        assert_eq!(
            text(&mut root, OTHERS).await,
            after,
            "nobody else loses a thing"
        );

        app.pool().close().await;
        drop((root, conn));
        db.drop().await;
    }
}

mod event_types {
    use super::*;

    const STORY: &str = "0193f2a0-0000-7000-8000-000000000001";
    const CHAPTER: &str = "0193f2a0-0000-7000-8000-000000000002";
    const COMMENT: &str = "0193f2a0-0000-7000-8000-000000000004";
    const PARENT: &str = "0193f2a0-0000-7000-8000-000000000005";
    const USER: &str = "0193f2a0-0000-7000-8000-000000000006";

    /// The file of the event holds exactly this, and the type reads and writes it unchanged.
    fn golden<E: Event>(kind: &str, wanted: &Value, optional: &[&str]) {
        assert_eq!(E::KIND, kind);
        let path = support::repo_root().join(format!("backend/contracts/events/{kind}.json"));
        let file =
            std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let file: Value = serde_json::from_str(&file).expect("JSON");
        assert_eq!(&file, wanted, "{kind}.json");
        let fields: BTreeMap<String, Value> = serde_json::from_value(file.clone()).unwrap();
        let event: E = serde_json::from_value(file).unwrap_or_else(|e| panic!("{kind}: {e}"));
        assert_eq!(&serde_json::to_value(&event).unwrap(), wanted, "{kind}");
        for name in fields.keys() {
            // Without a value it is written as null; a field that must be there is asked for.
            let mut empty = wanted.clone();
            empty[name] = Value::Null;
            let read = serde_json::from_value::<E>(empty.clone());
            assert_eq!(
                read.is_ok(),
                optional.contains(&name.as_str()),
                "{kind} {name}"
            );
            if let Ok(event) = read {
                assert_eq!(
                    serde_json::to_value(&event).unwrap(),
                    empty,
                    "{kind} {name}"
                );
            }
        }
    }

    #[test]
    fn golden_files() {
        assert!(
            support::repo_root()
                .join("backend/contracts/events")
                .is_dir()
        );
        golden::<events::CommentCreatedV1>(
            "community.comment_created.v1",
            &json!({"commentId": COMMENT, "storyId": STORY, "chapterId": CHAPTER,
                    "paragraphId": "p1", "parentId": PARENT, "authorId": USER,
                    "isAuthorReply": false, "first": true}),
            &["chapterId", "paragraphId", "parentId"],
        );
        golden::<events::CommentVisibilityV1>(
            "community.comment_visibility.v1",
            &json!({"commentId": COMMENT, "storyId": STORY, "chapterId": CHAPTER,
                    "paragraphId": "p1", "visible": false}),
            &["chapterId", "paragraphId"],
        );
        golden::<events::FollowedV1>(
            "community.followed.v1",
            &json!({"targetType": "story", "targetId": STORY, "userId": USER,
                    "followed": true, "first": true}),
            &[],
        );
        golden::<events::RatingChangedV1>(
            "community.rating_changed.v1",
            &json!({"storyId": STORY, "userId": USER, "old": 3, "new": 5, "first": false}),
            &["old", "new"],
        );
    }
}

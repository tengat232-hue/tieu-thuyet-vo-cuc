//! Part `visibility`: hide, restore, take down.
//!
//! PROTECTED: a module branch must not change this file.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::Request;
use catalog::api::{self, ContentRef, NewStory, hide, restore, takedown};
use http_body_util::BodyExt;
use kernel::{
    AppError, BlockDocument, Ctx, FixedClock, ParagraphId, RequestId, StoryId, Timestamp,
};
use platform::{AppState, Config, Ports};
use serde_json::{Value, json};
use sqlx::{Connection, PgConnection};
use tokio::sync::Barrier;
use tokio::time::timeout;
use tower::ServiceExt;
use uuid::Uuid;

use crate::support::{
    DAY_ONE, LIMIT, Story, World, a_run, an, author, blocked, count_again, cover, everything,
    fill_search, genres, ha, modules, picture, search_rows, search_rows_must_be, story, tag, tags,
};

const REASON: &str = "Vi phạm quy định đăng truyện";
const LEGAL: &str = "Khiếu nại bản quyền số 12";

fn refused<T: std::fmt::Debug>(result: Result<T, AppError>, status: u16, code: &str, what: &str) {
    let e = result.expect_err(what);
    assert_eq!((e.status, e.code), (status, code), "{what}");
}

/// What a moderator does to one story or chapter.
#[derive(Debug, Clone, Copy)]
enum Step {
    Hide,
    TakeDown,
}

async fn step(conn: &mut PgConnection, step: Step, target: ContentRef) -> Result<(), AppError> {
    match step {
        Step::Hide => hide(conn, &ha(), target, REASON).await,
        // No story here has a cover, so no other story can lose one.
        Step::TakeDown => takedown(conn, &an(), target, LEGAL)
            .await
            .map(|lost| assert_eq!(lost, [], "{target:?}")),
    }
}

async fn state_of(conn: &mut PgConnection, target: ContentRef) -> String {
    let (sql, id) = match target {
        ContentRef::Story(id) => (
            "select review_state::text from catalog.stories where id = $1",
            id.as_uuid(),
        ),
        ContentRef::Chapter(id) => (
            "select state::text from catalog.chapters where id = $1",
            id.as_uuid(),
        ),
    };
    sqlx::query_scalar(sql)
        .bind(id)
        .fetch_one(conn)
        .await
        .expect("a state")
}

/// The database keeps the state before, the reason and the takedown.
async fn kept(conn: &mut PgConnection, target: ContentRef) -> (Option<String>, String, bool) {
    let (table, id) = match target {
        ContentRef::Story(id) => ("stories", id.as_uuid()),
        ContentRef::Chapter(id) => ("chapters", id.as_uuid()),
    };
    sqlx::query_as(&format!(
        "select hidden_from::text, coalesce(hidden_reason, ''), taken_down
         from catalog.{table} where id = $1"
    ))
    .bind(id)
    .fetch_one(conn)
    .await
    .expect("what is kept")
}

#[tokio::test]
async fn roundtrip_all_states() {
    use Step::{Hide, TakeDown};
    #[rustfmt::skip]
    const WAYS: [&[Step]; 6] = [
        &[Hide],
        &[Hide, Hide],
        &[TakeDown],
        &[Hide, TakeDown],
        &[TakeDown, Hide],
        &[TakeDown, TakeDown],
    ];
    let world = World::new().await;
    let mut conn = world.conn().await;
    let chi = author(&mut conn, "chi", "Mộc Lan").await;
    let mut targets: Vec<(String, ContentRef)> = Vec::new();
    for state in ["draft", "pending_review", "approved", "rejected"] {
        for chapters in [&["published", "draft"][..], &["draft"], &[]] {
            let title = format!("Truyện {} {}", state.replace('_', " "), chapters.len());
            let made = story(&mut conn, chi, &title, state, chapters).await;
            targets.push((title, ContentRef::Story(made.id)));
        }
    }
    let states = ["draft", "published", "scheduled", "published", "published"];
    for parent in ["approved", "hidden"] {
        let title = format!("Truyện mẹ {parent}");
        let made = story(&mut conn, chi, &title, parent, &states).await;
        for (state, chapter) in states.iter().zip(&made.chapters) {
            targets.push((format!("{title}, {state}"), ContentRef::Chapter(*chapter)));
        }
    }
    fill_search(&mut conn).await;

    for (name, target) in targets {
        let before = everything(&mut conn, false).await;
        let old_state = state_of(&mut conn, target).await;
        let jobs = everything(&mut conn, true).await;
        let refusal = restore(&mut conn, &an(), target).await;
        refused(refusal, 409, "story.invalid_transition", &name);
        assert_eq!(everything(&mut conn, true).await, jobs, "{name}: restore");
        for way in WAYS {
            let what = format!("{name}, {way:?}");
            let mut legal = false;
            for (place, next) in way.iter().enumerate() {
                let at_the_time = everything(&mut conn, true).await;
                let done = step(&mut conn, *next, target).await;
                done.unwrap_or_else(|e| panic!("{what}, step {place}: {e:?}"));
                // A second hide changes nothing at all, and neither does a second takedown.
                let becomes_legal = matches!(next, TakeDown) && !legal;
                if place > 0 && !becomes_legal {
                    let now = everything(&mut conn, true).await;
                    assert_eq!(now, at_the_time, "{what}: step {place}");
                }
                legal |= becomes_legal;
                assert_eq!(state_of(&mut conn, target).await, "hidden", "{what}");
                let reason = if legal { LEGAL } else { REASON };
                let kept = kept(&mut conn, target).await;
                let expected = (Some(old_state.clone()), reason.to_owned(), legal);
                assert_eq!(kept, expected, "{what}, step {place}");
            }
            if legal {
                let hidden = everything(&mut conn, true).await;
                let refusal = restore(&mut conn, &ha(), target).await;
                refused(refusal, 403, "auth.forbidden", &what);
                let now = everything(&mut conn, true).await;
                assert_eq!(now, hidden, "{what}: a refused restore");
            }
            let by = if legal { an() } else { ha() };
            let done = restore(&mut conn, &by, target).await;
            done.unwrap_or_else(|e| panic!("{what}, restore: {e:?}"));
            assert_eq!(everything(&mut conn, false).await, before, "{what}");
        }
    }
}

#[tokio::test]
async fn refused_changes_nothing() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    let chi = author(&mut conn, "chi", "Mộc Lan").await;
    let gone = story(&mut conn, chi, "Truyện đã xóa", "deleted", &["published"]).await;
    let open = story(
        &mut conn,
        chi,
        "Truyện còn",
        "approved",
        &["published", "deleted"],
    )
    .await;
    let unknown = StoryId::new();
    let before = everything(&mut conn, true).await;
    for (target, status, code) in [
        (ContentRef::Story(gone.id), 409, "story.invalid_transition"),
        (
            ContentRef::Chapter(open.chapters[1]),
            409,
            "story.invalid_transition",
        ),
        (ContentRef::Story(unknown), 404, "catalog.story_not_found"),
        (
            ContentRef::Chapter(kernel::ChapterId::new()),
            404,
            "catalog.chapter_not_found",
        ),
    ] {
        let what = format!("{target:?}");
        refused(
            hide(&mut conn, &an(), target, REASON).await,
            status,
            code,
            &what,
        );
        refused(restore(&mut conn, &an(), target).await, status, code, &what);
        let result = takedown(&mut conn, &an(), target, LEGAL).await;
        refused(result, status, code, &what);
    }
    // A takedown needs `content.takedown`.
    for target in [
        ContentRef::Story(open.id),
        ContentRef::Chapter(open.chapters[0]),
    ] {
        let result = takedown(&mut conn, &ha(), target, LEGAL).await;
        refused(result, 403, "auth.forbidden", "ha takes down");
    }
    assert_eq!(everything(&mut conn, true).await, before);
    takedown(&mut conn, &an(), ContentRef::Story(open.id), LEGAL)
        .await
        .expect("an may");
}

/// The author cannot get the address back, whatever they do with the story.
#[tokio::test]
async fn takedown_keeps_the_address() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    let chi = author(&mut conn, "chi", "Mộc Lan").await;
    let made = story(&mut conn, chi, "Kiếm Tôn", "approved", &["published"]).await;
    let target = ContentRef::Story(made.id);
    takedown(&mut conn, &an(), target, LEGAL)
        .await
        .expect("down");
    for state in ["hidden", "deleted"] {
        sqlx::query(
            "update catalog.stories set review_state = $2::text::catalog.review_state,
                    deleted_at = case when $2 = 'deleted' then now() end where id = $1",
        )
        .bind(made.id.as_uuid())
        .bind(state)
        .execute(&mut *conn)
        .await
        .expect("the author deletes");
        let mut tx = conn.begin().await.expect("begin");
        let again = NewStory {
            slug: None,
            title: "Kiếm Tôn".to_owned(),
            pen_name: "Mộc Lan".to_owned(),
            synopsis: String::new(),
        };
        let text = BlockDocument::from_plain_text("Trời vừa sáng.", || ParagraphId::new("p1"));
        let result = api::add_story(&mut tx, &an(), &world.registry, again, "Mở đầu", text).await;
        let e = result.expect_err("the address is taken");
        assert_eq!((e.status, e.code), (409, "catalog.slug_taken"), "{state}");
        tx.rollback().await.expect("rollback");
    }
    let result = restore(&mut conn, &an(), target).await;
    refused(result, 409, "story.invalid_transition", "deleted meanwhile");
}

#[tokio::test]
async fn takedown_blocks_the_cover() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    let chi = author(&mut conn, "chi", "Mộc Lan").await;
    let dung = author(&mut conn, "dung", "Dũng").await;
    let one = story(&mut conn, chi, "Kiếm Tôn", "approved", &["published"]).await;
    let two = story(&mut conn, chi, "Đao Khách", "approved", &["published"]).await;
    let three = story(&mut conn, dung, "Thương Vương", "approved", &["published"]).await;
    let four = story(&mut conn, dung, "Cung Thủ", "approved", &["published"]).await;
    // One and two share the picture, three has the same content in a file of its own.
    let shared = picture(&mut conn, chi, 7).await;
    let copy = picture(&mut conn, dung, 7).await;
    let other = picture(&mut conn, dung, 8).await;
    cover(&mut conn, chi, one.id, shared).await;
    cover(&mut conn, chi, two.id, shared).await;
    cover(&mut conn, dung, three.id, copy).await;
    cover(&mut conn, dung, four.id, other).await;
    fill_search(&mut conn).await;
    let before = everything(&mut conn, false).await;
    let (first, second) = (ContentRef::Story(one.id), ContentRef::Story(two.id));

    hide(&mut conn, &ha(), first, REASON).await.expect("hide");
    assert_eq!(blocked(&mut conn).await, [0; 0], "hide leaves the cover");
    let chapter = ContentRef::Chapter(two.chapters[0]);
    let lost = takedown(&mut conn, &an(), chapter, LEGAL).await;
    assert_eq!(lost.unwrap(), [], "a chapter has no cover");
    assert_eq!(blocked(&mut conn).await, [0; 0], "the text of a chapter");
    restore(&mut conn, &an(), chapter).await.expect("restore");
    world.work().await;
    world.site.runs();

    // The answer names the other stories that lose their cover, and only them.
    let lost = takedown(&mut conn, &an(), first, LEGAL).await;
    let mut lost = lost.expect("down");
    lost.sort_by_key(StoryId::as_uuid);
    let mut others = [two.id, three.id];
    others.sort_by_key(StoryId::as_uuid);
    assert_eq!(lost, others, "not the story itself, not four");
    let again = takedown(&mut conn, &an(), first, LEGAL).await;
    assert_eq!(again.unwrap(), [], "nothing changes, nobody loses a cover");
    assert_eq!(blocked(&mut conn).await, [7]);
    world.work().await;
    let runs = world.site.runs();
    for (lost, handle) in [(&two, "chi"), (&three, "dung")] {
        let paths = [
            format!("/truyen/{}", lost.slug),
            format!("/tac-gia/{handle}"),
        ];
        let run = a_run(&[format!("story:{}", lost.id)], &paths);
        assert!(
            runs.contains(&run),
            "{} loses its cover: {runs:?}",
            lost.slug
        );
    }
    let foreign = format!("story:{}", four.id);
    assert!(!runs.iter().any(|run| run.tags.contains(&foreign)));

    // Refused: the picture stays blocked.
    let result = restore(&mut conn, &ha(), first).await;
    refused(result, 403, "auth.forbidden", "ha restores");
    assert_eq!(blocked(&mut conn).await, [7]);
    // As long as one story with this picture is taken down, it stays blocked.
    let lost = takedown(&mut conn, &an(), second, LEGAL).await;
    assert_eq!(lost.unwrap(), [], "the picture was blocked already");
    restore(&mut conn, &an(), first).await.expect("restore one");
    assert_eq!(blocked(&mut conn).await, [7], "two is still taken down");
    world.work().await;
    world.site.runs();
    restore(&mut conn, &an(), second)
        .await
        .expect("restore two");
    assert_eq!(blocked(&mut conn).await, [0; 0]);
    assert_eq!(everything(&mut conn, false).await, before);
    world.work().await;
    let runs = world.site.runs();
    let back = format!("story:{}", three.id);
    let found = runs.iter().any(|run| run.tags.contains(&back));
    assert!(found, "the cover of three is back: {runs:?}");
    let alone = ContentRef::Story(four.id);
    let lost = takedown(&mut conn, &an(), alone, LEGAL).await;
    assert_eq!(lost.unwrap(), [], "nobody else has this picture");
    assert_eq!(blocked(&mut conn).await, [8]);
}

#[tokio::test]
async fn one_transaction() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    let chi = author(&mut conn, "chi", "Mộc Lan").await;
    let states = ["published", "published"];
    let made = story(&mut conn, chi, "Kiếm Tôn", "approved", &states).await;
    let shared = picture(&mut conn, chi, 7).await;
    cover(&mut conn, chi, made.id, shared).await;
    fill_search(&mut conn).await;
    let (target, chapter) = (
        ContentRef::Story(made.id),
        ContentRef::Chapter(made.chapters[0]),
    );
    let before = everything(&mut conn, true).await;
    for (step, target) in [
        (Step::Hide, target),
        (Step::Hide, chapter),
        (Step::TakeDown, target),
        (Step::TakeDown, chapter),
    ] {
        let mut tx = conn.begin().await.expect("begin");
        self::step(&mut tx, step, target).await.expect("a change");
        assert_ne!(everything(&mut tx, true).await, before);
        // Nobody else sees a part of it before the commit.
        let mut reader = world.conn().await;
        assert_eq!(everything(&mut reader, true).await, before);
        tx.rollback().await.expect("rollback");
        assert_eq!(everything(&mut conn, true).await, before, "{target:?}");
    }
    takedown(&mut conn, &an(), target, LEGAL)
        .await
        .expect("down");
    world.work().await;
    let down = everything(&mut conn, true).await;
    let mut tx = conn.begin().await.expect("begin");
    restore(&mut tx, &an(), target).await.expect("restore");
    let jobs = "select count(*) from platform.jobs where finished_at is null
                and dedupe_key like 'merged:%'";
    let asked: i64 = sqlx::query_scalar(jobs).fetch_one(&mut *tx).await.unwrap();
    assert!(asked > 0, "restore asks for the refresh itself");
    tx.rollback().await.expect("rollback");
    assert_eq!(everything(&mut conn, true).await, down, "restore");
}

#[tokio::test]
async fn counters_and_search_row() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    let chi = author(&mut conn, "chi", "Mộc Lan").await;
    let states = ["published", "published", "draft", "published"];
    let made = story(&mut conn, chi, "Kiếm Tôn", "approved", &states).await;
    let words = [
        tag(&mut conn, "Trọng Sinh").await,
        tag(&mut conn, "Báo thù").await,
    ];
    tags(&mut conn, made.id, &words).await;
    let other = story(&mut conn, chi, "Đao Khách", "approved", &["published"]).await;
    fill_search(&mut conn).await;
    // The last chapter goes first, so the time of the last chapter goes back each time.
    let order = [3, 1, 0];
    let mut counted = Vec::new();
    for place in order {
        counted.push(counters(&mut conn, made.id).await);
        let target = ContentRef::Chapter(made.chapters[place]);
        hide(&mut conn, &ha(), target, REASON).await.expect("hide");
        counters_are_right(&mut conn, &made, &format!("without {place}")).await;
    }
    assert_eq!(counters(&mut conn, made.id).await, (0, 0, None));
    let rows = search_rows(&mut conn).await;
    assert_eq!(rows.len(), 1, "no published chapter, no search row");
    assert_eq!(rows[0].0, other.id.as_uuid());
    for place in order.into_iter().rev() {
        let target = ContentRef::Chapter(made.chapters[place]);
        restore(&mut conn, &ha(), target).await.expect("restore");
        counters_are_right(&mut conn, &made, &format!("again with {place}")).await;
        assert_eq!(counters(&mut conn, made.id).await, counted.pop().unwrap());
    }
    // A hidden story keeps its counters, and its chapters may change meanwhile.
    let target = ContentRef::Story(made.id);
    hide(&mut conn, &ha(), target, REASON).await.expect("hide");
    counters_are_right(&mut conn, &made, "the story is hidden").await;
    let chapter = ContentRef::Chapter(made.chapters[1]);
    takedown(&mut conn, &an(), chapter, LEGAL)
        .await
        .expect("down");
    counters_are_right(&mut conn, &made, "and a chapter is taken down").await;
    restore(&mut conn, &ha(), target).await.expect("restore");
    counters_are_right(&mut conn, &made, "the story is back without it").await;
    // The row is built from what the tables hold now.
    sqlx::query("update catalog.stories set title = 'Kiếm Tôn Vô Cực' where id = $1")
        .bind(made.id.as_uuid())
        .execute(&mut *conn)
        .await
        .unwrap();
    restore(&mut conn, &an(), chapter).await.expect("restore");
    counters_are_right(&mut conn, &made, "with a new title").await;
}

type Counters = (i32, i64, Option<time::OffsetDateTime>);

async fn counters(conn: &mut PgConnection, story: StoryId) -> Counters {
    sqlx::query_as(
        "select published_chapter_count, word_count, last_chapter_at from catalog.stories
         where id = $1",
    )
    .bind(story.as_uuid())
    .fetch_one(conn)
    .await
    .expect("counters")
}

async fn counters_are_right(conn: &mut PgConnection, story: &Story, what: &str) {
    let expected = search_rows_must_be(&mut *conn).await;
    assert_eq!(search_rows(&mut *conn).await, expected, "{what}: search");
    let found = counters(&mut *conn, story.id).await;
    let mut tx = conn.begin().await.expect("begin");
    count_again(&mut tx, story.id).await;
    assert_eq!(found, counters(&mut tx, story.id).await, "{what}");
    tx.rollback().await.expect("rollback");
}

/// Two moderators at the same moment, 50 rounds. Neither waits for ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_at_once() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    let chi = author(&mut conn, "chi", "Mộc Lan").await;
    let states = ["published", "published", "published"];
    let made = story(&mut conn, chi, "Kiếm Tôn", "approved", &states).await;
    fill_search(&mut conn).await;
    let before = everything(&mut conn, false).await;
    let whole = ContentRef::Story(made.id);
    let [one, two] = [0, 1].map(|place| ContentRef::Chapter(made.chapters[place]));
    for round in 0..50 {
        let pair = if round % 2 == 0 {
            [one, two]
        } else {
            [one, whole]
        };
        for hides in [true, false] {
            let barrier = Arc::new(Barrier::new(2));
            let both = pair.map(|target| {
                let (db, barrier) = (world.t.db.clone(), Arc::clone(&barrier));
                tokio::spawn(async move {
                    let mut conn = db.pool().acquire().await.expect("a connection");
                    let mut tx = conn.begin().await.expect("begin");
                    barrier.wait().await;
                    let done = if hides {
                        hide(&mut tx, &ha(), target, REASON).await
                    } else {
                        restore(&mut tx, &ha(), target).await
                    };
                    done.unwrap_or_else(|e| panic!("{target:?}: {e:?}"));
                    tx.commit().await.expect("commit");
                })
            });
            for task in both {
                let ended = timeout(LIMIT, task).await;
                ended.expect("nobody waits for ever").expect("no panic");
            }
            counters_are_right(&mut conn, &made, &format!("round {round}")).await;
        }
        assert_eq!(everything(&mut conn, false).await, before, "round {round}");
    }
}

/// Every answer of the public routes, by address.
type Answers = BTreeMap<String, (u16, String)>;

/// The word stands in the title, the synopsis, a tag, a chapter and a milestone.
const WORD: &str = "zzkhuất";

struct Shop {
    world: World,
    hidden: Story,
    open: Story,
    handle: &'static str,
}

/// The addresses of the public routes that the catalog itself declares.
fn addresses(shop: &Shop) -> Vec<String> {
    let mut public = std::collections::BTreeSet::new();
    for file in ["M0.json", "CN-02.json"] {
        let path = repo_root().join("testdata/access").join(file);
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
        let rows: Vec<Value> = serde_json::from_str(&text).expect("the access table");
        let rows = rows.iter().filter(|row| row["access"] == "public");
        public.extend(rows.map(|row| row["route"].as_str().expect("a route").to_owned()));
    }
    let text = std::fs::read_to_string(repo_root().join("backend/openapi.json")).unwrap();
    let whole: Value = serde_json::from_str(&text).expect("openapi.json");
    let mut found = Vec::new();
    for module in modules() {
        let document = serde_json::to_value((module.openapi)()).expect("a document");
        for path in document["paths"].as_object().into_iter().flatten() {
            let route = path.0.strip_prefix("/api/v1").expect("under /api/v1");
            assert!(whole["paths"][path.0].is_object(), "{route}: openapi.json");
            if path.1["get"].is_object() && public.contains(&format!("GET {route}")) {
                found.extend(filled(route, shop));
            }
        }
    }
    assert!(found.len() > 3, "the routes of M0 at least: {found:?}");
    found
}

/// Every useful way to ask one route.
fn filled(route: &str, shop: &Shop) -> Vec<String> {
    const QUERIES: [&str; 8] = [
        "",
        "?limit=50",
        "?sort=new",
        "?sort=reads",
        "?sort=rating",
        "?genre=loai-1",
        "?tag=zzkhuat",
        "?length=short&progress=ongoing",
    ];
    let mut all = vec![route.to_owned()];
    if route.contains("{slug}") {
        let slugs = [
            shop.hidden.slug.as_str(),
            "zzkhuat-cu",
            shop.open.slug.as_str(),
        ];
        all = slugs.map(|slug| route.replace("{slug}", slug)).to_vec();
    }
    if route.contains("{number}") {
        let numbers = |path: String| [1, 2, 3].map(|n| path.replace("{number}", &n.to_string()));
        all = all.into_iter().flat_map(numbers).collect();
    }
    for path in &mut all {
        *path = path.replace("{handle}", shop.handle);
        assert!(!path.contains('{'), "{path}: say how to fill this");
    }
    if route == "/stories" {
        all = QUERIES.map(|query| format!("{route}{query}")).to_vec();
    }
    all
}

fn repo_root() -> std::path::PathBuf {
    std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.."),
        std::path::PathBuf::from,
    )
}

/// Asks every public route. Each time the clock stands 1,000 s later than ever before in
/// this process, so no cache answers with what an earlier question found.
async fn ask(shop: &Shop) -> Answers {
    static LATER: AtomicU64 = AtomicU64::new(0);
    let clock = Arc::new(FixedClock::new(Timestamp::from_offset(DAY_ONE)));
    let later = LATER.fetch_add(1_000, Ordering::Relaxed) + 1_000;
    clock.advance(Duration::from_secs(later));
    let config = [
        ("VOCUC_DATABASE_URL", "postgres://nobody@127.0.0.1:1/none"),
        ("VOCUC_PUBLIC_ORIGIN", "https://thuvienvocuc.example"),
    ];
    let config = config.map(|(key, value)| (key.to_owned(), value.to_owned()));
    let state = AppState {
        db: shop.world.t.db.clone(),
        ports: Arc::new(Ports::default()),
        config: Arc::new(Config::from_map(&config.into()).expect("test config")),
        clock,
        registry: Arc::clone(&shop.world.registry),
    };
    let routes = modules()
        .iter()
        .fold(Router::new(), |router, module| (module.routes)(router));
    let app = Router::new()
        .nest("/api/v1", routes)
        .layer(axum::Extension(RequestId("acc-ct-04".to_owned())))
        .with_state(state);
    let mut answers = Answers::new();
    for path in addresses(shop) {
        let request = Request::builder()
            .uri(format!("/api/v1{path}"))
            .body(Body::empty())
            .expect("a request");
        let answer = app.clone().oneshot(request).await.expect("an answer");
        let status = answer.status().as_u16();
        let bytes = answer.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8(bytes.to_vec()).expect("UTF-8");
        assert!(
            status < 500 || text.contains("server.not_built"),
            "{path}: {text}"
        );
        answers.insert(path, (status, text));
    }
    answers
}

/// A list of a facade. Until its module is built it says so, and nothing else.
fn list<T>(result: Result<Vec<T>, AppError>, what: &str) -> Vec<T> {
    result.unwrap_or_else(|e| {
        assert_eq!(e.code, "server.not_built", "{what}");
        Vec::new()
    })
}

/// No facade knows the story or its first chapter any more.
async fn no_facade_knows(shop: &Shop, conn: &mut PgConnection) {
    let (id, chapter) = (shop.hidden.id, shop.hidden.chapters[0]);
    let page = api::public_story_by_slug(conn, &shop.hidden.slug).await;
    assert_eq!(page.unwrap(), None);
    assert_eq!(api::public_chapter(conn, id, 1).await.unwrap(), None);
    let newest = api::newest_stories(conn, 50).await.unwrap();
    let ids: Vec<StoryId> = newest.iter().map(|story| story.id).collect();
    assert_eq!(ids, [shop.open.id]);
    let cards = api::story_cards(conn, &[id, shop.open.id]).await.unwrap();
    let ids: Vec<StoryId> = cards.iter().map(|card| card.id).collect();
    assert_eq!(ids, [shop.open.id]);
    assert!(!api::story_refs(conn, &[id]).await.unwrap()[0].visible);
    assert!(!api::chapter_refs(conn, &[chapter]).await.unwrap()[0].visible);
    let since = Timestamp::from_offset(DAY_ONE - time::Duration::days(1));
    let since = list(api::published_since(conn, since).await, "published_since");
    assert!(!since.iter().any(|(story, _)| *story == id));
    let suggested = list(
        api::suggest_entries(conn, None, 50).await,
        "suggest_entries",
    );
    assert!(suggested.len() <= 1, "only the open story");
    let hot = list(api::hot_inputs(conn).await, "hot_inputs");
    assert!(hot.len() <= 1, "only the open story");
    let there = api::paragraph_exists(conn, chapter, &ParagraphId::new("p1")).await;
    match there {
        Ok(there) => assert!(!there, "paragraph_exists"),
        Err(e) => assert_eq!(e.code, "server.not_built"),
    }
}

fn hides_everything(answers: &Answers, ids: &[Uuid], what: &str) {
    for (path, (status, text)) in answers {
        let small = text.to_lowercase();
        for word in [WORD, "zzkhuat"] {
            assert!(!small.contains(word), "{what}: {path} {status}: {text}");
        }
        for id in ids {
            assert!(!small.contains(&id.to_string()), "{what}: {path}: {text}");
        }
    }
}

/// The number of stories that `GET /genres` gives for the genre, once CT-01 is built.
fn genre_count(answers: &Answers) -> Option<u64> {
    let (status, text) = answers.get("/genres")?;
    if *status == 501 {
        return None;
    }
    let body: Value = serde_json::from_str(text).expect("JSON");
    let genres = body["items"].as_array().expect("items");
    let genre = genres.iter().find(|genre| genre["slug"] == "loai-1");
    genre.expect("the genre")["storyCount"].as_u64()
}

async fn shop() -> Shop {
    let world = World::new().await;
    let mut conn = world.conn().await;
    let chi = author(&mut conn, "chi", "Mộc Lan").await;
    let states = ["published", "published", "published"];
    let title = format!("{WORD} truyện");
    let hidden = story(&mut conn, chi, &title, "approved", &states).await;
    let open = story(&mut conn, chi, "Kiếm Tôn", "approved", &states).await;
    let word = tag(&mut conn, WORD).await;
    tags(&mut conn, hidden.id, &[word]).await;
    for made in [&hidden, &open] {
        genres(&mut conn, made.id, &[1]).await;
        sqlx::query(
            "insert into catalog.story_milestones (story_id, chapter_id, title, position)
             values ($1, $2, 'Mốc ' || $3, 1)",
        )
        .bind(made.id.as_uuid())
        .bind(made.chapters[1].as_uuid())
        .bind(WORD)
        .execute(&mut *conn)
        .await
        .unwrap();
    }
    // The second chapter of the open story is the hidden chapter.
    sqlx::query("update catalog.chapters set title = $2 where id = $1")
        .bind(open.chapters[1].as_uuid())
        .bind(format!("Chương {WORD}"))
        .execute(&mut *conn)
        .await
        .unwrap();
    sqlx::query("insert into catalog.story_slug_history values ('zzkhuat-cu', $1)")
        .bind(hidden.id.as_uuid())
        .execute(&mut *conn)
        .await
        .unwrap();
    fill_search(&mut conn).await;
    drop(conn);
    Shop {
        world,
        hidden,
        open,
        handle: "chi",
    }
}

#[tokio::test]
async fn absent_everywhere() {
    let shop = shop().await;
    let mut conn = shop.world.conn().await;
    let chapter = ContentRef::Chapter(shop.open.chapters[1]);
    let whole = ContentRef::Story(shop.hidden.id);
    // The word is in both stories, so the chapter is hidden in every round.
    let before = ask(&shop).await;
    let (story_page, open_page) = (
        format!("/stories/{}", shop.hidden.slug),
        format!("/stories/{}", shop.open.slug),
    );
    for path in ["/stories", &story_page, &format!("{open_page}/chapters/2")] {
        let (status, text) = &before[path];
        assert!(*status == 200 && text.contains(WORD), "{path}: {text}");
    }
    let mut ids = vec![shop.hidden.id.as_uuid(), shop.open.chapters[1].as_uuid()];
    ids.extend(shop.hidden.chapters.iter().map(|id| id.as_uuid()));

    for (by, down) in [
        (ha as fn() -> Ctx, Step::Hide),
        (an as fn() -> Ctx, Step::TakeDown),
    ] {
        let what = format!("{down:?}");
        step(&mut conn, down, chapter).await.expect("the chapter");
        step(&mut conn, down, whole).await.expect("the story");
        let answers = ask(&shop).await;
        hides_everything(&answers, &ids, &what);
        for (path, (status, _)) in &answers {
            let old = path.contains("zzkhuat-cu") || path.starts_with(&story_page);
            let is_hidden = old || path.ends_with(&format!("{open_page}/chapters/2"));
            assert!(!is_hidden || *status >= 400, "{what}: {path} is {status}");
        }
        assert_ne!(genre_count(&answers), Some(2), "{what}: counts of a genre");
        assert_eq!(
            genre_count(&before).is_some(),
            genre_count(&answers) == Some(1)
        );
        no_facade_knows(&shop, &mut conn).await;
        let first = api::public_chapter(&mut conn, shop.open.id, 1).await;
        let first = first.unwrap().expect("chapter 1 stays");
        assert_eq!(
            first.next,
            Some(3),
            "{what}: the chapter after the hidden one"
        );
        let hidden = api::public_chapter(&mut conn, shop.open.id, 2).await;
        assert_eq!(hidden.unwrap(), None, "{what}");
        let refs = api::chapter_refs(&mut conn, &[shop.open.chapters[1]]).await;
        assert!(!refs.unwrap()[0].visible, "{what}");
        let rows = json!(search_rows(&mut conn).await).to_string();
        assert!(!rows.contains("zzkhuat"), "{what}: {rows}");

        restore(&mut conn, &by(), whole).await.expect("the story");
        restore(&mut conn, &by(), chapter)
            .await
            .expect("the chapter");
        assert_eq!(ask(&shop).await, before, "{what}: restored");
    }
}

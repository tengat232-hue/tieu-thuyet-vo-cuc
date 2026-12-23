//! `POST /reads` with hostile or unusual requests, and reads from before midnight (M0-31).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use kernel::{ChapterId, FixedClock, RequestId, SystemClock, Timestamp};
use platform::http::ClientIp;
use platform::testing::TestDb;
use platform::{AppState, Config, Ports, Registry};
use time::Date;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt as _;
use uuid::Uuid;

const DEVICE: &str = "vc_dev=AAECAwQFBgcICQoLDA0ODw";

fn state(db: &TestDb) -> AppState {
    let env = [
        ("VOCUC_DATABASE_URL", "postgres://unused.example/db"),
        ("VOCUC_PUBLIC_ORIGIN", "https://truyen.example"),
    ];
    let env: HashMap<_, _> = env.map(|(k, v)| (k.to_owned(), v.to_owned())).into();
    AppState {
        db: db.db.clone(),
        ports: Arc::new(Ports::default()),
        config: Arc::new(Config::from_map(&env).unwrap()),
        clock: Arc::new(SystemClock),
        registry: Arc::new(Registry::build(&[stats::module()]).unwrap()),
    }
}

async fn post(
    state: &AppState,
    headers: &[(header::HeaderName, &str)],
    body: impl Into<Body>,
) -> (StatusCode, HeaderMap) {
    let mut request = Request::post("/reads")
        .extension(RequestId("req-1".to_owned()))
        .extension(ClientIp("203.0.113.9".parse().unwrap()));
    for (name, value) in headers {
        request = request.header(name, *value);
    }
    let app = (stats::module().routes)(Router::new()).with_state(state.clone());
    let response = app
        .oneshot(request.body(body.into()).unwrap())
        .await
        .unwrap();
    (response.status(), response.headers().clone())
}

fn beacon(chapter: ChapterId) -> String {
    format!(r#"{{"chapterId":"{chapter}","ms":5000,"scrollPct":90}}"#)
}

#[tokio::test]
async fn only_the_documented_body_is_taken() {
    let t = TestDb::new().await;
    let state = state(&t);
    let good = beacon(ChapterId::new());
    let json = [(header::CONTENT_TYPE, "application/json")];
    for content_type in [
        "Application/JSON; charset=utf-8",
        "text/plain",
        "TEXT/PLAIN;charset=UTF-8",
    ] {
        let sent = post(
            &state,
            &[(header::CONTENT_TYPE, content_type)],
            good.clone(),
        )
        .await;
        assert_eq!(sent.0, StatusCode::NO_CONTENT, "{content_type}");
    }
    for content_type in [
        "text/html",
        "application/x-www-form-urlencoded",
        "text/plainer",
        "",
    ] {
        let sent = post(
            &state,
            &[(header::CONTENT_TYPE, content_type)],
            good.clone(),
        )
        .await;
        assert_eq!(sent.0, StatusCode::UNPROCESSABLE_ENTITY, "{content_type:?}");
    }
    assert_eq!(
        post(&state, &[], good.clone()).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    for body in [
        good.replace("90}", r#"90,"admin":true}"#),
        good.replace("90}", r#"90,"ms":1}"#),
        good.replace("5000", "5000.5"),
        good.replace("5000", r#""5000""#),
        good.replace("5000", "99999999999999999999"),
        good.replace("90", "null"),
        format!("{good}{good}"),
        "[".repeat(1000),
        String::new(),
    ] {
        let sent = post(&state, &json, body.clone()).await;
        assert_eq!(sent.0, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert!(!sent.1.contains_key(header::SET_COOKIE), "{body}");
    }
    let not_utf8 = post(&state, &json, vec![0xff, 0xfe]).await;
    assert_eq!(not_utf8.0, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn every_origin_header_must_be_the_public_origin() {
    let t = TestDb::new().await;
    let state = state(&t);
    let own = "https://truyen.example";
    let cases: [(&[&str], StatusCode); 7] = [
        (&[own], StatusCode::NO_CONTENT),
        (&["null"], StatusCode::FORBIDDEN),
        (&[""], StatusCode::FORBIDDEN),
        (&["http://truyen.example"], StatusCode::FORBIDDEN),
        (&["https://truyen.example:8443"], StatusCode::FORBIDDEN),
        (
            &["https://truyen.example.evil.example"],
            StatusCode::FORBIDDEN,
        ),
        (&[own, "https://evil.example"], StatusCode::FORBIDDEN),
    ];
    for (origins, expected) in cases {
        let mut headers = vec![(header::CONTENT_TYPE, "text/plain")];
        headers.extend(origins.iter().map(|origin| (header::ORIGIN, *origin)));
        let sent = post(&state, &headers, beacon(ChapterId::new())).await;
        assert_eq!(sent.0, expected, "{origins:?}");
    }
    // A foreign site learns nothing from the body limit.
    let headers = [(header::ORIGIN, "https://evil.example")];
    let sent = post(&state, &headers, " ".repeat(5000)).await;
    assert_eq!(sent.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_cookie_that_is_no_device_is_replaced() {
    let t = TestDb::new().await;
    let state = state(&t);
    let mut issued = Vec::new();
    for (cookies, known) in [
        (vec![DEVICE], true),
        (vec!["theme=dark; vc_dev=AAECAwQFBgcICQoLDA0ODw; a=b"], true),
        (vec!["theme=dark", DEVICE], true),
        (vec!["vc_dev=broken; vc_dev=AAECAwQFBgcICQoLDA0ODw"], true),
        (vec!["vc_dev="], false),
        (vec!["vc_dev"], false),
        (vec!["vc_dev=AAECAwQFBgcICQoLDA0O"], false),
        (vec!["vc_dev=AAECAwQFBgcICQoLDA0ODxA"], false),
        (vec!["vc_dev=AAECAwQFBgcICQoLDA0OD!"], false),
        (vec!["xvc_dev=AAECAwQFBgcICQoLDA0ODw"], false),
    ] {
        let mut headers = vec![(header::CONTENT_TYPE, "text/plain")];
        headers.extend(cookies.iter().map(|cookie| (header::COOKIE, *cookie)));
        let (status, answer) = post(&state, &headers, beacon(ChapterId::new())).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{cookies:?}");
        let cookie = answer.get(header::SET_COOKIE);
        assert_eq!(cookie.is_none(), known, "{cookies:?}");
        if let Some(cookie) = cookie {
            let (value, attributes) = cookie.to_str().unwrap().split_once("; ").unwrap();
            assert_eq!(
                attributes,
                "HttpOnly; Secure; SameSite=Lax; Path=/api/v1/reads; Max-Age=34560000"
            );
            assert_eq!(value.len(), "vc_dev=".len() + 22);
            issued.push(value.to_owned());
        }
    }
    let count = issued.len();
    issued.sort();
    issued.dedup();
    assert_eq!((count, issued.len()), (6, 6), "every device is new");
}

/// A server that starts shortly before midnight on a new database: the partition of the
/// day before does not exist when the first flush runs.
#[tokio::test]
async fn reads_of_the_last_two_days_are_stored_on_a_new_database() {
    let t = TestDb::new().await;
    let chapter = ChapterId::new();
    for sql in [
        "insert into catalog.author_profiles (user_id, pen_name)
         values ('00000000-0000-7000-8000-000000000001', 'tac-gia')",
        "insert into catalog.stories (id, slug, author_id, title, review_state,
             published_chapter_count, last_chapter_at)
         values ('00000000-0000-7000-8000-000000000002', 'truyen',
             '00000000-0000-7000-8000-000000000001', 'Truyện', 'approved', 1, now())",
    ] {
        sqlx::query(sql).execute(t.db.pool()).await.unwrap();
    }
    sqlx::query(
        "insert into catalog.chapters (id, story_id, number, draft_order, title, state,
             published_at, word_count)
         values ($1, '00000000-0000-7000-8000-000000000002', 1, 1, 'Chương 1', 'published',
             now(), 100)",
    )
    .bind(chapter.as_uuid())
    .execute(t.db.pool())
    .await
    .unwrap();

    let now = Timestamp::now().as_offset();
    let mut state = state(&t);
    let headers = [
        (header::CONTENT_TYPE, "text/plain"),
        (header::COOKIE, DEVICE),
    ];
    for days in 0..=3_i64 {
        let at = Timestamp::from_offset(now - time::Duration::days(days));
        state.clock = Arc::new(FixedClock::new(at));
        let sent = post(&state, &headers, beacon(chapter)).await;
        assert_eq!(sent.0, StatusCode::NO_CONTENT);
    }
    state.clock = Arc::new(FixedClock::new(Timestamp::from_offset(now)));

    let stop = CancellationToken::new();
    stop.cancel();
    let flush = (stats::module().background[0].run)(state, stop);
    tokio::time::timeout(Duration::from_secs(20), flush)
        .await
        .unwrap();

    let stored: Vec<(Uuid, Date, i32)> =
        sqlx::query_as("select chapter_id, day, reads from stats.chapter_stats_daily order by day")
            .fetch_all(t.db.pool())
            .await
            .unwrap();
    let today = stats::api::vietnam_day(Timestamp::from_offset(now));
    let expected = [2, 1, 0].map(|days| {
        let day = today - time::Duration::days(days);
        (chapter.as_uuid(), day, 1)
    });
    assert_eq!(stored, expected);
}

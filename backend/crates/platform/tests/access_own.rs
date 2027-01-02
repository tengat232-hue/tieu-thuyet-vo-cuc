//! PL-02, the coder's own tests of the access rules and the CSRF check without the server.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::FromRequestParts;
use axum::handler::Handler as _;
use axum::http::{Request, StatusCode};
use axum::response::Response;
use axum::routing::{any_service, get, post};
use kernel::{Actor, Capability, FixedClock, Timestamp, UserId};
use platform::access::{Cap, FreshMfa, Session, Verified, csrf_layer};
use platform::testing::TestDb;
use platform::{AppState, Config, Ports, Registry};

const COMMENT: u8 = Capability::CommentCreate as u8;
const STORY: u8 = Capability::StoryCreate as u8;
const REVIEW: u8 = Capability::StoryReview as u8;
const MINUTE: Duration = Duration::from_secs(60);

fn now() -> Timestamp {
    Timestamp::from_offset(time::OffsetDateTime::UNIX_EPOCH).add(MINUTE * 1_000_000)
}

fn state(t: &TestDb) -> AppState {
    let config = [
        (
            "VOCUC_DATABASE_URL",
            "postgres://app:pw@127.0.0.1:5432/vocuc",
        ),
        ("VOCUC_PUBLIC_ORIGIN", "https://a.example"),
    ];
    let config: HashMap<String, String> = config
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect();
    AppState {
        db: t.db.clone(),
        ports: Arc::new(Ports::default()),
        config: Arc::new(Config::from_map(&config).expect("valid test config")),
        clock: Arc::new(FixedClock::new(now())),
        registry: Arc::new(Registry::build(&[]).expect("empty registry")),
    }
}

async fn code(answer: Response) -> (u16, String) {
    let status = answer.status().as_u16();
    let body = axum::body::to_bytes(answer.into_body(), 10_000)
        .await
        .unwrap();
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
    let code = body["error"]["code"].as_str().unwrap_or_default();
    (status, code.to_owned())
}

/// What the extractor `E` says to this person: "ok" or the code.
async fn says<E>(state: &AppState, actor: Option<&Actor>) -> String
where
    E: FromRequestParts<AppState, Rejection = Response>,
{
    let mut request = Request::new(Body::empty());
    if let Some(actor) = actor {
        request.extensions_mut().insert(actor.clone());
    }
    let (mut parts, _) = request.into_parts();
    match E::from_request_parts(&mut parts, state).await {
        Ok(_) => "ok".to_owned(),
        Err(refusal) => code(refusal).await.1,
    }
}

fn person(capabilities: &[Capability], verified: bool, mfa_at: Option<Timestamp>) -> Actor {
    Actor::User {
        id: UserId::new(),
        roles: Vec::new(),
        capabilities: capabilities.iter().copied().collect(),
        verified,
        mfa_at,
        is_owner: false,
    }
}

#[tokio::test]
async fn extractors() {
    let t = TestDb::new().await;
    let state = state(&t);
    let all = [
        Capability::CommentCreate,
        Capability::StoryCreate,
        Capability::StoryReview,
    ];
    let before = |time: Duration| {
        let start = now().as_offset() - time;
        Some(Timestamp::from_offset(start))
    };
    let second = Duration::from_secs(1);
    let (required, forbidden) = ("auth.required", "auth.forbidden");
    let (email, mfa) = ("auth.verify_email", "auth.mfa_required");

    // The person, then Session, Verified, comment, story, review, FreshMfa.
    let guest = Actor::Guest { device: None };
    let cases = [
        (None, [required; 6]),
        (Some(guest), [required; 6]),
        (
            Some(person(&[], true, None)),
            ["ok", "ok", forbidden, forbidden, forbidden, mfa],
        ),
        (
            Some(person(&all, false, None)),
            ["ok", email, email, "ok", mfa, mfa],
        ),
        (
            Some(person(&all, true, before(MINUTE * 10))),
            ["ok", "ok", "ok", "ok", "ok", "ok"],
        ),
        (
            Some(person(&all, true, before(MINUTE * 10 + second))),
            ["ok", "ok", "ok", "ok", "ok", mfa],
        ),
        (
            Some(person(&all, true, before(Duration::ZERO))),
            ["ok", "ok", "ok", "ok", "ok", "ok"],
        ),
        (
            Some(person(&all, true, Some(now().add(second)))),
            ["ok", "ok", "ok", "ok", mfa, mfa],
        ),
    ];
    for (number, (actor, expected)) in cases.iter().enumerate() {
        let actor = actor.as_ref();
        let got = [
            says::<Session>(&state, actor).await,
            says::<Verified>(&state, actor).await,
            says::<Cap<COMMENT>>(&state, actor).await,
            says::<Cap<STORY>>(&state, actor).await,
            says::<Cap<REVIEW>>(&state, actor).await,
            says::<FreshMfa>(&state, actor).await,
        ];
        assert_eq!(got, *expected, "case {number}");
    }
}

/// Method, path, headers; the answer for this request.
async fn send(method: &str, path: &str, headers: &[(&str, &str)]) -> (u16, String) {
    let api = Router::new()
        .route("/reads", post("ok").put("ok"))
        .route("/presence", post("ok"))
        .route("/stories", get("ok").post("ok"))
        .layer(csrf_layer("https://a.example/"));
    let app: Router = Router::new().nest("/api/v1", api);
    let mut request = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = request.body(Body::empty()).unwrap();
    code(any_service(app).call(request, ()).await).await
}

#[tokio::test]
async fn csrf() {
    let ok = (StatusCode::OK.as_u16(), String::new());
    let refused = (403, "auth.csrf".to_owned());
    let origin = ("origin", "https://a.example");
    let token = ("x-csrf-token", "t1");
    let cookie = ("cookie", "a=1; __Host-vc_csrf=t1");
    let stories = "/api/v1/stories";

    // Reading and the two beacons need nothing.
    assert_eq!(send("GET", stories, &[]).await, ok);
    assert_eq!(send("POST", "/api/v1/reads", &[]).await, ok);
    assert_eq!(send("POST", "/api/v1/presence", &[]).await, ok);
    assert_eq!(send("PUT", "/api/v1/reads", &[]).await, refused);

    let complete = [origin, token, cookie];
    assert_eq!(send("POST", stories, &complete).await, ok);
    for headers in [
        &[][..],
        &[token, cookie],
        &[origin, cookie],
        &[origin, token],
        &[("origin", "https://b.example"), token, cookie],
        &[("origin", "https://a.example/"), token, cookie],
        &[origin, ("x-csrf-token", "t2"), cookie],
        &[origin, ("x-csrf-token", ""), ("cookie", "__Host-vc_csrf=")],
        &[origin, token, ("cookie", "vc_csrf=t1")],
    ] {
        assert_eq!(send("POST", stories, headers).await, refused, "{headers:?}");
    }
}

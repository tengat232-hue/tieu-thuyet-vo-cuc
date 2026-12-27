//! CN-01 own tests: every declared route answers 501 `server.not_built` to
//! everybody, and each part declares exactly its routes in `OpenAPI` (spec:
//! "Declared, `not_built`: every route").

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use kernel::{RequestId, SystemClock};
use platform::testing::TestDb;
use platform::{AppState, Config, Ports, Registry};
use tower::ServiceExt;

const ROUTES: &[(&str, &str)] = &[
    ("POST", "/me/password"),
    ("POST", "/auth/register"),
    ("POST", "/auth/verify-email"),
    ("POST", "/auth/verify-email/resend"),
    ("GET", "/auth/csrf"),
    ("POST", "/auth/login"),
    ("POST", "/auth/logout"),
    ("POST", "/auth/password-reset"),
    ("POST", "/auth/password-reset/confirm"),
    ("POST", "/auth/login/2fa"),
    ("POST", "/auth/reauth"),
    ("POST", "/me/2fa/setup"),
    ("POST", "/me/2fa/enable"),
    ("POST", "/me/2fa/disable"),
    ("GET", "/me"),
    ("PATCH", "/me"),
    ("GET", "/admin/users"),
    ("GET", "/admin/users/{id}"),
    ("PUT", "/admin/users/{id}/roles"),
    ("DELETE", "/me"),
];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn declared_routes_answer_not_built() {
    let t = TestDb::new().await;
    let settings = HashMap::from([
        (
            "VOCUC_DATABASE_URL".to_owned(),
            "postgres://app@127.0.0.1:1/vocuc".to_owned(),
        ),
        (
            "VOCUC_PUBLIC_ORIGIN".to_owned(),
            "https://example.com".to_owned(),
        ),
        ("VOCUC_COOKIE_KEY".to_owned(), "01".repeat(32)),
        ("VOCUC_MFA_KEY".to_owned(), "02".repeat(32)),
    ]);
    let state = AppState {
        db: t.db.clone(),
        ports: Arc::new(Ports::default()),
        config: Arc::new(Config::from_map(&settings).expect("valid test config")),
        clock: Arc::new(SystemClock),
        registry: Arc::new(Registry::build(identity::api::PARTS).expect("the parts fit together")),
    };
    let mut router = Router::new();
    for part in identity::api::PARTS {
        router = (part.routes)(router);
    }
    let app = router
        .layer(axum::Extension(RequestId("cn01-test".to_owned())))
        .with_state(state);
    for (method, path) in ROUTES {
        // Built by ID-01.
        if ["/auth/csrf", "/auth/login", "/auth/logout"].contains(path) {
            continue;
        }
        let uri = path
            .replace("{id}", "00000000-0000-4000-8000-000000000001")
            .replace("{key}", "comments");
        let request = Request::builder()
            .method(*method)
            .uri(&uri)
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(
            response.status(),
            StatusCode::NOT_IMPLEMENTED,
            "{method} {path}"
        );
    }
    // A route nobody declared is not there.
    let request = Request::builder()
        .method("GET")
        .uri("/no-such-route")
        .body(Body::empty())
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[test]
fn openapi_declares_exactly_these_routes() {
    let mut declared: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for part in identity::api::PARTS {
        let document = serde_json::to_value((part.openapi)()).unwrap();
        for (path, item) in document["paths"].as_object().into_iter().flatten() {
            let methods = declared.entry(path.clone()).or_default();
            for method in ["get", "put", "post", "delete", "patch"] {
                if item[method].is_object() {
                    methods.insert(method.to_owned());
                }
            }
        }
    }
    let mut expected: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (method, path) in ROUTES {
        expected
            .entry(format!("/api/v1{path}"))
            .or_default()
            .insert(method.to_lowercase());
    }
    assert_eq!(declared, expected);
}

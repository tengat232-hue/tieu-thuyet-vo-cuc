//! Acceptance tests for CN-01 (declared routes of governance, identity and media).
//!
//! Written by the chief engineer (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/CN-01/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::Request;
use http_body_util::BodyExt;
use kernel::{Actor, Capability, Clock, RoleKey, SystemClock, UserId};
use platform::testing::TestDb;
use platform::{AppState, Config, Ports, Registry};
use serde_json::Value;
use tower::ServiceExt;

const ORIGIN: &str = "https://thuvienvocuc.example";
const ID: &str = "0197a000-0000-7000-8000-000000000001";

struct Route {
    /// The module that builds it.
    owner: &'static str,
    method: &'static str,
    path: &'static str,
    /// Query and header parameters that the document names.
    params: &'static str,
    /// Fields of the request; `?` = may be left out. `-` = no body, `*` = raw bytes.
    request: &'static str,
    status: &'static str,
    /// Fields of the answer. `-` = no body, `[…]` = a list of such objects.
    answer: &'static str,
    /// A request that is right.
    example: &'static str,
}

#[rustfmt::skip]
const ROUTES: &[Route] = &[
    // governance
    r("ID-03", "get", "/announcement", "", "-", "200", "text link endsAt", ""),
    r("ID-03", "put", "/admin/announcement", "", "text link? startsAt endsAt", "204", "-",
      r#"{"text":"Bảo trì","startsAt":"2027-01-15T10:00:00Z","endsAt":"2027-01-16T10:00:00Z"}"#),
    r("ID-03", "delete", "/admin/announcement", "", "-", "204", "-", ""),
    r("ID-03", "get", "/admin/settings", "", "-", "200", "[key value default min max updatedAt]", ""),
    r("ID-03", "put", "/admin/settings/{key}", "", "value reason", "204", "-",
      r#"{"value":20,"reason":"thử nghiệm"}"#),
    r("ID-03", "get", "/admin/flags", "", "-", "200", "[key enabled description updatedAt]", ""),
    r("ID-03", "put", "/admin/flags/{key}", "", "enabled reason", "204", "-",
      r#"{"enabled":false,"reason":"thử nghiệm"}"#),
    r("ID-03", "get", "/admin/audit", "actor action target from to cursor", "-", "200",
      "items nextCursor", ""),
    // identity
    r("ID-02", "post", "/auth/register", "", "email password handle captcha consent", "201", "-",
      r#"{"email":"moi@example.com","password":"mat khau dai","handle":"moi","captcha":"x","consent":true}"#),
    r("ID-02", "post", "/auth/verify-email", "", "token password?", "204", "-", r#"{"token":"x"}"#),
    r("ID-02", "post", "/auth/verify-email/resend", "", "-", "204", "-", ""),
    r("ID-01", "get", "/auth/csrf", "", "-", "204", "-", ""),
    r("ID-01", "post", "/auth/login", "", "email password captcha?", "200", "mfaRequired mfaTicket",
      r#"{"email":"an@example.com","password":"mat khau dai"}"#),
    r("ID-03", "post", "/auth/login/2fa", "", "mfaTicket code", "204", "-",
      r#"{"mfaTicket":"x","code":"123456"}"#),
    r("ID-01", "post", "/auth/logout", "", "-", "204", "-", ""),
    r("ID-02", "post", "/auth/password-reset", "", "email captcha", "202", "-",
      r#"{"email":"an@example.com","captcha":"x"}"#),
    r("ID-02", "post", "/auth/password-reset/confirm", "", "token password", "204", "-",
      r#"{"token":"x","password":"mat khau dai"}"#),
    r("ID-03", "post", "/auth/reauth", "", "code", "204", "-", r#"{"code":"123456"}"#),
    r("ID-02", "get", "/me", "", "-", "200", ME, ""),
    r("ID-02", "patch", "/me", "", "displayName? bio?", "200", ME, r#"{"displayName":"An"}"#),
    r("ID-02", "delete", "/me", "", "password code?", "202", "-", r#"{"password":"mat khau dai"}"#),
    r("ID-02", "post", "/me/password", "", "current next", "204", "-",
      r#"{"current":"mat khau dai","next":"mat khau moi"}"#),
    r("ID-03", "post", "/me/2fa/setup", "", "password", "200", "secret uri",
      r#"{"password":"mat khau dai"}"#),
    r("ID-03", "post", "/me/2fa/enable", "", "code", "200", "recoveryCodes", r#"{"code":"123456"}"#),
    r("ID-03", "post", "/me/2fa/disable", "", "password code", "204", "-",
      r#"{"password":"mat khau dai","code":"123456"}"#),
    r("ID-03", "get", "/admin/users", "q cursor", "-", "200", "items nextCursor", ""),
    r("ID-03", "get", "/admin/users/{id}", "", "-", "200",
      "id handle displayName email verified status suspendedUntil roles mfaEnabled createdAt", ""),
    r("ID-03", "put", "/admin/users/{id}/roles", "", "roles reason", "204", "-",
      r#"{"roles":["reader"],"reason":"thử nghiệm"}"#),
    // media
    r("MD-01", "post", "/media", "purpose X-Content-SHA256", "*", "202", "id", "RIFF"),
    r("MD-01", "get", "/media/{id}", "", "-", "200", "id state failure variants", ""),
];

const ME: &str = "id handle displayName bio verified roles capabilities mfaEnabled";

/// The items of the three pages.
const ITEMS: &[(&str, &str)] = &[
    (
        "/admin/audit",
        "id at actor action targetType targetId reason before after",
    ),
    ("/admin/users", "id handle displayName status roles"),
];

#[allow(clippy::too_many_arguments)]
const fn r(
    owner: &'static str,
    method: &'static str,
    path: &'static str,
    params: &'static str,
    request: &'static str,
    status: &'static str,
    answer: &'static str,
    example: &'static str,
) -> Route {
    Route {
        owner,
        method,
        path,
        params,
        request,
        status,
        answer,
        example,
    }
}

fn words(text: &str) -> BTreeSet<String> {
    text.split_whitespace().map(str::to_owned).collect()
}

/// Follows `$ref`, and the wrappers that say "or null".
fn resolve<'a>(doc: &'a Value, mut schema: &'a Value) -> &'a Value {
    for _ in 0..10 {
        if let Some(name) = schema["$ref"].as_str() {
            let name = name
                .strip_prefix("#/components/schemas/")
                .expect("a schema");
            schema = &doc["components"]["schemas"][name];
            assert!(schema.is_object(), "schema {name} is missing");
        } else if let Some(choice) = ["allOf", "oneOf", "anyOf"]
            .iter()
            .find_map(|k| schema[*k].as_array())
        {
            let real: Vec<&Value> = choice.iter().filter(|s| s["type"] != "null").collect();
            assert_eq!(real.len(), 1, "one shape, not several: {schema}");
            schema = real[0];
        } else {
            return schema;
        }
    }
    panic!("the schema refers to itself: {schema}");
}

fn fields(doc: &Value, schema: &Value) -> BTreeSet<String> {
    let schema = resolve(doc, schema);
    schema["properties"]
        .as_object()
        .unwrap_or_else(|| panic!("an object with named fields, not {schema}"))
        .keys()
        .cloned()
        .collect()
}

fn check_document(doc: &Value, route: &Route) {
    let name = format!("{} {}", route.method, route.path);
    let operation = &doc["paths"][format!("/api/v1{}", route.path)][route.method];
    assert!(operation.is_object(), "{name} is not declared");

    let mut params: BTreeSet<String> = operation["parameters"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["in"] != "path")
        .map(|p| p["name"].as_str().expect("a name").to_owned())
        .collect();
    params.remove("limit"); // allowed on every list
    assert_eq!(params, words(route.params), "{name}: parameters");

    let body = &operation["requestBody"]["content"];
    match route.request {
        "-" => assert!(body.is_null(), "{name} has no body: {body}"),
        "*" => assert!(body["application/json"].is_null() && body.is_object()),
        listed => {
            let schema = &body["application/json"]["schema"];
            let all: BTreeSet<String> = words(&listed.replace('?', ""));
            let needed: BTreeSet<String> = words(listed)
                .into_iter()
                .filter(|w| !w.ends_with('?'))
                .collect();
            assert_eq!(fields(doc, schema), all, "{name}: fields of the request");
            let required: BTreeSet<String> = resolve(doc, schema)["required"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|f| f.as_str().expect("a name").to_owned())
                .collect();
            assert_eq!(required, needed, "{name}: fields that must be there");
        }
    }

    let good: Vec<&String> = operation["responses"]
        .as_object()
        .expect("answers")
        .keys()
        .filter(|status| status.starts_with('2'))
        .collect();
    let expected = if route.path == "/announcement" {
        vec!["200", "204"]
    } else {
        vec![route.status]
    };
    assert_eq!(good, expected, "{name}: status");
    let answer = &operation["responses"][route.status]["content"]["application/json"]["schema"];
    if route.answer == "-" {
        assert!(answer.is_null(), "{name} answers without a body: {answer}");
        return;
    }
    let list = route
        .answer
        .strip_prefix('[')
        .and_then(|a| a.strip_suffix(']'));
    let item = if list.is_some() {
        &resolve(doc, answer)["items"]
    } else {
        answer
    };
    assert_eq!(
        fields(doc, item),
        words(list.unwrap_or(route.answer)),
        "{name}: fields of the answer"
    );
    if let Some((_, items)) = ITEMS.iter().find(|(path, _)| *path == route.path) {
        let page = resolve(doc, answer);
        let item = &resolve(doc, &page["properties"]["items"])["items"];
        assert_eq!(fields(doc, item), words(items), "{name}: fields of an item");
    }
}

/// A later module has begun to build its routes: its pack is installed, or it is done.
fn begun(owner: &str) -> bool {
    let crates = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let file = format!("acceptance_{}", owner.to_lowercase().replace('-', "_"));
    let mut folders = vec![crates.join("server/tests"), crates.join("platform/tests")];
    for entry in std::fs::read_dir(crates.join("modules")).expect("modules") {
        folders.push(entry.expect("a module").path().join("tests"));
    }
    folders
        .iter()
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .flatten()
        .any(|entry| {
            let name = entry.expect("a file").file_name();
            name.to_string_lossy().starts_with(&file)
        })
}

/// `an`: the owner, with every right and a fresh second factor.
fn an(clock: &SystemClock) -> Actor {
    Actor::User {
        id: UserId::new(),
        roles: vec![RoleKey("admin".to_owned())],
        capabilities: Capability::ALL.iter().copied().collect(),
        verified: true,
        mfa_at: Some(clock.now()),
        is_owner: true,
    }
}

mod openapi {
    use super::*;

    #[tokio::test]
    async fn all_routes_declared() {
        let printed = Command::new(env!("CARGO_BIN_EXE_vocuc"))
            .arg("openapi")
            .output()
            .expect("run vocuc openapi");
        assert!(printed.status.success());
        let doc: Value = serde_json::from_slice(&printed.stdout).expect("JSON");
        for route in ROUTES {
            check_document(&doc, route);
        }

        // These three crates declare nothing else. Routes for Release 2 stay away.
        let modules = server::modules::modules();
        let mut declared: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for part in modules
            .iter()
            .filter(|m| ["governance", "identity", "media"].contains(&m.name))
        {
            let document = serde_json::to_value((part.openapi)()).unwrap();
            for (path, item) in document["paths"].as_object().into_iter().flatten() {
                let methods = [
                    "get", "put", "post", "delete", "patch", "head", "options", "trace",
                ];
                let own = methods.iter().filter(|m| item[**m].is_object());
                declared
                    .entry(path.clone())
                    .or_default()
                    .extend(own.map(|m| (*m).to_owned()));
            }
        }
        let mut expected: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for route in ROUTES {
            expected
                .entry(format!("/api/v1{}", route.path))
                .or_default()
                .insert(route.method.to_owned());
        }
        assert_eq!(declared, expected);

        // Each route really exists, and does not pretend to work.
        let t = TestDb::new().await;
        let settings = HashMap::from([
            (
                "VOCUC_DATABASE_URL".to_owned(),
                "postgres://app@127.0.0.1:1/vocuc".to_owned(),
            ),
            ("VOCUC_PUBLIC_ORIGIN".to_owned(), ORIGIN.to_owned()),
            ("VOCUC_COOKIE_KEY".to_owned(), "01".repeat(32)),
            ("VOCUC_MFA_KEY".to_owned(), "02".repeat(32)),
        ]);
        let state = AppState {
            db: t.db.clone(),
            ports: Arc::new(Ports::default()),
            config: Arc::new(Config::from_map(&settings).expect("valid test config")),
            clock: Arc::new(SystemClock),
            registry: Arc::new(Registry::build(&modules).expect("the parts fit together")),
        };
        let app = server::http::build_router(state, &modules, axum::Router::new());
        for (number, route) in ROUTES.iter().enumerate() {
            let name = format!("{} {}", route.method, route.path);
            let mut uri = format!("/api/v1{}", route.path)
                .replace("{id}", ID)
                .replace("{key}", "comments");
            if route.path == "/media" {
                uri += "?purpose=cover";
            }
            let kind = if route.request == "*" {
                "image/webp"
            } else {
                "application/json"
            };
            // An address for each request, so that no limit counts them together.
            let address = SocketAddr::from(([203, 0, 113, u8::try_from(number).unwrap()], 9));
            let request = Request::builder()
                .method(route.method.to_uppercase().as_str())
                .uri(&uri)
                .header("content-type", kind)
                .header("content-length", route.example.len())
                .header("x-content-sha256", "00".repeat(32))
                .header("origin", ORIGIN)
                .header("cookie", "__Host-vc_csrf=acc-token")
                .header("x-csrf-token", "acc-token")
                .extension(ConnectInfo(address))
                .extension(an(&SystemClock))
                .body(Body::from(route.example))
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            let status = response.status().as_u16();
            let bytes = response.into_body().collect().await.unwrap().to_bytes();
            let body: Value = serde_json::from_slice(&bytes).unwrap_or_default();
            let code = body["error"]["code"].as_str().unwrap_or_default();
            if begun(route.owner) {
                assert_ne!(code, "server.not_found", "{name}");
                assert_ne!(code, "server.method_not_allowed", "{name}");
            } else {
                assert_eq!((status, code), (501, "server.not_built"), "{name}: {body}");
            }
        }

        // The question above can be answered with no: a wrong path and a wrong method.
        for (method, path, status) in [
            ("GET", "/api/v1/me/sessions", 404),
            ("PUT", "/api/v1/me", 405),
        ] {
            let request = Request::builder()
                .method(method)
                .uri(path)
                .header("origin", ORIGIN)
                .header("cookie", "__Host-vc_csrf=acc-token")
                .header("x-csrf-token", "acc-token")
                .body(Body::empty())
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), status, "{method} {path}");
        }
    }
}

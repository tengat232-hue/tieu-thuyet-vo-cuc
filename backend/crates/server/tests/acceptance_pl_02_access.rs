//! Acceptance tests for PL-02, part `server`: who may call a route, and the table of all
//! routes in `testdata/access/`.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/PL-02/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

#[path = "support/pl02_server.rs"]
mod support;

mod access {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use axum::body::Body;
    use axum::http::{Method, header};
    use axum::response::{IntoResponse, Response};
    use axum::routing::{get, post, put};
    use axum::{Json, Router};
    use kernel::{AppError, Capability};
    use platform::access::{Cap, FreshMfa, IfMatch, Session, Verified, etag};
    use platform::rate_limit::{RateClass, rate_class};
    use platform::{AppState, ModuleDef};
    use serde_json::{Value, json};

    use super::support::*;

    const COMMENT: u8 = Capability::CommentCreate as u8;
    const STORY: u8 = Capability::StoryCreate as u8;
    const USER_VIEW: u8 = Capability::UserView as u8;
    const SETTINGS: u8 = Capability::SettingsManage as u8;

    /// The secret word of the error with data. It must reach the browser and no log.
    const SECRET: &str = "zzchitiết";

    const OK: (u16, &str) = (200, "");
    const REQUIRED: (u16, &str) = (401, "auth.required");
    const FORBIDDEN: (u16, &str) = (403, "auth.forbidden");
    const VERIFY: (u16, &str) = (403, "auth.verify_email");
    const MFA: (u16, &str) = (403, "auth.mfa_required");

    const PROTECTED: [&str; 6] = [
        "/acc/session",
        "/acc/verified",
        "/acc/comment",
        "/acc/story",
        "/acc/users",
        "/acc/fresh",
    ];

    async fn who(Session(actor): Session) -> Json<Value> {
        Json(json!({
            "id": actor.id,
            "actor": actor.ctx.actor.user_id(),
            "requestId": actor.ctx.request_id.0,
            "now": actor.ctx.now,
        }))
    }

    async fn change(_: Session, IfMatch(version): IfMatch, id: Id) -> Response {
        if version == 7 {
            return ([(header::ETAG, etag(8))], "changed").into_response();
        }
        let mut old = AppError::conflict("request.version_conflict");
        old.status = 412;
        failed(&old.with_details(json!({ "currentVersion": 7 })), &id)
    }

    fn details() -> Value {
        json!({ "note": SECRET, "until": null, "list": [1, 2] })
    }

    async fn with_details(id: Id) -> Response {
        failed(
            &AppError::conflict("acc.details").with_details(details()),
            &id,
        )
    }

    async fn broken_with_details(id: Id) -> Response {
        let error = AppError::internal(anyhow::anyhow!("acc: the cause of it"));
        failed(&error.with_details(details()), &id)
    }

    async fn without_details(id: Id) -> Response {
        failed(&AppError::conflict("acc.plain"), &id)
    }

    fn protected(router: Router<AppState>) -> Router<AppState> {
        router
            .route("/acc/session", get(who))
            .route("/acc/verified", get(async |_: Verified| "ok"))
            .route("/acc/comment", get(async |_: Cap<COMMENT>| "ok"))
            .route("/acc/story", get(async |_: Cap<STORY>| "ok"))
            .route("/acc/users", get(async |_: Cap<USER_VIEW>| "ok"))
            .route("/acc/fresh", get(async |_: FreshMfa| "ok"))
    }

    fn matrix_routes(router: Router<AppState>) -> Router<AppState> {
        protected(router)
            .route("/acc/version", put(change))
            .route("/acc/details", get(with_details))
            .route("/acc/broken", get(broken_with_details))
            .route("/acc/plain", get(without_details))
            .route(
                "/acc/open",
                get(async || ([(header::CACHE_CONTROL, "public, max-age=60")], "ok")),
            )
    }

    async fn visit(app: &App, person: &Person, path: &str) -> Answer {
        let request = from_browser("GET", &format!("/api/v1{path}"));
        let request = by(request, person, app.now());
        app.send(request.body(Body::empty()).unwrap()).await
    }

    async fn if_match(app: &App, person: &Person, value: Option<&str>) -> Answer {
        let mut request = from_browser("PUT", "/api/v1/acc/version");
        if let Some(value) = value {
            request = request.header("if-match", value);
        }
        let request = by(request, person, app.now());
        app.send(request.body(Body::empty()).unwrap()).await
    }

    fn lists_of_capabilities() {
        let of_everybody = "library.manage comment.create rating.create report.create \
             author.profile.create story.create story.manage.own chapter.manage.own \
             media.upload comment.hide.own_story comment.reply.as_author";
        let verified = "comment.create rating.create report.create author.profile.create";
        for capability in Capability::ALL {
            let name = capability.as_str();
            let listed = |names: &str| names.split_whitespace().any(|n| n == name);
            assert_eq!(capability.needs_mfa(), !listed(of_everybody), "{name}");
            assert_eq!(capability.needs_verified(), listed(verified), "{name}");
        }
    }

    async fn versions(app: &App) {
        let missing = if_match(app, &BINH, None).await;
        assert_eq!(missing.seen(), (428, "request.precondition_required"));
        missing.assert_envelope("If-Match missing");
        let good = if_match(app, &BINH, Some("\"7\"")).await;
        assert_eq!(good.seen(), OK);
        assert_eq!(good.header("etag"), Some("\"8\""));
        for value in [
            "\"6\"",
            "*",
            "W/\"7\"",
            "7",
            "\"7",
            "7\"",
            "\"+7\"",
            "\"07\"",
            "\" 7\"",
            "\"7\", \"8\"",
            "\"\"",
            "",
            "\"abc\"",
            "\"99999999999999999999\"",
        ] {
            let old = if_match(app, &BINH, Some(value)).await;
            assert_eq!(old.seen(), (412, "request.version_conflict"), "{value}");
            old.assert_envelope(value);
        }
        // Who may not come in learns nothing about versions.
        assert_eq!(if_match(app, &GUEST, None).await.seen(), REQUIRED);
        assert_eq!(etag(0), "\"0\"");
        assert_eq!(etag(i64::MAX), "\"9223372036854775807\"");
    }

    async fn error_details(app: &App) {
        let answer = visit(app, &BINH, "/acc/details").await;
        assert_eq!(answer.seen(), (409, "acc.details"));
        assert_eq!(answer.body["error"]["details"], details());
        let broken = visit(app, &BINH, "/acc/broken").await;
        assert_eq!(broken.seen(), (500, "internal.error"));
        assert!(!broken.body.to_string().contains("the cause of it"));
        let plain = visit(app, &BINH, "/acc/plain").await;
        assert_eq!(plain.seen(), (409, "acc.plain"));
        let error = plain.body["error"].as_object().unwrap();
        assert!(!error.contains_key("details"), "{error:?}");

        let log = log_text();
        assert!(log.contains("the cause of it"), "the log is captured");
        assert!(log.contains("/api/v1/acc/details"), "the log is captured");
        assert!(!log.contains("zzchiti"), "error.details is in the log");
    }

    async fn never_stored(app: &App) {
        let own = Some("private, no-store");
        for path in [
            "/acc/open",
            "/acc/session",
            "/acc/users",
            "/acc/plain",
            "/khong-co",
        ] {
            let answer = visit(app, &BINH, path).await;
            assert_eq!(answer.header("cache-control"), own, "{path}");
        }
        let request = bare("PUT", "/api/v1/acc/version", new_address());
        let request = by(request, &BINH, app.now()).body(Body::empty()).unwrap();
        let answer = app.send(request).await;
        assert_eq!(answer.seen(), (403, "auth.csrf"));
        assert_eq!(answer.header("cache-control"), own, "without a token");
        // The page of a guest may be stored, as the route says.
        for person in [&GUEST, &SON] {
            let answer = visit(app, person, "/acc/open").await;
            assert_eq!(answer.header("cache-control"), Some("public, max-age=60"));
        }
    }

    #[tokio::test]
    async fn matrix() {
        lists_of_capabilities();
        let app = App::new(&[module(matrix_routes)], Router::new()).await;
        #[rustfmt::skip]
        let table = [
            // person       session   verified  comment    story      user.view  fresh 2FA
            (GUEST,       [REQUIRED, REQUIRED, REQUIRED,  REQUIRED,  REQUIRED,  REQUIRED]),
            (SON,         [REQUIRED, REQUIRED, REQUIRED,  REQUIRED,  REQUIRED,  REQUIRED]),
            (TU,          [REQUIRED, REQUIRED, REQUIRED,  REQUIRED,  REQUIRED,  REQUIRED]),
            (LAN,         [OK,       VERIFY,   VERIFY,    FORBIDDEN, FORBIDDEN, MFA]),
            (BINH,        [OK,       OK,       OK,        FORBIDDEN, FORBIDDEN, MFA]),
            (MAI,         [OK,       OK,       OK,        FORBIDDEN, FORBIDDEN, MFA]),
            (CHI,         [OK,       OK,       OK,        OK,        FORBIDDEN, MFA]),
            (DUNG,        [OK,       OK,       OK,        OK,        FORBIDDEN, MFA]),
            (VY,          [OK,       OK,       OK,        FORBIDDEN, MFA,       MFA]),
            (HA,          [OK,       OK,       OK,        FORBIDDEN, OK,        OK]),
            (KHOA,        [OK,       OK,       OK,        FORBIDDEN, OK,        OK]),
            (PHUC,        [OK,       OK,       OK,        OK,        OK,        OK]),
            (AN,          [OK,       OK,       OK,        OK,        OK,        OK]),
            (ONLY_ROLES,  [OK,       OK,       FORBIDDEN, FORBIDDEN, FORBIDDEN, OK]),
            (ONLY_RIGHTS, [OK,       OK,       FORBIDDEN, OK,        OK,        OK]),
        ];
        for (person, expected) in table {
            for (path, expected) in PROTECTED.into_iter().zip(expected) {
                let name = format!("{} {path}", person.name);
                let answer = visit(&app, &person, path).await;
                assert_eq!(answer.seen(), expected, "{name}");
                if expected != OK {
                    answer.assert_envelope(&name);
                }
                if expected != REQUIRED {
                    let stored = answer.header("cache-control");
                    assert_eq!(stored, Some("private, no-store"), "{name}");
                }
            }
        }

        // How old the code is.
        let ago = |secs| Mfa::Ago(Duration::from_secs(secs));
        for (mfa, users, fresh) in [
            (ago(0), OK, OK),
            (ago(599), OK, OK),
            (ago(600), OK, OK),
            (ago(601), OK, MFA),
            (ago(30 * 86_400), OK, MFA),
            (Mfa::InFuture(Duration::from_secs(1)), MFA, MFA),
            (Mfa::Never, MFA, MFA),
        ] {
            for person in [HA.with(mfa), AN.with(mfa)] {
                let name = format!("{}, {mfa:?}", person.name);
                assert_eq!(
                    visit(&app, &person, "/acc/users").await.seen(),
                    users,
                    "{name}"
                );
                assert_eq!(
                    visit(&app, &person, "/acc/fresh").await.seen(),
                    fresh,
                    "{name}"
                );
                // A right that every reader has never asks for a code.
                assert_eq!(
                    visit(&app, &person, "/acc/comment").await.seen(),
                    OK,
                    "{name}"
                );
            }
        }

        // What the handler learns.
        let actor = BINH.actor(app.now()).unwrap();
        let id = json!(actor.user_id().unwrap());
        let request = from_browser("GET", "/api/v1/acc/session")
            .header("x-request-id", "acc-pl02-who")
            .extension(actor);
        let answer = app.send(request.body(Body::empty()).unwrap()).await;
        assert_eq!(
            answer.body,
            json!({
                "id": id,
                "actor": id,
                "requestId": "acc-pl02-who",
                "now": start(),
            })
        );

        versions(&app).await;
        never_stored(&app).await;
        error_details(&app).await;
    }

    #[tokio::test]
    async fn no_middleware_means_guest() {
        let app = App::new(&[module(protected)], Router::new()).await;
        // Only the routes: no session layer, no request ID, no address.
        let naked = protected(Router::new()).with_state(app.state.clone());
        for (router, prefix) in [(naked, ""), (app.router.clone(), "/api/v1")] {
            for path in PROTECTED {
                let request = from_browser("GET", &format!("{prefix}{path}"))
                    .header("cookie", "__Host-vc_session=0123456789abcdef; vc_user=an")
                    .header("authorization", "Bearer 0123456789abcdef")
                    .header("x-user-id", kernel::UserId::new().to_string())
                    .header("x-user-roles", "admin");
                let answer = answer(router.clone(), request.body(Body::empty()).unwrap()).await;
                assert_eq!(answer.seen(), REQUIRED, "{prefix}{path}");
            }
        }
    }

    // ---- The table of all routes ------------------------------------------------------

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Code {
        NotAsked,
        On,
        Fresh,
    }

    #[derive(Clone, Debug)]
    enum Who {
        Public,
        Session,
        Verified,
        Cap(Vec<Capability>),
    }

    #[derive(Clone, Debug)]
    struct Row {
        /// The module that brought it, e.g. `CN-01`.
        file: String,
        route: String,
        who: Who,
        code: Code,
        rate: RateClass,
    }

    fn capability(text: &str) -> Result<Capability, String> {
        let name = text.strip_prefix("cap:").ok_or("access is unknown")?;
        name.parse()
    }

    impl Row {
        fn parse(file: &str, value: &Value) -> Result<Self, String> {
            let object = value.as_object().ok_or("not an object")?;
            let known = ["route", "access", "mfa", "own", "rate"];
            if let Some(key) = object.keys().find(|k| !known.contains(&k.as_str())) {
                return Err(format!("unknown key {key}"));
            }
            let text = |key: &str| value[key].as_str().ok_or(format!("{key} is missing"));
            let route = text("route")?.to_owned();
            let who = match text("access")? {
                "public" => Who::Public,
                "session" => Who::Session,
                "verified" => Who::Verified,
                other => Who::Cap(
                    other
                        .split('|')
                        .map(capability)
                        .collect::<Result<_, String>>()?,
                ),
            };
            let code = match value.get("mfa").map(|v| v.as_str()) {
                None => Code::NotAsked,
                Some(Some("on")) => Code::On,
                Some(Some("fresh")) => Code::Fresh,
                Some(_) => return Err("mfa is unknown".to_owned()),
            };
            let own = match value.get("own") {
                None => false,
                Some(Value::Bool(true)) => true,
                Some(_) => return Err("own is true or left out".to_owned()),
            };
            let rate = match text("rate")? {
                "read" => RateClass::Read,
                "auth" => RateClass::Auth,
                "write" => RateClass::Write,
                "studio" => RateClass::Studio,
                "upload" => RateClass::Upload,
                "beacon" => RateClass::Beacon,
                "staff" => RateClass::Staff,
                _ => return Err("rate is unknown".to_owned()),
            };
            let (method, path) = route.split_once(' ').ok_or("route has no method")?;
            let method: Method = method.parse().map_err(|_| "method is unknown")?;
            if rate_class(&method, path) != rate {
                return Err(format!("the limit is {:?}", rate_class(&method, path)));
            }
            if matches!(who, Who::Public) && (own || code != Code::NotAsked) {
                return Err("a public route asks for nothing".to_owned());
            }
            if let Who::Cap(all) = &who
                && all.iter().any(|c| c.needs_mfa()) != (code != Code::NotAsked)
            {
                return Err("mfa does not fit the capability".to_owned());
            }
            if path.starts_with("/admin/") && !method.is_safe() && code != Code::Fresh {
                return Err("a change below /admin/ needs a fresh code".to_owned());
            }
            Ok(Self {
                file: file.to_owned(),
                route,
                who,
                code,
                rate,
            })
        }

        /// What the access rules answer to this person; `None` lets them in.
        fn refusal(&self, person: &Person) -> Option<(u16, &'static str)> {
            if matches!(self.who, Who::Public) {
                return None;
            }
            if person.is_guest() {
                return Some(REQUIRED);
            }
            match &self.who {
                Who::Verified if !person.verified => return Some(VERIFY),
                Who::Cap(all) => {
                    let mut held = all.iter().filter(|c| person.has(**c)).peekable();
                    if held.peek().is_none() {
                        return Some(FORBIDDEN);
                    }
                    if !person.verified && held.all(|c| c.needs_verified()) {
                        return Some(VERIFY);
                    }
                }
                _ => {}
            }
            let limit = Duration::from_secs(600);
            let good = match (self.code, person.mfa) {
                (Code::NotAsked, _) | (Code::On, Mfa::Ago(_)) => true,
                (Code::Fresh, Mfa::Ago(age)) => age <= limit,
                (_, Mfa::Never | Mfa::InFuture(_)) => false,
            };
            (!good).then_some(MFA)
        }
    }

    /// All files of the folder, and what is wrong with them.
    fn read_table(folder: &Path) -> (Vec<Row>, Vec<String>) {
        let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
            .unwrap_or_else(|e| panic!("{}: {e}", folder.display()))
            .map(|entry| entry.unwrap().path())
            .collect();
        files.sort();
        let (mut rows, mut problems) = (Vec::<Row>::new(), Vec::new());
        for path in files {
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            let text = std::fs::read_to_string(&path).unwrap();
            let Some(id) = name.strip_suffix(".json") else {
                problems.push(format!("{name}: only <ID>.json belongs here"));
                continue;
            };
            let values: Vec<Value> = match serde_json::from_str(&text) {
                Ok(values) => values,
                Err(error) => {
                    problems.push(format!("{name}: {error}"));
                    continue;
                }
            };
            let mut before = String::new();
            for value in &values {
                match Row::parse(id, value) {
                    Ok(row) => {
                        if row.route < before {
                            problems.push(format!("{}: not sorted", row.route));
                        }
                        if let Some(twin) = rows.iter().find(|r| r.route == row.route) {
                            let first = &twin.file;
                            problems.push(format!("{}: in {first} and {id}", row.route));
                        }
                        before.clone_from(&row.route);
                        rows.push(row);
                    }
                    Err(error) => problems.push(format!("{}: {error}", value["route"])),
                }
            }
        }
        (rows, problems)
    }

    /// Rows and routes, both ways. `done` is the folder `work/done`.
    fn compare(rows: &[Row], declared: &BTreeSet<String>, done: &Path) -> Vec<String> {
        let mut problems = Vec::new();
        for route in declared {
            if !rows.iter().any(|row| row.route == *route) {
                problems.push(format!("{route}: has no row in testdata/access/"));
            }
        }
        for row in rows {
            let finished = done.join(format!("{}.md", row.file)).exists();
            if finished && !declared.contains(&row.route) {
                problems.push(format!(
                    "{}: {} is done, but there is no such route",
                    row.route, row.file
                ));
            }
        }
        problems
    }

    fn uri(route: &str) -> (String, String) {
        let (method, path) = route.split_once(' ').unwrap();
        let mut uri = String::from("/api/v1");
        for part in path.split('/').skip(1) {
            uri.push('/');
            uri.push_str(match part {
                "{key}" if path.contains("/settings/") => "moderation.prereview",
                "{key}" => "comments",
                "{slug}" => "khong-co-truyen-nay",
                "{number}" => "1",
                part if part.starts_with('{') => "0194c8a0-0000-7000-8000-000000000001",
                part => part,
            });
        }
        if route == "POST /media" {
            uri.push_str("?purpose=cover");
        }
        (method.to_owned(), uri)
    }

    /// Calls one route as everybody and compares with its row.
    async fn call_as_everybody(app: &App, row: &Row) -> Vec<String> {
        let mut people = vec![GUEST, LAN, BINH, CHI, VY, HA, KHOA, PHUC, AN];
        if row.code != Code::NotAsked {
            let old = Mfa::Ago(Duration::from_secs(11 * 60));
            people.extend([HA.with(old), KHOA.with(old), PHUC.with(old), AN.with(old)]);
        }
        let mut answers = Vec::new();
        for person in &people {
            let (method, uri) = uri(&row.route);
            let kind = if row.route == "POST /media" {
                "image/webp"
            } else {
                "application/json"
            };
            let mut request = from_browser(&method, &uri).header("content-type", kind);
            if method != "GET" {
                request = request.header("if-match", "\"1\"");
            }
            let request = by(request, person, app.now());
            let body = if method == "GET" { "" } else { "{}" };
            let answer = app.send(request.body(Body::from(body)).unwrap()).await;
            answers.push((answer.status, answer.code().to_owned()));
        }
        const NOT_BUILT: (u16, &str) = (501, "server.not_built");
        if answers.iter().all(|(s, c)| (*s, c.as_str()) == NOT_BUILT) {
            return Vec::new();
        }
        let mut problems = Vec::new();
        for (person, (status, code)) in people.iter().zip(&answers) {
            let seen = (*status, code.as_str());
            let good = match row.refusal(person) {
                Some(refusal) => seen == refusal,
                None => {
                    let of_access = [
                        "auth.required",
                        "auth.forbidden",
                        "auth.verify_email",
                        "auth.mfa_required",
                        "auth.csrf",
                    ];
                    // A login with a wrong password is not refused by the access rules.
                    let of_use_case = row.rate == RateClass::Auth
                        && !code.is_empty()
                        && !of_access.contains(&seen.1);
                    let refused = matches!(status, 401 | 403) && !of_use_case;
                    let absent = ["server.not_found", "server.method_not_allowed"];
                    !refused && !matches!(status, 429 | 501) && !absent.contains(&seen.1)
                }
            };
            if !good {
                problems.push(format!(
                    "{}: {} (code {:?}) got {seen:?}, the row says {:?}",
                    row.route,
                    person.name,
                    person.mfa,
                    row.refusal(person)
                ));
            }
        }
        problems
    }

    async fn call_all(modules: &[ModuleDef], rows: &[Row]) -> Vec<String> {
        let app = App::new(modules, Router::new()).await;
        let mut problems = Vec::new();
        for row in rows {
            problems.extend(call_as_everybody(&app, row).await);
        }
        problems
    }

    /// All routes of the document that `vocuc openapi` prints.
    fn declared(modules: &[ModuleDef]) -> BTreeSet<String> {
        let mut routes = BTreeSet::new();
        for module in modules {
            let document = serde_json::to_value((module.openapi)()).unwrap();
            for (path, item) in document["paths"].as_object().into_iter().flatten() {
                let path = path.strip_prefix("/api/v1").expect("below /api/v1");
                for method in ["get", "put", "post", "delete", "patch", "head", "options"] {
                    if item[method].is_object() {
                        routes.insert(format!("{} {path}", method.to_uppercase()));
                    }
                }
            }
        }
        routes
    }

    // ---- The check itself finds what it must find -------------------------------------

    const INVENTED: &str = r#"[
        {"route": "GET /acc/later", "access": "cap:user.view", "mfa": "on", "rate": "read"},
        {"route": "GET /acc/mine", "access": "session", "own": true, "rate": "read"},
        {"route": "GET /acc/open", "access": "public", "rate": "read"},
        {"route": "GET /acc/users", "access": "cap:user.view", "mfa": "on", "rate": "read"},
        {"route": "POST /acc/comments", "access": "cap:comment.create", "rate": "write"},
        {"route": "POST /acc/verified", "access": "verified", "rate": "write"},
        {"route": "POST /auth/acc", "access": "session", "rate": "auth"},
        {"route": "PUT /admin/acc/{id}", "access": "cap:settings.manage", "mfa": "fresh", "rate": "staff"}
    ]"#;

    async fn later(id: Id) -> Response {
        let mut error = AppError::conflict("server.not_built");
        error.status = 501;
        failed(&error, &id)
    }

    async fn wrong_password(_: Session, id: Id) -> Response {
        failed(&AppError::forbidden("auth.bad_credentials"), &id)
    }

    async fn later_only_for_an(user: Cap<USER_VIEW>, id: Id) -> Response {
        match user.0.ctx.actor {
            kernel::Actor::User { is_owner: true, .. } => later(id).await,
            _ => "ok".into_response(),
        }
    }

    async fn refuses_everybody(_: Session, id: Id) -> Response {
        failed(&AppError::forbidden("auth.forbidden"), &id)
    }

    /// Correct but for the route `faulty`, which has the handler given with it.
    fn invented(
        router: Router<AppState>,
        faulty: &str,
        handler: axum::routing::MethodRouter<AppState>,
    ) -> Router<AppState> {
        let right: [(&str, axum::routing::MethodRouter<AppState>); 8] = [
            ("/acc/later", get(later)),
            ("/acc/mine", get(async |_: Session| "ok")),
            ("/acc/open", get("ok")),
            ("/acc/users", get(async |_: Cap<USER_VIEW>| "ok")),
            ("/acc/comments", post(async |_: Cap<COMMENT>| "ok")),
            ("/acc/verified", post(async |_: Verified| "ok")),
            ("/auth/acc", post(wrong_password)),
            (
                "/admin/acc/{id}",
                put(async |_: Cap<SETTINGS>, _: FreshMfa| "ok"),
            ),
        ];
        right
            .into_iter()
            .filter(|(path, _)| *path != faulty)
            .fold(router, |router, (path, handler)| {
                router.route(path, handler)
            })
            .merge(match faulty {
                "" => Router::new(),
                path => Router::new().route(path, handler),
            })
    }

    async fn the_calls_find_faults(rows: &[Row]) {
        type Routes = fn(Router<AppState>) -> Router<AppState>;
        let good: Routes = |r| invented(r, "", get("unused"));
        let none = call_all(&[module(good)], rows).await;
        assert!(none.is_empty(), "{none:#?}");

        // The route, the person who shows it, and the fault.
        let faults: [(&str, &str, Routes); 11] = [
            ("GET /acc/mine", "guest", |r| {
                invented(r, "/acc/mine", get("ok"))
            }),
            ("GET /acc/open", "guest", |r| {
                invented(r, "/acc/open", get(async |_: Session| "ok"))
            }),
            ("GET /acc/users", "vy", |r| {
                invented(r, "/acc/users", get(async |_: Session| "ok"))
            }),
            ("GET /acc/users", "an", |r| {
                invented(r, "/acc/users", get(later_only_for_an))
            }),
            ("GET /acc/users", "an", |r| {
                invented(r, "/acc/users", get(refuses_everybody))
            }),
            ("GET /acc/later", "an", |r| {
                invented(r, "/acc/later", get(later_only_for_an))
            }),
            ("POST /acc/comments", "lan", |r| {
                invented(r, "/acc/comments", post(async |_: Session| "ok"))
            }),
            ("POST /acc/verified", "lan", |r| {
                invented(r, "/acc/verified", post(async |_: Session| "ok"))
            }),
            ("POST /auth/acc", "binh", |r| {
                invented(r, "/auth/acc", post(refuses_everybody))
            }),
            // Only a code from 11 minutes ago shows this one.
            ("PUT /admin/acc/{id}", "an (code Ago(660s))", |r| {
                invented(r, "/admin/acc/{id}", put(async |_: Cap<SETTINGS>| "ok"))
            }),
            // Declared, but not mounted.
            ("GET /acc/mine", "binh", |r| {
                invented(r, "/acc/mine", post("ok"))
            }),
        ];
        for (number, (route, person, routes)) in faults.into_iter().enumerate() {
            let found = call_all(&[module(routes)], rows).await;
            let expected = format!("{route}: {person}");
            assert!(
                found.iter().any(|p| p.starts_with(&expected)),
                "fault {number} at {route} is not found: {found:#?}"
            );
            assert!(found.iter().all(|p| p.starts_with(route)), "{found:#?}");
        }
    }

    /// A folder of this test alone.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let name = format!("vocuc-acc-pl02-{}", kernel::UserId::new());
            let folder = std::env::temp_dir().join(name);
            std::fs::create_dir(&folder).unwrap();
            Self(folder)
        }

        fn with(files: &[(&str, &str)]) -> Self {
            let folder = Self::new();
            for (name, text) in files {
                std::fs::write(folder.0.join(name), text).unwrap();
            }
            folder
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn the_comparison_finds_faults() -> Vec<Row> {
        let table = Folder::with(&[("ZZ-01.json", INVENTED)]);
        let (rows, problems) = read_table(&table.0);
        assert!(problems.is_empty(), "{problems:#?}");
        assert_eq!(rows.len(), 8);
        let all: BTreeSet<String> = rows.iter().map(|r| r.route.clone()).collect();
        let (open, done) = (Folder::new(), Folder::with(&[("ZZ-01.md", "")]));
        let other = Folder::with(&[("ZZ-02.md", "")]);
        for work in [&open, &done] {
            assert_eq!(compare(&rows, &all, &work.0), Vec::<String>::new());
        }

        // A row without a route: only while its module is not done.
        let mut fewer = all.clone();
        fewer.remove("GET /acc/mine");
        assert_eq!(compare(&rows, &fewer, &open.0), Vec::<String>::new());
        assert_eq!(compare(&rows, &fewer, &other.0), Vec::<String>::new());
        let found = compare(&rows, &fewer, &done.0);
        assert!(
            found.len() == 1 && found[0].starts_with("GET /acc/mine:"),
            "{found:?}"
        );
        // A route without a row: never. The method counts.
        for new in ["GET /acc/new", "DELETE /acc/mine"] {
            let mut more = all.clone();
            more.insert(new.to_owned());
            for work in [&open, &done] {
                let found = compare(&rows, &more, &work.0);
                assert!(found.len() == 1 && found[0].starts_with(new), "{found:?}");
            }
        }

        // One route in two files.
        let twin = r#"[{"route": "GET /acc/mine", "access": "public", "rate": "read"}]"#;
        let two = Folder::with(&[("ZZ-01.json", INVENTED), ("ZZ-02.json", twin)]);
        let found = read_table(&two.0).1;
        assert_eq!(found, ["GET /acc/mine: in ZZ-01 and ZZ-02"]);

        // Rows that say something impossible.
        for bad in [
            r#"{"route": "GET /a", "access": "public", "rate": "write"}"#,
            r#"{"route": "GET /a", "access": "public", "rate": "fast"}"#,
            r#"{"route": "GET /a", "access": "public"}"#,
            r#"{"route": "GET /a", "rate": "read"}"#,
            r#"{"route": "GET /a", "access": "everybody", "rate": "read"}"#,
            r#"{"route": "GET /a", "access": "cap:user.love", "rate": "read"}"#,
            r#"{"route": "GET /a", "access": "cap:user.view", "rate": "read"}"#,
            r#"{"route": "GET /a", "access": "cap:user.view", "mfa": "old", "rate": "read"}"#,
            r#"{"route": "GET /a", "access": "public", "own": true, "rate": "read"}"#,
            r#"{"route": "GET /a", "access": "session", "own": false, "rate": "read"}"#,
            r#"{"route": "GET /a", "access": "session", "rate": "read", "note": "x"}"#,
            r#"{"route": "PUT /admin/a", "access": "cap:user.ban", "mfa": "on", "rate": "staff"}"#,
        ] {
            let folder = Folder::with(&[("ZZ-01.json", &format!("[{bad}]"))]);
            let (rows, problems) = read_table(&folder.0);
            assert_eq!((rows.len(), problems.len()), (0, 1), "{bad}");
        }
        let unsorted = r#"[{"route": "GET /b", "access": "public", "rate": "read"},
                           {"route": "GET /a", "access": "public", "rate": "read"}]"#;
        let folder = Folder::with(&[("ZZ-01.json", unsorted)]);
        assert_eq!(read_table(&folder.0).1, ["GET /a: not sorted"]);
        let folder = Folder::with(&[("ZZ-01.txt", INVENTED), ("ZZ-02.json", "{")]);
        assert_eq!(read_table(&folder.0).1.len(), 2);
        rows
    }

    #[tokio::test]
    async fn every_route_has_a_row() {
        let invented = the_comparison_finds_faults();
        the_calls_find_faults(&invented).await;

        // The real table and the real routes.
        let (rows, mut problems) = read_table(&repo_root().join("testdata/access"));
        let modules = server::modules::modules();
        let declared = declared(&modules);
        assert!(declared.contains("POST /reads"), "{declared:?}");
        problems.extend(compare(&rows, &declared, &repo_root().join("work/done")));
        let built: Vec<Row> = rows
            .iter()
            .filter(|row| declared.contains(&row.route))
            .cloned()
            .collect();
        problems.extend(call_all(&modules, &built).await);
        assert!(problems.is_empty(), "{problems:#?}");

        // The files of this pack are complete, whether or not CN-01 is there.
        let mut per_file = BTreeMap::<&str, usize>::new();
        for row in &rows {
            *per_file.entry(row.file.as_str()).or_default() += 1;
        }
        assert_eq!(per_file.get("M0"), Some(&4));
        assert_eq!(per_file.get("CN-01"), Some(&30));
    }
}

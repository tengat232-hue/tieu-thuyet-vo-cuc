//! Acceptance tests for PL-02, part `server`: limits of every route, CSRF, size, time and
//! number of requests.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/PL-02/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

#[path = "support/pl02_server.rs"]
mod support;

use std::net::IpAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::Method;
use axum::routing::{get, patch, post};
use kernel::{Actor, UserId};
use platform::AppState;
use support::{App, from_browser, module};

mod ratelimit {
    use platform::rate_limit::{RateClass, rate_class};
    use support::{Answer, BINH, PROXY, bare, by, new_address, with_token};

    use super::*;

    static CALLS: AtomicUsize = AtomicUsize::new(0);

    async fn count() -> &'static str {
        CALLS.fetch_add(1, Ordering::SeqCst);
        "ok"
    }

    fn routes(router: Router<AppState>) -> Router<AppState> {
        router
            .route("/stories", get(count))
            .route("/auth/login", post(count))
            .route("/comments", post(count))
            .route("/studio/stories", post(count))
            .route("/media", post(count))
            .route("/reads", post(count))
            .route("/mod/cases", get(count))
            // No table names this one.
            .route("/acc/unnamed", get(count).post(count))
    }

    struct Limit {
        class: RateClass,
        method: &'static str,
        path: &'static str,
        /// Burst, and milliseconds for one more request.
        address: (usize, u64),
        account: (usize, u64),
    }

    #[rustfmt::skip]
    const LIMITS: &[Limit] = &[
        l(RateClass::Read, "GET", "/stories", (300, 100), (100, 200)),
        l(RateClass::Auth, "POST", "/auth/login", (10, 6_000), (5, 12_000)),
        l(RateClass::Write, "POST", "/comments", (60, 500), (30, 2_000)),
        l(RateClass::Studio, "POST", "/studio/stories", (240, 125), (60, 500)),
        l(RateClass::Upload, "POST", "/media", (100, 864_000), (20, 4_320_000)),
        l(RateClass::Beacon, "POST", "/reads", (2_000, 10), (60, 500)),
        l(RateClass::Staff, "GET", "/mod/cases", (300, 100), (100, 200)),
        l(RateClass::Read, "GET", "/acc/unnamed", (300, 100), (100, 200)),
        l(RateClass::Write, "POST", "/acc/unnamed", (60, 500), (30, 2_000)),
    ];

    const fn l(
        class: RateClass,
        method: &'static str,
        path: &'static str,
        address: (usize, u64),
        account: (usize, u64),
    ) -> Limit {
        Limit {
            class,
            method,
            path,
            address,
            account,
        }
    }

    /// Who sends a request.
    #[derive(Clone)]
    struct Caller {
        peer: IpAddr,
        real_ip: Option<IpAddr>,
        actor: Option<Actor>,
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn through_nginx(address: IpAddr) -> Caller {
        Caller {
            peer: ip(PROXY),
            real_ip: Some(address),
            actor: None,
        }
    }

    fn directly(peer: &str) -> Caller {
        Caller {
            peer: ip(peer),
            real_ip: None,
            actor: None,
        }
    }

    async fn call(app: &App, method: &str, path: &str, from: &Caller) -> Answer {
        let mut request = with_token(bare(method, &format!("/api/v1{path}"), from.peer));
        if let Some(address) = from.real_ip {
            request = request.header("x-real-ip", address.to_string());
        }
        if let Some(actor) = &from.actor {
            request = request.extension(actor.clone());
        }
        app.send(request.body(Body::empty()).unwrap()).await
    }

    /// Whether the handler ran; a refusal must have the right form.
    async fn passes(app: &App, limit: &Limit, from: &Caller, wait_ms: u64) -> bool {
        let name = format!("{} {}", limit.method, limit.path);
        let before = CALLS.load(Ordering::SeqCst);
        let answer = call(app, limit.method, limit.path, from).await;
        let ran = CALLS.load(Ordering::SeqCst) - before;
        if ran == 1 {
            assert_eq!(answer.seen(), (200, ""), "{name}");
            return true;
        }
        if limit.class == RateClass::Beacon {
            assert_eq!(answer.status, 204, "{name}: a script learns nothing");
            assert_eq!(answer.body, "");
            assert_eq!(answer.header("retry-after"), None);
            return false;
        }
        assert_eq!(answer.seen(), (429, "request.rate_limited"), "{name}");
        answer.assert_envelope(&name);
        assert_eq!(
            answer.header("retry-after"),
            Some(wait_ms.div_ceil(1_000).to_string().as_str()),
            "{name}"
        );
        false
    }

    /// Exactly `burst` requests pass, and one more after the time for one.
    async fn exactly(
        app: &App,
        limit: &Limit,
        (burst, one_ms): (usize, u64),
        from: impl Fn() -> Caller,
    ) {
        let name = format!("{} {} {burst}", limit.method, limit.path);
        for n in 0..burst {
            assert!(passes(app, limit, &from(), one_ms).await, "{name}: #{n}");
        }
        assert!(
            !passes(app, limit, &from(), one_ms).await,
            "{name}: one more"
        );
        app.clock.advance(Duration::from_millis(one_ms));
        assert!(passes(app, limit, &from(), one_ms).await, "{name}: later");
        assert!(
            !passes(app, limit, &from(), one_ms).await,
            "{name}: only one"
        );
    }

    fn classes() {
        #[rustfmt::skip]
        let table = [
            (RateClass::Upload, "POST /media"),
            (RateClass::Beacon, "POST /reads|POST /presence|PUT /me/progress/{storyId}"),
            (RateClass::Auth, "POST /auth/register|POST /auth/login|POST /auth/login/2fa|POST /auth/reauth|\
                POST /auth/password-reset|POST /auth/password-reset/confirm|POST /auth/verify-email|\
                POST /auth/verify-email/resend|POST /me/password|POST /me/2fa/setup|POST /me/2fa/enable|\
                POST /me/2fa/disable|DELETE /me|POST /takedown-requests"),
            (RateClass::Studio, "GET /studio/stories|POST /studio/stories|PATCH /studio/chapters/{id}|\
                DELETE /studio/stories/{id}|GET /studio/stats|POST /studio/stories/{id}/import"),
            (RateClass::Staff, "GET /mod/cases|POST /mod/cases/{id}/claim|GET /admin/users|\
                PUT /admin/flags/{key}|DELETE /admin/announcement"),
            (RateClass::Read, "GET /stories|HEAD /stories|GET /stories/{slug}|GET /auth/csrf|GET /me|\
                GET /media/{id}|GET /me/bookmarks|GET /models|GET /administrators|GET /announcement"),
            (RateClass::Write, "POST /auth/logout|PATCH /me|POST /comments|PUT /me/library/{storyId}|\
                POST /me/progress/merge|DELETE /me/bookmarks/{id}|PUT /media/{id}|DELETE /media/{id}|\
                PUT /reads|POST /mediator|POST /reads/x|DELETE /me/progress/{storyId}"),
        ];
        for (class, routes) in table {
            for route in routes.split('|') {
                let (method, path) = route.split_once(' ').unwrap();
                let method: Method = method.parse().unwrap();
                assert_eq!(rate_class(&method, path), class, "{route}");
            }
        }
    }

    /// Which requests count as pages that the web container renders.
    async fn direct_calls(app: &App) {
        let read = &LIMITS[0];
        let auth = &LIMITS[1];
        // The web container: no limit per address for reading, whatever headers it sends.
        for peer in [
            "172.30.0.5",
            "10.1.2.3",
            "192.168.7.7",
            "127.0.0.1",
            "::1",
            "fd00::5",
        ] {
            let from = directly(peer);
            for n in 0..350 {
                assert!(passes(app, read, &from, 100).await, "{peer}: #{n}");
            }
        }
        let forged = |n: u32| Caller {
            real_ip: Some(IpAddr::V4((0x0C00_0000 + n).into())),
            ..directly("172.30.0.6")
        };
        for n in 0..350 {
            assert!(
                passes(app, read, &forged(n), 100).await,
                "false X-Real-IP, #{n}"
            );
        }
        // All other limits hold for it, and a false X-Real-IP is no other address.
        for n in 0..10 {
            assert!(passes(app, auth, &forged(n), 6_000).await, "#{n}");
        }
        assert!(!passes(app, auth, &forged(10), 6_000).await);
        let binh = by(bare("GET", "/", new_address()), &BINH, app.now());
        let actor = binh.extensions_ref().unwrap().get::<Actor>().cloned();
        let member = Caller {
            actor,
            ..directly("172.30.0.5")
        };
        exactly(app, read, read.account, || member.clone()).await;

        // Nobody else gets the mark.
        for from in [
            directly("198.51.100.7"),
            directly("100.64.0.1"), // shared by the readers of a mobile network
            directly("172.32.0.1"),
            Caller {
                real_ip: Some(ip("172.30.0.5")),
                ..directly("198.51.100.8")
            },
            through_nginx(ip("10.0.0.9")),
            through_nginx(ip("127.0.0.1")),
        ] {
            exactly(app, read, read.address, || from.clone()).await;
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn every_route_is_limited() {
        classes();
        let app = App::new(&[module(routes)], Router::new()).await;
        for limit in LIMITS {
            assert_eq!(
                rate_class(&limit.method.parse().unwrap(), limit.path),
                limit.class
            );
            // One address, nobody logged in.
            let guest = through_nginx(new_address());
            exactly(&app, limit, limit.address, || guest.clone()).await;
            let neighbour = through_nginx(new_address());
            assert!(passes(&app, limit, &neighbour, 0).await, "another address");

            // One account with a new address each time.
            let actor = Actor::User {
                id: UserId::new(),
                roles: Vec::new(),
                capabilities: Default::default(),
                verified: true,
                mfa_at: None,
                is_owner: false,
            };
            let member = || Caller {
                actor: Some(actor.clone()),
                ..through_nginx(new_address())
            };
            exactly(&app, limit, limit.account, member).await;
        }
        // The classes of one address count apart.
        let one = through_nginx(new_address());
        for limit in &LIMITS[..7] {
            exactly(&app, limit, limit.address, || one.clone()).await;
        }
        // Looking for routes that do not exist is reading.
        let guest = through_nginx(new_address());
        for _ in 0..300 {
            let answer = call(&app, "GET", "/acc/khong-co", &guest).await;
            assert_eq!(answer.seen(), (404, "server.not_found"));
        }
        let answer = call(&app, "GET", "/acc/khong-co-2", &guest).await;
        assert_eq!(answer.seen(), (429, "request.rate_limited"));
        assert!(!passes(&app, &LIMITS[0], &guest, 100).await);
        // Outside /api/v1 nothing is counted.
        for _ in 0..350 {
            let request = bare("GET", "/health", ip("198.51.100.9"));
            let answer = app.send(request.body(Body::empty()).unwrap()).await;
            assert_eq!(answer.status, 200);
        }
        direct_calls(&app).await;
    }
}

mod csrf {
    use support::{Answer, ORIGIN, TOKEN, bare, new_address};

    use super::*;

    static CALLS: AtomicUsize = AtomicUsize::new(0);

    async fn count() -> &'static str {
        CALLS.fetch_add(1, Ordering::SeqCst);
        "ok"
    }

    fn routes(router: Router<AppState>) -> Router<AppState> {
        let all = || get(count).post(count).put(count).patch(count).delete(count);
        router
            .route("/acc/change", all())
            .route("/acc/only-read", get(count))
            .route("/reads", post(count).put(count))
            .route("/presence", post(count).delete(count))
            .route("/reads/x", post(count))
            .route("/reads-x", post(count))
            .route("/readsx", post(count))
            .route("/presence/{id}", post(count))
            .route("/presences", post(count))
            .route("/acc/reads", post(count))
            .route("/Reads", post(count))
    }

    /// Sends it and says whether the handler ran.
    async fn send(
        app: &App,
        method: &str,
        uri: &str,
        cookie: Option<&str>,
        header: Option<&str>,
        origin: Option<&str>,
    ) -> (bool, Answer) {
        let mut request = bare(method, uri, new_address());
        for (name, value) in [
            ("cookie", cookie),
            ("x-csrf-token", header),
            ("origin", origin),
        ] {
            if let Some(value) = value {
                request = request.header(name, value);
            }
        }
        let before = CALLS.load(Ordering::SeqCst);
        let answer = app.send(request.body(Body::empty()).unwrap()).await;
        (CALLS.load(Ordering::SeqCst) > before, answer)
    }

    #[tokio::test]
    async fn table() {
        let extra = Router::new().route("/__test/out", post(count));
        let app = App::new(&[module(routes)], extra).await;
        let change = "/api/v1/acc/change";
        let cookie = format!("a=1; __Host-vc_csrf={TOKEN}; b=2");
        let other = TOKEN.replace("k3v0", "k3v1");
        let last = format!("{}p", &TOKEN[..TOKEN.len() - 1]);
        let right = Some(cookie.as_str());

        let longer = format!("{TOKEN}a");
        let another = format!("vc_csrf={TOKEN}");
        let lookalike = format!("x__Host-vc_csrf={TOKEN}");
        let tokens: [(&str, Option<&str>, Option<&str>); 13] = [
            ("right", right, Some(TOKEN)),
            ("wrong", right, Some(&other)),
            ("wrong at the end", right, Some(&last)),
            ("too short", right, Some(&TOKEN[..20])),
            ("too long", right, Some(&longer)),
            ("missing", None, None),
            ("only in the cookie", right, None),
            ("only in the header", None, Some(TOKEN)),
            ("empty header", right, Some("")),
            ("both empty", Some("__Host-vc_csrf="), Some("")),
            ("cookie without a value", Some("__Host-vc_csrf"), Some("")),
            ("another cookie", Some(&another), Some(TOKEN)),
            ("a longer name", Some(&lookalike), Some(TOKEN)),
        ];
        let origins: [(&str, Option<&str>); 11] = [
            ("right", Some(ORIGIN)),
            ("foreign", Some("https://evil.example")),
            ("missing", None),
            ("null", Some("null")),
            ("another port", Some("https://thuvienvocuc.example:444")),
            ("http", Some("http://thuvienvocuc.example")),
            (
                "ours at the start",
                Some("https://thuvienvocuc.example.evil.example"),
            ),
            ("ours at the end", Some("https://evil-thuvienvocuc.example")),
            ("a subdomain", Some("https://a.thuvienvocuc.example")),
            ("no scheme", Some("thuvienvocuc.example")),
            ("empty", Some("")),
        ];
        for method in ["POST", "PUT", "PATCH", "DELETE"] {
            for (token, cookie, header) in tokens {
                for (origin, origin_header) in origins {
                    let name = format!("{method}, token {token}, origin {origin}");
                    let (ran, answer) =
                        send(&app, method, change, cookie, header, origin_header).await;
                    if token == "right" && origin == "right" {
                        assert!(ran, "{name}");
                        assert_eq!(answer.seen(), (200, ""), "{name}");
                    } else {
                        assert_eq!(answer.seen(), (403, "auth.csrf"), "{name}");
                        answer.assert_envelope(&name);
                        assert!(!ran, "{name}");
                    }
                }
            }
        }

        // Reading is not checked.
        for method in ["GET", "HEAD"] {
            for origin in [None, Some("https://evil.example")] {
                let (ran, answer) = send(&app, method, change, None, None, origin).await;
                assert_eq!((ran, answer.status), (true, 200), "{method} {origin:?}");
            }
        }

        // Exactly two routes are exempt: they check the origin on their own.
        for (method, path, exempt) in [
            ("POST", "/reads", true),
            ("POST", "/presence", true),
            ("PUT", "/reads", false),
            ("DELETE", "/presence", false),
            ("POST", "/reads/x", false),
            ("POST", "/reads-x", false),
            ("POST", "/readsx", false),
            ("POST", "/presence/reads", false),
            ("POST", "/presences", false),
            ("POST", "/acc/reads", false),
            ("POST", "/Reads", false),
        ] {
            let uri = format!("/api/v1{path}");
            let (ran, answer) = send(&app, method, &uri, None, None, None).await;
            assert_eq!(ran, exempt, "{method} {path}");
            let expected = if exempt {
                (200, "")
            } else {
                (403, "auth.csrf")
            };
            assert_eq!(answer.seen(), expected, "{method} {path}");
            let (ran, _) = send(&app, method, &uri, right, Some(TOKEN), Some(ORIGIN)).await;
            assert!(ran, "{method} {path} with the token");
        }

        // The check comes before the route: without a token nobody learns what exists.
        for (method, path, status) in [
            ("DELETE", "/acc/only-read", 405),
            ("POST", "/acc/khong-co", 404),
        ] {
            let uri = format!("/api/v1{path}");
            let (_, answer) = send(&app, method, &uri, None, None, None).await;
            assert_eq!(answer.seen(), (403, "auth.csrf"), "{method} {path}");
            let (_, answer) = send(&app, method, &uri, right, Some(TOKEN), Some(ORIGIN)).await;
            assert_eq!(answer.status, status, "{method} {path}");
        }

        // Outside /api/v1 nothing is checked.
        let (ran, answer) = send(&app, "POST", "/__test/out", None, None, None).await;
        assert_eq!((ran, answer.status), (true, 200));
    }
}

mod body {
    use std::io;
    use std::sync::Arc;

    use axum::http::Request;
    use platform::access::Session;
    use support::{Answer, CHI, GUEST, Person, answer, by, in_pieces};
    use tokio::sync::{Notify, mpsc};
    use tokio::task::JoinHandle;

    use super::*;

    const KB: usize = 1_024;
    const MB: usize = 1_024 * KB;

    static CALLS: AtomicUsize = AtomicUsize::new(0);

    async fn open(body: Bytes) -> String {
        CALLS.fetch_add(1, Ordering::SeqCst);
        body.len().to_string()
    }

    /// Opens for a handler that has read its body and still works with it.
    static WORK_ENDS: Notify = Notify::const_new();

    async fn closed(_: Session, body: Bytes) -> String {
        let works = body == "work";
        let answer = open(body).await;
        if works {
            WORK_ENDS.notified().await;
        }
        answer
    }

    fn routes(router: Router<AppState>) -> Router<AppState> {
        router
            .route("/reads", post(open))
            .route("/presence", post(open))
            .route("/acc/new", post(open).put(open).patch(open))
            .route("/studio/stories", post(closed))
            .route("/studio/chapters/{id}", patch(closed).put(closed))
            .route("/studio/chapters/{id}/publish", post(closed))
            .route("/studio/stories/{id}/chapters", post(closed))
            .route("/studio/stories/{id}/import", post(closed))
            .route("/media", post(closed))
            .route("/media/{id}", patch(closed))
    }

    const SIZES: &[(&str, &str, usize)] = &[
        ("POST", "/reads", KB),
        ("POST", "/presence", KB),
        ("PATCH", "/studio/chapters/7", 512 * KB),
        ("POST", "/studio/stories/7/chapters", 512 * KB),
        ("POST", "/media", 5 * MB),
        ("POST", "/studio/stories/7/import", 20 * MB),
        // Named in no table: 64 KB, also next to a large one.
        ("POST", "/acc/new", 64 * KB),
        ("PUT", "/acc/new", 64 * KB),
        ("PATCH", "/acc/new", 64 * KB),
        ("POST", "/studio/stories", 64 * KB),
        ("PUT", "/studio/chapters/7", 64 * KB),
        ("POST", "/studio/chapters/7/publish", 64 * KB),
        ("PATCH", "/media/7", 64 * KB),
    ];

    fn request(app: &App, person: &Person, method: &str, path: &str, body: Body) -> Request<Body> {
        let request = from_browser(method, &format!("/api/v1{path}"));
        by(request, person, app.now()).body(body).unwrap()
    }

    /// A body that stays open, and the request that sends it.
    struct Held {
        pieces: mpsc::Sender<Result<Bytes, io::Error>>,
        request: JoinHandle<Answer>,
    }

    impl Held {
        /// Returns when the server has begun to read the body.
        async fn begin(app: &App, method: &str, path: &str) -> Self {
            let (pieces, receiver) = mpsc::channel(1);
            let stream = futures::stream::unfold(receiver, |mut receiver| async move {
                receiver.recv().await.map(|piece| (piece, receiver))
            });
            let request = request(app, &CHI, method, path, Body::from_stream(stream));
            let request = tokio::spawn(answer(app.router.clone(), request));
            for n in 0..2 {
                // There is room for one: the second fits when the first has been read.
                let piece = pieces.send(Ok(Bytes::from_static(b"a")));
                tokio::time::timeout(Duration::from_secs(5), piece)
                    .await
                    .unwrap_or_else(|_| panic!("{method} {path}: nobody reads piece {n}"))
                    .unwrap_or_else(|_| panic!("{method} {path}: refused at piece {n}"));
            }
            Self { pieces, request }
        }

        async fn end(self) -> Answer {
            drop(self.pieces);
            self.request.await.expect("the request")
        }
    }

    async fn sizes(app: &App) {
        for (method, path, limit) in SIZES.iter().copied() {
            for pieces in [false, true] {
                let name = format!("{method} {path}, pieces: {pieces}");
                let send = |length: usize| {
                    let body = if pieces {
                        in_pieces(length)
                    } else {
                        Body::from(vec![b'a'; length])
                    };
                    let mut request = request(app, &CHI, method, path, body);
                    if !pieces {
                        request
                            .headers_mut()
                            .insert("content-length", length.into());
                    }
                    app.send(request)
                };
                for length in [0, limit] {
                    let good = send(length).await;
                    assert_eq!(good.seen(), (200, ""), "{name}: {length}");
                    assert_eq!(good.body, length, "{name}: the whole body arrives");
                }
                let before = CALLS.load(Ordering::SeqCst);
                let refused = send(limit + 1).await;
                assert_eq!(refused.seen(), (413, "server.body_too_large"), "{name}");
                refused.assert_envelope(&name);
                assert_eq!(CALLS.load(Ordering::SeqCst), before, "{name}: not handled");
            }
        }
    }

    /// A guest sends much: 401, and nearly nothing of it has been taken.
    async fn guest_is_refused_unread(app: &App, path: &str, length: usize) {
        for announced in [true, false] {
            let taken = Arc::new(AtomicUsize::new(0));
            let counter = taken.clone();
            let pieces = (0..length / (8 * KB)).map(move |_| {
                counter.fetch_add(8 * KB, Ordering::SeqCst);
                Ok::<_, io::Error>(Bytes::from(vec![b'a'; 8 * KB]))
            });
            let body = Body::from_stream(futures::stream::iter(pieces));
            let mut request = request(app, &GUEST, "POST", path, body);
            if announced {
                request
                    .headers_mut()
                    .insert("content-length", length.into());
            }
            let refused = app.send(request).await;
            assert_eq!(refused.seen(), (401, "auth.required"), "{path}");
            let taken = taken.load(Ordering::SeqCst);
            assert!(
                taken < 100 * KB,
                "{path}: {taken} bytes of a guest were read"
            );
        }
    }

    async fn assert_busy(app: &App, method: &str, path: &str) {
        let before = CALLS.load(Ordering::SeqCst);
        let refused = app
            .send(request(app, &CHI, method, path, Body::from("a")))
            .await;
        assert_eq!(refused.seen(), (503, "server.busy"), "{method} {path}");
        assert_eq!(refused.header("retry-after"), Some("5"));
        refused.assert_envelope(path);
        assert_eq!(CALLS.load(Ordering::SeqCst), before);
    }

    async fn slots(app: &App) {
        for (method, path, places, post, size) in [
            ("POST", "/media", 4, "/media", 5 * MB),
            (
                "POST",
                "/studio/stories/7/import",
                1,
                "/studio/stories/7/import",
                20 * MB,
            ),
            // The guest uses the other route for drafts.
            (
                "PATCH",
                "/studio/chapters/7",
                16,
                "/studio/stories/7/chapters",
                512 * KB,
            ),
        ] {
            let mut held = Vec::new();
            for _ in 0..places {
                held.push(Held::begin(app, method, path).await);
            }
            assert_busy(app, method, path).await;
            if method == "PATCH" {
                // Both routes for drafts share the places.
                assert_busy(app, "POST", "/studio/stories/7/chapters").await;
            }
            // A guest is a guest, also when nothing is free, and takes no place.
            guest_is_refused_unread(app, post, size).await;
            // Other routes do not wait for these.
            let other = request(app, &CHI, "POST", "/acc/new", Body::from("a"));
            assert_eq!(app.send(other).await.status, 200);

            // A place is free again however a request ends.
            for end in ["success", "broken", "too large", "gone"] {
                let one = held.pop().unwrap();
                match end {
                    "success" => assert_eq!(one.end().await.seen(), (200, "")),
                    "broken" => {
                        let error = Err(io::Error::other("the line is cut"));
                        one.pieces.send(error).await.unwrap();
                        assert!(one.end().await.status >= 400);
                    }
                    "too large" => {
                        let much = Ok(Bytes::from(vec![b'a'; 21 * MB]));
                        one.pieces.send(much).await.unwrap();
                        assert_eq!(one.end().await.seen(), (413, "server.body_too_large"));
                    }
                    _ => {
                        one.request.abort();
                        assert!(one.request.await.is_err_and(|e| e.is_cancelled()));
                    }
                }
                held.push(Held::begin(app, method, path).await);
                assert_busy(app, method, path).await;
            }
            for one in held {
                assert_eq!(one.end().await.seen(), (200, ""));
            }
        }

        // The body has arrived, but the handler still has it in memory.
        let path = "/studio/stories/7/import";
        let before = CALLS.load(Ordering::SeqCst);
        let first = request(app, &CHI, "POST", path, Body::from("work"));
        let first = tokio::spawn(answer(app.router.clone(), first));
        tokio::time::timeout(Duration::from_secs(5), async {
            while CALLS.load(Ordering::SeqCst) == before {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the handler begins");
        assert_busy(app, "POST", path).await;
        WORK_ENDS.notify_one();
        assert_eq!(first.await.expect("the request").seen(), (200, ""));
    }

    /// How long a request may take. The time of tokio stands still while something runs.
    async fn times(app: &App) {
        tokio::time::pause();
        for (method, path, seconds) in [
            ("POST", "/acc/new", 10),
            ("PATCH", "/studio/chapters/7", 10),
            ("POST", "/media", 30),
            ("POST", "/studio/stories/7/import", 60),
        ] {
            let begin = tokio::time::Instant::now();
            let one = Held::begin(app, method, path).await;
            let limit = Duration::from_secs(seconds);
            tokio::time::sleep_until(begin + limit - Duration::from_millis(500)).await;
            assert!(!one.request.is_finished(), "{path}: cut off too early");
            let answer = one.request.await.expect("the request");
            let taken = begin.elapsed();
            assert!(
                taken < limit + Duration::from_millis(500),
                "{path}: {taken:?}"
            );
            assert_eq!(answer.seen(), (503, "server.timeout"), "{path}");
        }
        tokio::time::resume();
        // The place of a request that was cut off is free.
        let next = request(
            app,
            &CHI,
            "POST",
            "/studio/stories/7/import",
            Body::from("a"),
        );
        assert_eq!(app.send(next).await.status, 200);
    }

    #[tokio::test]
    async fn limits_per_class() {
        let app = App::new(&[module(routes)], Router::new()).await;
        sizes(&app).await;
        guest_is_refused_unread(&app, "/media", 5 * MB).await;
        slots(&app).await;
        times(&app).await;
        // Whatever happened: every place is free again.
        for (method, path, _) in SIZES.iter().copied() {
            let next = request(&app, &CHI, method, path, Body::from("a"));
            assert_eq!(app.send(next).await.seen(), (200, ""), "{method} {path}");
        }
    }
}

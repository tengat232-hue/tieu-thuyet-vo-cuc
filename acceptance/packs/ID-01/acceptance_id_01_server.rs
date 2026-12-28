//! Acceptance tests for ID-01: the session layer at its place in the whole application.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-01/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

#[path = "support/id01_server.rs"]
mod app;
#[path = "support/id01_site.rs"]
mod site;
#[path = "support/id01_wire.rs"]
mod wire;

mod wiring {
    use std::net::SocketAddr;

    use axum::extract::ConnectInfo;
    use kernel::{Actor, CapabilitySet, UserId};
    use serde_json::json;
    use site::{Browser, CSRF, PASSWORD, SESSION, Site, WRONG};

    use super::*;

    #[tokio::test]
    async fn session_layer_is_outermost() {
        let site = Site::new(false).await;
        let (binh, mai) = (site.person("binh").await, site.person("mai").await);

        // The whole way of a visitor: the token, login, logout.
        let mut browser = Browser::new();
        browser.cookies.insert(CSRF.to_owned(), String::new());
        let answer = browser.login(&site, &binh.email, PASSWORD).await;
        assert_eq!(answer.seen(), (403, "auth.csrf"), "without a token");
        let answer = browser.send(&site, "GET", "/auth/csrf").await;
        assert_eq!(answer.seen(), (204, ""));
        let answer = browser.login(&site, &binh.email, PASSWORD).await;
        assert_eq!(answer.seen(), (200, ""));
        let id = json!(binh.id.as_uuid());
        assert_eq!(browser.who(&site).await["id"], id);
        assert_eq!(browser.change(&site).await.0, 204);

        // An actor that is already there stays, with and without a cookie.
        let there = Actor::User {
            id: UserId::new(),
            roles: Vec::new(),
            capabilities: CapabilitySet::default(),
            verified: true,
            mfa_at: None,
            is_owner: false,
        };
        for browser in [&browser, &Browser::new()] {
            let mut request = browser.request("GET", "/acc/who", None);
            request.extensions_mut().insert(there.clone());
            let answer = site.send(request).await;
            let expected = there.user_id().map(|id| id.as_uuid());
            assert_eq!(answer.body["id"], json!(expected));
        }

        let old = browser.clone();
        let answer = browser.send(&site, "POST", "/auth/logout").await;
        assert_eq!(answer.seen(), (204, ""));
        assert!(old.is_guest(&site).await);

        // The limits see who is logged in: 30 changes of one account, from 31 addresses.
        let cookie = site.session(mai.id, false).await;
        for i in 1..=31 {
            let moved = Browser::new().with(SESSION, &cookie);
            let (status, code) = moved.change(&site).await;
            let expected = if i <= 30 {
                (204, "")
            } else {
                (429, "request.rate_limited")
            };
            assert_eq!((status, code.as_str()), expected, "change {i}");
        }

        // Without a database nobody becomes a guest by accident.
        let lost = Browser::new().with(SESSION, &site.session(binh.id, false).await);
        site.state.db.pool().close().await;
        for method in ["GET", "POST"] {
            let answer = site.send(lost.request(method, "/acc/who", None)).await;
            assert_eq!(answer.seen(), (503, "server.not_ready"), "{method}");
            answer.assert_envelope(method);
        }
    }

    /// Somebody who does not come through nginx cannot choose an address.
    #[tokio::test]
    async fn address_comes_from_nginx() {
        let site = Site::new(false).await;
        let chi = site.person("chi").await;
        let body = json!({ "email": chi.email, "password": WRONG });
        for i in 1..=6 {
            let browser = Browser::new();
            let mut request = browser.request("POST", "/auth/login", Some(&body));
            let peer = SocketAddr::from(([198, 51, 100, 77], 9));
            request.extensions_mut().insert(ConnectInfo(peer));
            request.headers_mut().insert(
                "x-forwarded-for",
                browser.address.to_string().parse().unwrap(),
            );
            let answer = site.send(request).await;
            let expected = if i <= 5 {
                (401, "auth.bad_credentials")
            } else {
                (429, "request.rate_limited")
            };
            assert_eq!(answer.seen(), expected, "try {i}");
        }
    }
}

//! Acceptance test for ID-01: the work behind a login.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-01/` and checks
//! that every test below runs and passes.
//!
//! The runtime of this test has one thread for blocking work. The test can occupy it, so it
//! knows which hashes run and which wait, without looking at a clock.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

#[path = "support/id01_app.rs"]
mod app;
#[path = "support/id01_site.rs"]
mod site;
#[path = "support/id01_wire.rs"]
mod wire;

mod login {
    use std::collections::BTreeMap;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use serde_json::{Value, json};
    use site::{Browser, Site, Statements, WRONG, argon2id};
    use tokio::sync::oneshot;
    use tokio::task::JoinSet;
    use tokio::time::timeout;
    use wire::Answer;

    use super::*;

    const LONG: Duration = Duration::from_secs(20);

    /// Occupies the thread for blocking work until it is dropped.
    struct Occupied(#[allow(dead_code)] mpsc::Sender<()>);

    /// Takes its place in the queue. The second value tells when it is its turn.
    fn occupy() -> (Occupied, oneshot::Receiver<()>) {
        let (release, released) = mpsc::channel::<()>();
        let (started, running) = oneshot::channel();
        tokio::task::spawn_blocking(move || {
            let _ = started.send(());
            // Ends with an error as soon as the other end is dropped.
            let _ = released.recv();
        });
        (Occupied(release), running)
    }

    /// Opens all connections of the application: a new one would look up the name of the
    /// server on the thread that this test occupies.
    async fn warm(site: &Site) {
        let mut open = Vec::new();
        for pool in [site.state.db.pool(), &site.look] {
            for _ in 0..5 {
                open.push(pool.acquire().await.expect("a connection"));
            }
        }
    }

    /// One login with a wrong password, from an address of its own.
    async fn attempt(router: axum::Router, email: String) -> Answer {
        let body = json!({ "email": email, "password": WRONG });
        let request = Browser::new().request("POST", "/auth/login", Some(&body));
        wire::answer(router, request).await
    }

    fn unknown(number: usize) -> String {
        format!("nobody.{number}@example.com")
    }

    #[test]
    fn unknown_email_same_work() {
        tokio::runtime::Builder::new_current_thread()
            .max_blocking_threads(1)
            .enable_all()
            .build()
            .expect("a runtime")
            .block_on(async {
                let site = Site::new(false).await;
                let mut known = Vec::new();
                for _ in 0..20 {
                    known.push(site.person("binh").await.email);
                }
                warm(&site).await;
                one_hash_each(&site, &known).await;
                four_at_once_and_twenty_wait(&site, &known).await;
                same_answer_queries_and_time(&site, &known).await;
            });
    }

    async fn one_hash_each(site: &Site, known: &[String]) {
        for (kind, emails) in [
            ("unknown", (0..5).map(unknown).collect::<Vec<_>>()),
            ("known", known[..5].to_vec()),
        ] {
            // The login has to stand in the queue before the second guard does. How long that
            // takes nobody can see, so a slow machine gets more time and another try. A
            // second hash fails every try.
            let mut single = false;
            for (attempts, email) in emails.into_iter().enumerate() {
                let grace = Duration::from_millis(200 << attempts);
                let (first, running) = occupy();
                running.await.unwrap();
                let mut login = tokio::spawn(attempt(site.router.clone(), email));
                let early = timeout(grace, &mut login).await;
                assert!(early.is_err(), "{kind}: an answer without a hash");
                let (second, _running) = occupy();
                drop(first);
                let answer = timeout(grace * 5, &mut login).await;
                drop(second);
                if let Ok(answer) = answer {
                    assert_eq!(answer.unwrap().seen(), (401, "auth.bad_credentials"));
                    single = true;
                    break;
                }
                login.await.unwrap();
            }
            assert!(single, "{kind}: more than one hash");
        }
    }

    async fn four_at_once_and_twenty_wait(site: &Site, known: &[String]) {
        let start = |logins: &mut JoinSet<Answer>| {
            for i in 0..25 {
                let email = if i % 2 == 0 {
                    unknown(100 + i)
                } else {
                    known[i % 20].clone()
                };
                logins.spawn(attempt(site.router.clone(), email));
            }
        };
        // Somebody with 4 failures. The fifth is the last one without a delay.
        let mut fifth = Browser::new();
        for _ in 0..4 {
            let answer = fifth.login(site, &unknown(300), WRONG).await;
            assert_eq!(answer.status, 401);
        }
        let (first, running) = occupy();
        running.await.unwrap();
        let mut logins = JoinSet::new();
        start(&mut logins);
        let answer = timeout(LONG, logins.join_next())
            .await
            .expect("the 25th login gets an answer at once")
            .unwrap()
            .unwrap();
        assert_eq!(answer.seen(), (503, "auth.busy"));
        assert_eq!(answer.header("retry-after"), Some("2"));
        answer.assert_envelope("busy");
        let more = timeout(Duration::from_millis(300), logins.join_next()).await;
        assert!(more.is_err(), "24 logins have a place");
        let answer = fifth.login(site, &unknown(300), WRONG).await;
        assert_eq!(answer.seen(), (503, "auth.busy"));
        // Whoever waits for a hash holds no connection.
        let connection = timeout(Duration::from_secs(2), site.state.db.pool().acquire()).await;
        drop(connection.expect("a free connection").unwrap());

        // Everything that is allowed to run stands before the second guard.
        let (second, _running) = occupy();
        drop(first);
        for i in 1..=4 {
            let answer = timeout(LONG, logins.join_next()).await;
            let answer = answer.unwrap_or_else(|_| panic!("hash {i} of 4 does not run"));
            assert_eq!(answer.unwrap().unwrap().status, 401);
        }
        let more = timeout(Duration::from_millis(500), logins.join_next()).await;
        assert!(more.is_err(), "more than 4 hashes at once");
        drop(second);
        for _ in 0..20 {
            let answer = timeout(LONG, logins.join_next()).await.expect("in time");
            assert_eq!(answer.unwrap().unwrap().status, 401);
        }

        // The 503 was no failure, and it did not wipe out the four before it.
        for expected in [401, 429] {
            let answer = fifth.login(site, &unknown(300), WRONG).await;
            assert_eq!(answer.status, expected, "after a 503");
        }

        // People who close the page give their places back.
        let (guard, running) = occupy();
        running.await.unwrap();
        site.pass(3_601);
        start(&mut logins);
        let answer = timeout(LONG, logins.join_next()).await.unwrap();
        assert_eq!(answer.unwrap().unwrap().status, 503);
        logins.shutdown().await;
        drop(guard);
        let mut login = JoinSet::new();
        login.spawn(attempt(site.router.clone(), unknown(200)));
        let answer = timeout(LONG, login.join_next()).await.expect("in time");
        assert_eq!(answer.unwrap().unwrap().status, 401);
    }

    type Form = (u16, BTreeMap<String, String>, Value);

    /// Everything a browser sees, without what differs for each request.
    fn form(answer: &Answer) -> Form {
        let mut body = answer.body.clone();
        body["error"]["requestId"] = Value::Null;
        let headers = answer
            .headers
            .iter()
            .filter(|(name, _)| !["x-request-id", "date"].contains(&name.as_str()))
            .map(|(name, value)| (name.to_string(), value.to_str().unwrap().to_owned()))
            .collect();
        (answer.status, headers, body)
    }

    fn median(mut times: Vec<Duration>) -> f64 {
        times.sort_unstable();
        times[times.len() / 2].as_secs_f64()
    }

    async fn same_answer_queries_and_time(site: &Site, known: &[String]) {
        let mut hash = Vec::new();
        for _ in 0..15 {
            let start = Instant::now();
            let mut out = [0; 32];
            argon2id()
                .hash_password_into(WRONG.as_bytes(), b"another salt", &mut out)
                .unwrap();
            hash.push(start.elapsed());
        }
        let hash = median(hash);

        // The spec allows 10%. Other work on the machine can disturb one round, but not
        // three; a missing or a second hash is far outside in every round.
        let mut seen = Vec::new();
        for round in 0..3 {
            site.pass(3_601);
            let statements = Statements::count(site).await;
            let mut times = [Vec::new(), Vec::new()];
            let mut queries = [Vec::new(), Vec::new()];
            let mut first: Option<Form> = None;
            for i in 0..200 {
                // Who comes first changes, so that a trend of the machine hits both.
                for kind in [i % 2, 1 - i % 2] {
                    let email = if kind == 0 {
                        unknown(1_000 + i % 20)
                    } else {
                        known[i % 20].clone()
                    };
                    statements.taken();
                    let start = Instant::now();
                    let answer = attempt(site.router.clone(), email).await;
                    times[kind].push(start.elapsed());
                    queries[kind].push(statements.taken());
                    let this = form(&answer);
                    assert_eq!(this.0, 401, "{}", answer.body);
                    match &first {
                        None => first = Some(this),
                        Some(first) => assert_eq!(&this, first, "login {i}, kind {kind}"),
                    }
                }
            }
            // The flag `captcha` is read again every 30 s, by whoever comes then.
            let usual = queries[0][100];
            for (kind, queries) in queries.iter().enumerate() {
                let others = queries.iter().filter(|q| **q != usual).count();
                assert!(others <= 5, "kind {kind}, not {usual}: {queries:?}");
            }
            let [unknown, wrong] = times.map(median);
            assert!(
                unknown > hash * 0.5 && wrong > hash * 0.5,
                "a hash takes {hash}, a login {unknown} and {wrong}"
            );
            let apart = (unknown - wrong).abs() / wrong;
            if apart < 0.1 {
                return;
            }
            seen.push(format!("round {round}: {unknown} and {wrong}"));
        }
        panic!("the times differ by 10% or more: {seen:?}");
    }
}

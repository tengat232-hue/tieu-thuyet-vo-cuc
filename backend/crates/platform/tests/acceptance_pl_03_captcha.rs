//! Acceptance test for PL-03: Cloudflare Turnstile.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/PL-03/` and checks
//! that every test below runs and passes.
//!
//! The real service is never asked: a small web server on this machine
//! answers instead.
#![allow(clippy::pedantic)]

#[path = "support/pl03.rs"]
mod support;

use std::collections::HashSet;
use std::net::IpAddr;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use futures::future::join_all;
use platform::Secret;
use platform::ports::{Captcha, TurnstileCaptcha};

use support::{Answer, Logs, PART, Request, WebServer, http};

const SECRET: &str = "0x4AAA-geheimer-schluessel";
const TRUE: &str = r#"{"success":true,"challenge_ts":"2027-01-15T10:00:00Z","hostname":"example.com","error-codes":[]}"#;
/// Every token of this test holds this word, so a log line with one is found.
const MARK: &str = "marke-des-tokens";

fn captcha(server: &WebServer) -> TurnstileCaptcha {
    TurnstileCaptcha::new(Secret::new(SECRET.to_owned())).with_endpoint(server.url("/siteverify"))
}

fn token(name: &str) -> String {
    format!("{MARK}.{name}")
}

async fn verify(captcha: &TurnstileCaptcha, token: &str) -> bool {
    let ip: IpAddr = "203.0.113.7".parse().expect("an address");
    let result = captcha.verify(token, ip).await;
    result.expect("a reader never sees an error of the captcha")
}

fn refusal(code: &str) -> String {
    format!(r#"{{"success":false,"error-codes":["{code}"]}}"#)
}

/// Answers with no yes in them, or not in the way that counts.
const ODD: [(&str, u16, &str); 16] = [
    ("500", 500, TRUE),
    ("503", 503, "busy"),
    ("404", 404, TRUE),
    ("broken", 200, r#"{"success":true"#),
    ("after", 200, r#"{"success":true} x"#),
    ("empty", 200, ""),
    ("html", 200, "<html>success: true</html>"),
    ("text", 200, r#"{"success":"true"}"#),
    ("one", 200, r#"{"success":1}"#),
    ("null", 200, r#"{"success":null}"#),
    ("list", 200, r#"{"success":[true]}"#),
    ("missing", 200, r#"{"ok":true}"#),
    ("deeper", 200, r#"{"result":{"success":true}}"#),
    ("case", 200, r#"{"Success":true}"#),
    ("bare", 200, "true"),
    ("array", 200, r#"[{"success":true}]"#),
];

fn turnstile() -> impl Fn(&Request) -> Answer + Send + Sync + 'static {
    let used = Mutex::new(HashSet::new());
    move |request: &Request| {
        let sent = request.field("response").unwrap_or_default();
        let secret = request.field("secret");
        if !request.line.starts_with("POST /siteverify ") || secret.as_deref() != Some(SECRET) {
            return http(200, "", &refusal("invalid-input-secret"));
        }
        let name = sent.strip_prefix(MARK).unwrap_or_default();
        let name = name.trim_start_matches('.').split('#').next();
        let name = name.unwrap_or_default();
        if let Some((_, status, body)) = ODD.iter().find(|(odd, _, _)| *odd == name) {
            return http(*status, "", body);
        }
        let whole = http(200, "", TRUE).remove(0).1;
        match name {
            "good" => {
                let first = used.lock().expect("no panic").insert(sent.clone());
                if first {
                    http(200, "", TRUE)
                } else {
                    http(200, "", &refusal("timeout-or-duplicate"))
                }
            }
            "wrong-key" => http(200, "", &refusal("invalid-input-secret")),
            "after-3s" => vec![(Duration::from_secs(3), whole)],
            "after-6s" => vec![(Duration::from_secs(6), whole)],
            // The head at once, then a little every second: nothing waits long.
            "drops" => {
                let head = whole.len() - TRUE.len();
                let mut parts = vec![(Duration::ZERO, whole[..head].to_owned())];
                for part in TRUE.as_bytes().chunks(TRUE.len().div_ceil(8)) {
                    let part = String::from_utf8_lossy(part).into_owned();
                    parts.push((Duration::from_secs(1), part));
                }
                parts
            }
            _ => http(200, "", &refusal("invalid-input-response")),
        }
    }
}

/// Asks and measures. An attempt over the limit is repeated twice, so that a
/// slow machine alone never fails.
async fn timed(captcha: &TurnstileCaptcha, name: &str) -> (bool, Duration) {
    let mut best = (true, Duration::MAX);
    for _ in 0..3 {
        let token = token(name);
        let start = Instant::now();
        let asked = verify(captcha, &token);
        let asked = tokio::time::timeout(Duration::from_secs(12), asked).await;
        let taken = start.elapsed();
        if taken < best.1 {
            best = (asked.unwrap_or(true), taken);
        }
        if taken <= Duration::from_millis(5_500) {
            break;
        }
    }
    best
}

/// Only an answer that says yes in the right way counts.
async fn only_a_clear_yes(server: &WebServer, logs: &Logs) {
    let captcha = captcha(server);
    let mark = logs.mark();
    assert!(verify(&captcha, &token("good")).await, "a good token");
    assert!(!verify(&captcha, &token("good")).await, "used twice");
    assert!(verify(&captcha, &token("good#2")).await, "another one");
    assert!(!verify(&captcha, &token("unknown")).await, "a wrong token");
    assert_eq!(server.requests().len(), 4, "every token is asked for");
    let warned = logs.lines(mark, "WARN");
    assert!(warned.is_empty(), "wrong tokens are no news: {warned:?}");

    for (name, status, body) in ODD {
        let yes = verify(&captcha, &token(name)).await;
        assert!(!yes, "{name}: HTTP {status} {body}");
    }
    let mark = logs.mark();
    assert!(!verify(&captcha, &token("wrong-key")).await);
    let warned = logs.lines(mark, "WARN");
    assert_eq!(warned.len(), 1, "a refused key is noticed: {warned:?}");
    assert!(verify(&captcha, &token("good#3")).await, "works again");
}

/// An empty or very long token is refused without a request.
async fn length_of_the_token(server: &WebServer) {
    let captcha = captcha(server);
    let before = server.requests().len();
    let longest = |fill: &str| {
        let start = token("good#");
        let rest = 2_048 - start.len();
        format!(
            "{start}{}{}",
            "x".repeat(rest % fill.len()),
            fill.repeat(rest / fill.len())
        )
    };
    assert!(!verify(&captcha, "").await, "an empty token");
    for fill in ["x", "ệ"] {
        let long = longest(fill);
        assert_eq!(long.len(), 2_048);
        assert!(
            !verify(&captcha, &format!("{long}x")).await,
            "one byte more"
        );
    }
    let huge = longest("x").repeat(1_000);
    assert!(!verify(&captcha, &huge).await, "2 MB");
    assert_eq!(server.requests().len(), before, "none of them is sent");
    for fill in ["x", "ệ"] {
        assert!(verify(&captcha, &longest(fill)).await, "2,048 bytes");
    }
    assert_eq!(server.requests().len(), before + 2);
}

/// Each network fault means no, in time, with one warning.
async fn network_faults(server: &WebServer, logs: &Logs) {
    let nobody = WebServer::start(|_| Vec::new());
    let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
    let port = closed.local_addr().expect("its address").port();
    drop(closed);
    let gone = format!("http://127.0.0.1:{port}/siteverify");
    let gone = TurnstileCaptcha::new(Secret::new(SECRET.to_owned()))
        .with_endpoint(gone.parse().expect("a valid address"));
    for (what, captcha) in [("refused", gone), ("closed", captcha(&nobody))] {
        let mark = logs.mark();
        assert!(!verify(&captcha, &token("good#net")).await, "{what}");
        let warned = logs.lines(mark, "WARN");
        assert_eq!(warned.len(), 1, "{what}, one WARN line: {warned:?}");
    }

    let captcha = captcha(server);
    let names = ["after-6s", "drops", "after-3s"];
    let mark = logs.mark();
    let all = join_all(names.map(|name| timed(&captcha, name))).await;
    for (name, (yes, taken)) in names.into_iter().zip(all) {
        assert_eq!(yes, name == "after-3s", "{name}, after {taken:?}");
        assert!(taken <= Duration::from_millis(5_500), "{name}: {taken:?}");
    }
    let warned = logs.lines(mark, "WARN");
    assert!(warned.len() >= 2, "a timeout is noticed: {warned:?}");
}

/// Neither the token nor the key follows a redirect.
async fn no_redirects() {
    let target = WebServer::start(|_| http(200, "", TRUE));
    for status in [301, 302, 303, 307, 308] {
        let to = format!("location: {}\r\n", target.url("/siteverify"));
        let server = WebServer::start(move |_| http(status, &to, TRUE));
        let yes = verify(&captcha(&server), &token("good")).await;
        assert!(!yes, "HTTP {status}");
        assert_eq!(server.requests().len(), 1, "HTTP {status}");
        assert_eq!(target.requests().len(), 0, "HTTP {status} was followed");
    }
    assert!(verify(&captcha(&target), &token("good")).await);
}

/// The variables of a proxy change nothing. They are read once for a process,
/// so this test starts itself again with them.
fn no_proxy(server: &WebServer) {
    let proxy = WebServer::start(|_| http(200, "", r#"{"success":false}"#));
    let address = proxy.url("/").to_string();
    let mut child = Command::new(std::env::current_exe().expect("this program"));
    child
        .args(["captcha::fails_closed", "--exact", "--nocapture"])
        .env(PART, server.url("/siteverify").as_str())
        .env_remove("NO_PROXY")
        .env_remove("no_proxy");
    for name in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
        child.env(name, &address);
        child.env(name.to_lowercase(), &address);
    }
    let output = child.output().expect("it runs");
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{said}");
    assert!(said.contains("asked without a proxy"), "{said}");
    let through: Vec<String> = proxy.requests().into_iter().map(|r| r.line).collect();
    assert_eq!(through.len(), 1, "{through:?}");
    assert!(through[0].contains("/control"), "{through:?}");
}

async fn asked_behind_a_proxy(endpoint: &str) {
    let endpoint: url::Url = endpoint.parse().expect("a valid address");
    // An ordinary client goes through the proxy: the variables work.
    let control = endpoint.join("/control").expect("a valid address");
    let answer = reqwest::get(control).await.expect("the proxy answers");
    assert_eq!(answer.text().await.expect("a body"), r#"{"success":false}"#);
    let captcha = TurnstileCaptcha::new(Secret::new(SECRET.to_owned())).with_endpoint(endpoint);
    assert!(verify(&captcha, &token("good#proxy")).await);
    println!("asked without a proxy");
}

mod captcha {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn fails_closed() {
        if let Ok(endpoint) = std::env::var(PART) {
            asked_behind_a_proxy(&endpoint).await;
        } else {
            let logs = Logs::capture();
            let server = WebServer::start(turnstile());
            let all = async {
                only_a_clear_yes(&server, &logs).await;
                length_of_the_token(&server).await;
                network_faults(&server, &logs).await;
                no_redirects().await;
                no_proxy(&server);
            };
            let done = tokio::time::timeout(Duration::from_secs(120), all).await;
            assert!(done.is_ok(), "the test takes too long");
            let text = logs.text();
            assert!(!text.contains(SECRET), "the key is in a log line");
            assert!(!text.contains(MARK), "a token is in a log line");
        }
    }
}

//! The coder's own tests for PL-03: what the acceptance pack leaves to them.
//! Telegram is a small web server on this machine; its token is made up.

#[path = "support/pl03.rs"]
mod support;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use bytes::Bytes;
use platform::Secret;
use platform::ports::{
    Alert, Alerter, Captcha, LocalStore, Mail, Mailer, ObjectKey, ObjectStore, PortError,
    SmtpMailer, TelegramAlerter, TurnstileCaptcha,
};

use support::{Logs, MailServer, Script, WebServer, http, own_address};

const TOKEN: &str = "123456:khong-phai-token-that";

fn telegram(server: &WebServer) -> TelegramAlerter {
    let token = Secret::new(TOKEN.to_owned());
    TelegramAlerter::new(token, "-10042".to_owned()).with_api(server.url("/"))
}

async fn alert(alerter: &TelegramAlerter, text: &str) -> Result<(), PortError> {
    let text = text.to_owned();
    alerter.alert(Alert { text }).await
}

/// The error, after a look at everything it says.
fn without_token(what: &str, result: Result<(), PortError>) -> PortError {
    let error = result.expect_err(what);
    for text in [error.to_string(), format!("{error:?}")] {
        assert!(!text.contains("khong-phai"), "{what}: {text}");
        assert!(!text.contains("/bot"), "{what}: {text}");
    }
    error
}

#[tokio::test]
async fn telegram_gets_plain_text_of_at_most_1000_characters() {
    let server = WebServer::start(|_| http(200, "", r#"{"ok":true}"#));
    let alerter = telegram(&server);
    let whole = "ệ".repeat(1_000);
    let cut = format!("{}…", "ệ".repeat(999));
    let long = format!("{whole}ệ");
    for (text, arrives) in [
        ("Ổ đĩa <b>đầy</b> *90%*", "Ổ đĩa <b>đầy</b> *90%*"),
        (whole.as_str(), whole.as_str()),
        (long.as_str(), cut.as_str()),
    ] {
        assert_eq!(alert(&alerter, text).await, Ok(()));
        let request = server.requests().pop().expect("a request");
        let line = format!("POST /bot{TOKEN}/sendMessage HTTP/1.1");
        assert_eq!(request.line, line);
        let body: serde_json::Value = serde_json::from_str(&request.body).expect("JSON");
        let expected = serde_json::json!({ "chat_id": "-10042", "text": arrives });
        assert_eq!(body, expected, "no parse_mode and nothing else");
    }
    for text in ["", " \n"] {
        let refused = alert(&alerter, text).await;
        assert!(matches!(refused, Err(PortError::Invalid(_))));
    }
    assert_eq!(server.requests().len(), 3, "an empty alert is not sent");
}

#[tokio::test]
async fn telegram_errors_are_sorted_and_hide_the_token() {
    let logs = Logs::capture();
    let target = WebServer::start(|_| http(200, "", "{}"));
    let location = format!("location: {}\r\n", target.url("/"));
    for (status, repeatable) in [
        (302, true),
        (307, true),
        (400, false),
        (401, false),
        (403, false),
        (404, false),
        (429, true),
        (500, true),
        (502, true),
    ] {
        let location = location.clone();
        let server = WebServer::start(move |_| http(status, &location, "{}"));
        let what = format!("HTTP {status}");
        let error = without_token(&what, alert(&telegram(&server), "x").await);
        assert_eq!(error.is_repeatable(), repeatable, "{what}: {error:?}");
        assert!(error.to_string().contains(&status.to_string()), "{what}");
        if !repeatable {
            assert_eq!(error, PortError::Rejected(status));
        }
        assert_eq!(
            server.requests().len(),
            1,
            "{what}: repeated by the job only"
        );
    }
    assert_eq!(target.requests().len(), 0, "no redirect is followed");

    let closes = WebServer::start(|_| Vec::new());
    let error = without_token("closed", alert(&telegram(&closes), "x").await);
    assert!(matches!(error, PortError::Unavailable(_)), "{error:?}");
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("a free port")
        .port();
    let nobody = format!("http://127.0.0.1:{port}/").parse().expect("valid");
    let gone = telegram(&closes).with_api(nobody);
    let error = without_token("refused", alert(&gone, "x").await);
    assert!(matches!(error, PortError::Unavailable(_)), "{error:?}");

    let text = logs.text();
    assert!(text.contains("127.0.0.1"), "the web client is in this log");
    assert!(!text.contains("khong-phai"), "the token is in a log line");
}

/// The limit is for the whole answer: the head comes at once.
#[tokio::test]
async fn telegram_has_ten_seconds() {
    let server = WebServer::start(|_| vec![(Duration::from_secs(15), String::new())]);
    let start = Instant::now();
    let error = without_token("silence", alert(&telegram(&server), "x").await);
    let taken = start.elapsed();
    assert!(matches!(error, PortError::Unavailable(_)), "{error:?}");
    assert!((9..13).contains(&taken.as_secs()), "{taken:?}");
}

#[tokio::test]
async fn a_missing_captcha_key_is_noticed() {
    let logs = Logs::capture();
    let answer = r#"{"success":false,"error-codes":["missing-input-secret"]}"#;
    let server = WebServer::start(move |_| http(200, "", answer));
    let captcha = TurnstileCaptcha::new(Secret::new("x".to_owned())).with_endpoint(server.url("/"));
    let ip = "203.0.113.7".parse().expect("an address");
    assert_eq!(captcha.verify("token", ip).await, Ok(false));
    let warned = logs.lines(0, "WARN");
    let named = |line: &&String| line.contains("VOCUC_TURNSTILE_SECRET");
    assert_eq!(warned.iter().filter(named).count(), 1, "{warned:?}");
}

fn mail(to: &str) -> Mail {
    Mail {
        to: to.to_owned(),
        subject: "Xin chào".to_owned(),
        text: "Một dòng.".to_owned(),
    }
}

fn mailer(url: String) -> SmtpMailer {
    SmtpMailer::new(&Secret::new(url), "no-reply@example.com").expect("a mailer")
}

#[tokio::test]
async fn the_log_names_a_reader_only_by_the_first_letter() {
    let logs = Logs::capture();
    // A bad goodbye after the mail was accepted is no failure.
    let good = MailServer::start(Script {
        answers: vec![("QUIT", "554 no".to_owned())],
        ..Script::default()
    });
    let bad = MailServer::start(Script {
        answers: vec![("RCPT", "550 no such reader".to_owned())],
        ..Script::default()
    });
    let to_good = mailer(format!("smtp://127.0.0.1:{}", good.port));
    let to_bad = mailer(format!("smtp://127.0.0.1:{}", bad.port));
    assert_eq!(to_good.send(mail("lan@good.example.com")).await, Ok(()));
    let refused = to_bad.send(mail("mai@bad.example.com")).await;
    assert_eq!(refused, Err(PortError::Rejected(550)));
    for (level, reader) in [
        ("INFO", r#""to":"l***@good.example.com""#),
        ("WARN", r#""to":"m***@bad.example.com""#),
    ] {
        let lines = logs.lines(0, level);
        let named = lines.iter().filter(|line| line.contains(reader)).count();
        assert_eq!(named, 1, "{reader}: {lines:?}");
    }
    assert!(good.lines().contains(&"QUIT".to_owned()));
}

/// A server that cannot encrypt is broken for every mail, whatever its code.
#[tokio::test]
async fn a_refused_starttls_is_never_final() {
    let server = MailServer::start(Script {
        starttls: true,
        answers: vec![("STARTTLS", "554 no".to_owned())],
        ..Script::default()
    });
    let mailer = mailer(format!("smtp://{}:{}", own_address(), server.port));
    let error = mailer.send(mail("lan@example.com")).await;
    assert!(matches!(error, Err(PortError::Unavailable(_))), "{error:?}");
}

#[test]
fn port_errors_say_what_happened() {
    let error = PortError::Invalid("not a key");
    assert_eq!(error.to_string(), "invalid input: not a key");
    assert_eq!(PortError::StorageFull.to_string(), "storage full");
}

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn folder(name: &str) -> Folder {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let path = path.join(format!("own-{name}-{:016x}", support::random(u64::MAX)));
    fs::create_dir_all(&path).expect("a new folder");
    Folder(path)
}

#[test]
fn a_store_does_not_make_its_own_root() {
    let folder = folder("root");
    let missing = folder.0.join("not-mounted");
    let opened = LocalStore::open(missing.clone());
    assert!(matches!(opened, Err(PortError::Unavailable(_))));
    assert!(!missing.exists());
}

/// Files in the wrong place and folders that this program may not read.
#[tokio::test]
async fn list_leaves_out_what_get_would_not_find() {
    let folder = folder("list");
    let root = &folder.0;
    let store = LocalStore::open(root.clone()).expect("the store opens");
    let store = store.with_min_free(0);
    let hash = |start: &str| format!("{start:0<64}");
    let good = [
        format!("orig/{}", hash("abcd")),
        format!("v/{}/m.webp", hash("abcd")),
    ];
    for name in &good {
        let key = ObjectKey::parse(name).expect("a key");
        let put = store.put(&key, Bytes::from_static(b"x")).await;
        assert_eq!(put, Ok(()));
    }
    let (names, views) = (root.join("orig/ab/cd"), root.join("v/ab/cd"));
    fs::write(names.join(hash("1234")), "wrong folder").expect("written");
    fs::create_dir(views.join(hash("1234"))).expect("a folder");
    fs::write(views.join(hash("1234")).join("m.webp"), "wrong").expect("written");
    fs::write(root.join("orig/00"), "no folder").expect("written");
    // Nobody may open the first one; the second one shows its names only.
    for (name, mode) in [("11", 0o000), ("22", 0o444)] {
        let closed = root.join("orig/ab").join(name);
        fs::create_dir(&closed).expect("a folder");
        fs::write(closed.join(hash(&format!("ab{name}"))), "closed").expect("written");
        fs::set_permissions(&closed, fs::Permissions::from_mode(mode)).expect("closed");
    }
    let listed = store.list("").await;
    for name in ["11", "22"] {
        let closed = root.join("orig/ab").join(name);
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).expect("open");
    }
    let listed = listed.expect("a list");
    let listed: Vec<&str> = listed.iter().map(ObjectKey::as_str).collect();
    assert_eq!(listed, good);
}

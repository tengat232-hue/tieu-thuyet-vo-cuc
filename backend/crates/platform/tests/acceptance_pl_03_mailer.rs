//! Acceptance test for PL-03: mail over SMTP.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/PL-03/` and checks
//! that every test below runs and passes.
//!
//! Needs Docker: the mails go to a real Mailpit, which the test starts. No
//! mail leaves this machine.
#![allow(clippy::pedantic)]

#[path = "support/pl03.rs"]
mod support;

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::time::{Duration, Instant};

use futures::future::join_all;
use platform::ports::{Mail, Mailer, PortError, SmtpMailer};
use platform::{Config, Ports, Secret};

use support::{Logs, MailServer, Mailpit, Script, ehlo, own_address};

const LOCAL: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const FROM: &str = "no-reply@gui-thu.example.com";
const FROM_DOMAIN: &str = "gui-thu.example.com";
const TO: &str = "lan.nguyen0917@thu-cua-toi.example.com";
const TO_NAME: &str = "lan.nguyen0917";
const TO_DOMAIN: &str = "@thu-cua-toi.example.com";
/// A user name with `@` and a password with `/`, as they stand in an address.
const LOGIN: &str = "ten%40dang-nhap:mat%2Fkhau-bi-mat";
/// `\0ten@dang-nhap\0mat/khau-bi-mat` in Base64, the answer to `AUTH PLAIN`.
const AUTH_PLAIN: &str = "AUTH PLAIN AHRlbkBkYW5nLW5oYXAAbWF0L2toYXUtYmktbWF0";
/// Words of the server that no error and no log line may repeat.
const SERVER_WORDS: &str = "marke-des-servers";

fn mailer(url: &str) -> SmtpMailer {
    SmtpMailer::new(&Secret::new(url.to_owned()), FROM).expect("a mailer")
}

fn mail(subject: &str, text: &str) -> Mail {
    Mail {
        to: TO.to_owned(),
        subject: subject.to_owned(),
        text: text.to_owned(),
    }
}

fn hello() -> Mail {
    mail("Xin chào", "Một dòng.")
}

/// An error and all it says. It never holds the address, the login or the
/// words of the server.
fn checked(what: &str, result: Result<(), PortError>) -> PortError {
    let Err(error) = result else {
        panic!("{what}: must fail");
    };
    keeps_secrets(what, &format!("{error} {error:?}"));
    error
}

fn keeps_secrets(what: &str, text: &str) {
    for secret in [
        TO_NAME,
        "khau-bi-mat",
        "dang-nhap",
        "AHRlbkBkYW5n",
        SERVER_WORDS,
    ] {
        assert!(!text.contains(secret), "{what}: `{secret}` in: {text}");
    }
}

/// Mails with accents, long lines and lonely dots arrive as they were sent.
async fn arrives_unchanged() {
    let server = Mailpit::start(LOCAL, &[]).await;
    let vietnamese = "Vô Cực đọc truyện đêm khuya ".repeat(11);
    let long: String = vietnamese.chars().take(299).chain(['ợ']).collect();
    assert_eq!(long.chars().count(), 300);
    let texts = [
        format!(
            "Chào Lan,\n\n{long}\n.\n..\n.dot\n{}\n\nKiếm Tôn Vô Cực ✨ <script>alert(1)</script>\n= 100% =\nHết",
            "x".repeat(300)
        ),
        // Letters and accents written apart, and a text of plain ASCII.
        "Kie\u{302}\u{301}m To\u{302}n Vo\u{302} Cu\u{31b}\u{323}c 👨‍👩‍👧\n<script>alert(1)</script>"
            .to_owned(),
        format!("ASCII only\n.\n{}\nend", "y".repeat(300)),
    ];
    let subjects = [
        "Xác nhận tài khoản – Vô Cực ✨".to_owned(),
        format!(
            "Kie\u{302}\u{301}m To\u{302}n <script> {}",
            "Vô Cực ".repeat(20)
        )
        .trim_end()
        .to_owned(),
        "Plain subject".to_owned(),
    ];
    // The last one goes through the ports of the server, from its settings.
    let url = format!("smtp://127.0.0.1:{}", server.port);
    let by_name = format!("smtp://localhost:{}", server.port);
    let ports = Ports::from_config(&config(&url, FROM));
    let first = mailer(&url).send(mail(&subjects[0], &texts[0])).await;
    assert_eq!(first, Ok(()));
    let second = mailer(&by_name).send(mail(&subjects[1], &texts[1])).await;
    assert_eq!(second, Ok(()));
    let third = ports.mailer.send(mail(&subjects[2], &texts[2])).await;
    assert_eq!(third, Ok(()));

    let mails = server.mails().await;
    assert_eq!(mails.len(), 3, "every mail arrives once");
    let machine = std::fs::read_to_string("/proc/sys/kernel/hostname").expect("a name");
    let machine = machine.trim().to_lowercase();
    let mut ids = Vec::new();
    for (subject, text) in subjects.iter().zip(&texts) {
        let (read, source) = mails
            .iter()
            .find(|(read, _)| read["Subject"] == subject.as_str())
            .unwrap_or_else(|| panic!("no mail with the subject {subject:?}"));
        let got = read["Text"].as_str().expect("a text").replace("\r\n", "\n");
        assert_eq!(got.strip_suffix('\n').unwrap_or(&got), text, "{subject}");
        assert_eq!(read["HTML"], "", "{subject}: plain text only");
        assert_eq!(read["From"]["Address"], FROM);
        assert_eq!(read["To"][0]["Address"], TO);
        assert_eq!(read["To"].as_array().map(Vec::len), Some(1));
        let head = source.split("\r\n\r\n").next().unwrap_or_default();
        let head = head.to_lowercase();
        assert!(head.contains("content-type: text/plain"), "{head}");
        assert!(!source.to_lowercase().contains("text/html"), "{subject}");
        let id = read["MessageID"].as_str().unwrap_or_default().to_owned();
        assert!(id.ends_with(&format!("@{FROM_DOMAIN}")), "Message-ID {id}");
        ids.push(id);
        let mut words = head.split(|c: char| !c.is_alphanumeric() && !"-._".contains(c));
        assert!(
            !words.any(|word| word == machine || word.split('.').next() == Some(machine.as_str())),
            "{subject}: the name of this machine is in the mail"
        );
    }
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 3, "each mail has a Message-ID of its own");
}

fn config(url: &str, from: &str) -> Config {
    let settings = [
        ("VOCUC_DATABASE_URL", "postgres://app:pw@127.0.0.1:1/vocuc"),
        ("VOCUC_PUBLIC_ORIGIN", "http://localhost:3000"),
        ("VOCUC_SMTP_URL", url),
        ("VOCUC_MAIL_FROM", from),
    ];
    let map: HashMap<String, String> = settings
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    Config::from_map(&map).expect("valid settings")
}

/// Settings that no mail can be sent with: the server starts, says which
/// variable it is, and every mail fails.
async fn wrong_settings(logs: &Logs) {
    let url = format!("smtps://{LOGIN}@mail.example.com:465");
    assert!(SmtpMailer::new(&Secret::new(url.clone()), "@").is_err());
    let mark = logs.mark();
    let ports = Ports::from_config(&config(&url, "@"));
    let lines = logs.lines(mark, "ERROR");
    assert_eq!(lines.len(), 1, "one ERROR line: {lines:?}");
    assert!(
        lines[0].contains("VOCUC_SMTP_URL") || lines[0].contains("VOCUC_MAIL_FROM"),
        "{lines:?}"
    );
    assert!(!lines[0].contains("mail.example.com"), "{lines:?}");
    let error = checked("wrong settings", ports.mailer.send(hello()).await);
    assert!(matches!(error, PortError::Unavailable(_)), "{error:?}");
}

/// Line breaks and other control characters are refused before a connection
/// opens, and so is what is not one address.
async fn refused_unsent() {
    let server = MailServer::start(Script::default());
    let mailer = mailer(&format!("smtp://127.0.0.1:{}", server.port));
    let mut refused = Vec::new();
    for bad in [
        "\r\n", "\n", "\r", "\0", "\t", "\u{b}", "\u{1b}", "\u{7f}", "\u{85}",
    ] {
        for to in [
            format!("{TO}{bad}"),
            format!("{bad}{TO}"),
            format!("{TO}{bad}Bcc: mai@example.com"),
            format!("lan{bad}@example.com"),
        ] {
            refused.push(Mail { to, ..hello() });
        }
        for subject in [
            format!("Xin chào{bad}"),
            format!("{bad}Xin chào"),
            format!("Xin chào{bad}Bcc: mai@example.com"),
        ] {
            refused.push(Mail { subject, ..hello() });
        }
    }
    for to in ["", "lan", "@example.com", "a@example.com,b@example.com"] {
        let to = to.to_owned();
        refused.push(Mail { to, ..hello() });
    }
    for mail in refused {
        let what = format!("{:?} / {:?}", mail.to, mail.subject);
        let error = checked(&what, mailer.send(mail).await);
        assert!(matches!(error, PortError::Invalid(_)), "{what}: {error:?}");
        assert!(!error.is_repeatable(), "{what}");
    }
    assert_eq!(mailer.send(hello()).await, Ok(()));
    assert_eq!(server.connections(), 1, "only the good mail opens one");
}

/// What the server answers decides between a repeat and the end.
async fn answers_are_sorted() {
    let repeat = |word, code| (word, code, true);
    let last = |word, code| (word, code, false);
    for (word, code, repeatable) in [
        repeat("", 421),
        last("", 554),
        repeat("AUTH", 454),
        repeat("AUTH", 530),
        repeat("AUTH", 534),
        repeat("AUTH", 535),
        repeat("AUTH", 538),
        repeat("MAIL", 451),
        repeat("MAIL", 530),
        last("MAIL", 500),
        last("MAIL", 552),
        repeat("RCPT", 450),
        repeat("RCPT", 451),
        last("RCPT", 550),
        last("RCPT", 553),
        repeat("DATA", 451),
        last("DATA", 554),
        repeat(".", 452),
        last(".", 550),
    ] {
        let what = format!("{code} to `{word}`");
        let words = format!("<{TO}> {SERVER_WORDS}");
        let answer = format!("{code}-5.1.1 {words}\r\n{code} 5.1.1 {words} ten@dang-nhap");
        let server = MailServer::start(Script {
            login: true,
            answers: vec![(word, answer)],
            ..Script::default()
        });
        let url = format!("smtp://{LOGIN}@127.0.0.1:{}", server.port);
        let error = checked(&what, mailer(&url).send(hello()).await);
        assert_eq!(error.is_repeatable(), repeatable, "{what}: {error:?}");
        if repeatable {
            assert!(matches!(error, PortError::Unavailable(_)), "{what}");
        } else {
            assert_eq!(error, PortError::Rejected(code), "{what}");
        }
        assert!(error.to_string().contains(&code.to_string()), "{what}");
    }
    let nobody = std::net::TcpListener::bind((LOCAL, 0)).expect("a free port");
    let port = nobody.local_addr().expect("its address").port();
    drop(nobody);
    let mailer = mailer(&format!("smtp://127.0.0.1:{port}"));
    let error = checked("no connection", mailer.send(hello()).await);
    assert!(matches!(error, PortError::Unavailable(_)), "{error:?}");
    // The other cases of the error say the same to every job.
    assert!(PortError::StorageFull.is_repeatable());
    assert!(!PortError::Invalid("x").is_repeatable());
}

/// Sends one mail and measures. An attempt that takes longer than the limit
/// allows is repeated twice, so that a slow machine alone never fails.
async fn timed(script: Script) -> (Result<(), PortError>, Duration) {
    let mut best = None;
    for _ in 0..3 {
        let server = MailServer::start(script.clone());
        let mailer = mailer(&format!("smtp://127.0.0.1:{}", server.port));
        let start = Instant::now();
        let sending = tokio::time::timeout(Duration::from_secs(25), mailer.send(hello()));
        let result = sending.await.unwrap_or(Ok(()));
        let taken = start.elapsed();
        if best.as_ref().is_none_or(|(_, least)| taken < *least) {
            best = Some((result, taken));
        }
        if taken <= Duration::from_secs(11) {
            break;
        }
    }
    best.expect("three attempts")
}

/// 10 s for the whole mail, not for each answer of the server.
async fn one_limit_for_all() {
    let paused = |secs| Script {
        pause: Duration::from_secs(secs),
        ..Script::default()
    };
    let silent = Script {
        silent: true,
        ..Script::default()
    };
    // Six answers: 18 s in all, each after 3 s. And 6 s in all.
    let sent = join_all([silent, paused(3), paused(1)].map(timed)).await;
    let mut sent = sent.into_iter();
    for what in ["silence", "slow answers"] {
        let (result, taken) = sent.next().expect("a result");
        let error = checked(&format!("{what}, after {taken:?}"), result);
        assert!(error.is_repeatable(), "{what}: {error:?}");
        assert!(taken <= Duration::from_secs(11), "{what}: {taken:?}");
    }
    let (result, taken) = sent.next().expect("a result");
    assert_eq!(result, Ok(()), "a slow server is no error: {taken:?}");
}

/// Outside this machine nothing goes out before the connection is encrypted,
/// to a server with a valid certificate.
async fn encrypted_or_not_at_all() {
    let own = own_address();
    let silent = |server: &MailServer, what: &str| {
        let lines = server.lines();
        assert!(server.connections() > 0, "{what}: no connection");
        for line in &lines {
            let word = line.split(' ').next().unwrap_or_default();
            assert!(
                ["EHLO", "STARTTLS", "QUIT"].contains(&word),
                "{what}: {lines:?}"
            );
        }
        lines
    };
    // First the good case: on this machine the same server gets everything.
    let open = MailServer::start(Script {
        login: true,
        ..Script::default()
    });
    for host in ["127.0.0.1", "localhost", "127.0.0.2"] {
        let url = format!("smtp://{LOGIN}@{host}:{}", open.port);
        assert_eq!(mailer(&url).send(hello()).await, Ok(()), "{host}");
    }
    let lines = open.lines();
    let count = |line: &str| lines.iter().filter(|l| *l == line).count();
    assert_eq!(count(&format!("EHLO {FROM_DOMAIN}")), 3, "{lines:?}");
    assert_eq!(count(AUTH_PLAIN), 3, "{lines:?}");
    let to = format!("RCPT TO:<{TO}>");
    assert_eq!(count(&to), 3, "{lines:?}");

    let plain = MailServer::start(Script {
        login: true,
        ..Script::default()
    });
    let url = format!("smtp://{LOGIN}@{own}:{}", plain.port);
    let error = checked("no STARTTLS", mailer(&url).send(hello()).await);
    assert!(matches!(error, PortError::Unavailable(_)), "{error:?}");
    silent(&plain, "no STARTTLS");
    // An addition to the address does not switch this off.
    for extra in ["?tls=opportunistic", "?tls=none", "/ten-may"] {
        let secret = Secret::new(format!("{url}{extra}"));
        if let Ok(mailer) = SmtpMailer::new(&secret, FROM) {
            checked(extra, mailer.send(hello()).await);
        }
        let lines = silent(&plain, extra);
        assert!(!lines.iter().any(|l| l.contains("ten-may")), "{lines:?}");
    }

    let refuses = MailServer::start(Script {
        login: true,
        starttls: true,
        answers: vec![("STARTTLS", "454 4.7.0 not now".to_owned())],
        ..Script::default()
    });
    let url = format!("smtp://{LOGIN}@{own}:{}", refuses.port);
    let error = checked("STARTTLS refused", mailer(&url).send(hello()).await);
    assert!(error.is_repeatable(), "{error:?}");
    silent(&refuses, "STARTTLS refused");

    let accepts = MailServer::start(Script {
        login: true,
        starttls: true,
        ..Script::default()
    });
    let url = format!("smtp://{LOGIN}@{own}:{}", accepts.port);
    let error = checked("broken TLS", mailer(&url).send(hello()).await);
    assert!(matches!(error, PortError::Unavailable(_)), "{error:?}");
    silent(&accepts, "broken TLS");
    assert_eq!(accepts.after_starttls(), [0x16], "a TLS handshake follows");

    // `smtps://` starts with TLS, on this machine as well.
    for host in [LOCAL, own] {
        let listener = std::net::TcpListener::bind((host, 0)).expect("a free port");
        let port = listener.local_addr().expect("its address").port();
        let first = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("a connection");
            let wait = Some(Duration::from_secs(20));
            stream.set_read_timeout(wait).expect("a limit");
            let mut byte = [0; 1];
            std::io::Read::read_exact(&mut stream, &mut byte).map(|()| byte[0])
        });
        let url = format!("smtps://{LOGIN}@{host}:{port}");
        let error = checked("smtps", mailer(&url).send(hello()).await);
        assert!(matches!(error, PortError::Unavailable(_)), "{error:?}");
        let first = first.join().expect("no panic").expect("a first byte");
        assert_eq!(first, 0x16, "TLS from the first byte");
    }

    // A real server whose certificate has the right name, but nobody has
    // signed it.
    let (cert, key) = (
        format!("--smtp-tls-cert=sans:{own}"),
        format!("--smtp-tls-key=sans:{own}"),
    );
    let unknown = Mailpit::start(own, &[&cert, &key]).await;
    let offer = ehlo(own, unknown.port).expect("an answer");
    assert!(offer.contains("STARTTLS"), "{offer}");
    let url = format!("smtp://{own}:{}", unknown.port);
    let error = checked("unknown certificate", mailer(&url).send(hello()).await);
    assert!(matches!(error, PortError::Unavailable(_)), "{error:?}");
    assert_eq!(unknown.mails().await.len(), 0, "nothing was delivered");
}

/// Wherever a log line names the reader's domain, the name before it is cut.
fn addresses_are_cut(logs: &Logs) {
    let text = logs.text();
    keeps_secrets("log", &text);
    let parts: Vec<&str> = text.split(TO_DOMAIN).collect();
    for before in &parts[..parts.len() - 1] {
        let tail: String = before.chars().rev().take(40).collect();
        assert!(tail.starts_with("***l"), "a longer address in the log");
    }
}

mod mailer {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn vietnamese_roundtrip() {
        let logs = Logs::capture();
        let all = async {
            arrives_unchanged().await;
            wrong_settings(&logs).await;
            refused_unsent().await;
            answers_are_sorted().await;
            one_limit_for_all().await;
            encrypted_or_not_at_all().await;
        };
        let done = tokio::time::timeout(Duration::from_secs(300), all).await;
        assert!(done.is_ok(), "the test takes too long");
        addresses_are_cut(&logs);
    }
}

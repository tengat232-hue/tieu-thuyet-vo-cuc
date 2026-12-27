//! The coder's own tests for PL-03: what the acceptance pack leaves to them.

#[path = "support/pl03.rs"]
mod support;

use platform::Secret;
use platform::ports::{Mail, Mailer, PortError, SmtpMailer};

use support::{Logs, MailServer, Script, own_address};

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

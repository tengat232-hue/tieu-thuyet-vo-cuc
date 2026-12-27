//! Mail port (PL-01) and the adapter for a mail server over SMTP (PL-03).

use std::fmt;
use std::net::IpAddr;
use std::time::Duration;

use lettre::address::Address;
use lettre::message::header::ContentType;
use lettre::message::{Mailbox, Message};
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::transport::smtp::client::{AsyncSmtpConnection, Certificate, TlsParameters};
use lettre::transport::smtp::extension::ClientId;
use tokio::time::{Instant, timeout_at};
use url::Url;
use uuid::Uuid;

use super::PortError;
use crate::config::Secret;

/// One mail to send. The content never reaches a log line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mail {
    pub to: String,
    pub subject: String,
    pub text: String,
}

#[async_trait::async_trait]
pub trait Mailer: Send + Sync {
    async fn send(&self, mail: Mail) -> Result<(), PortError>;
}

/// Without mail configuration: one log line, no address, no content, success.
#[derive(Debug, Default)]
pub struct LogMailer;

#[async_trait::async_trait]
impl Mailer for LogMailer {
    async fn send(&self, _mail: Mail) -> Result<(), PortError> {
        tracing::info!(to = %_mail.to, "mail not configured; mail dropped");
        Ok(())
    }
}

/// Mail is configured but cannot be sent with these settings: fail loudly
/// instead of dropping mail in silence.
#[derive(Debug, Default)]
pub struct UnavailableMailer;

#[async_trait::async_trait]
impl Mailer for UnavailableMailer {
    async fn send(&self, _mail: Mail) -> Result<(), PortError> {
        Err(PortError::Unavailable(
            "mail adapter is not built yet".to_owned(),
        ))
    }
}

/// For the whole sending, from the first connection to the last answer.
const LIMIT: Duration = Duration::from_secs(10);

/// Codes that speak about the login of the site, not about one mail.
const LOGIN_CODES: [u16; 4] = [530, 534, 535, 538];

/// How a connection is protected. There is no "encrypted if possible".
enum Protection {
    /// Only for a server on this machine.
    None,
    /// STARTTLS before the login and before any address, or no mail.
    StartTls(TlsParameters),
    /// TLS from the first byte.
    Tls(TlsParameters),
}

/// Sends plain-text mails through the mail server of `VOCUC_SMTP_URL`.
pub struct SmtpMailer {
    host: String,
    port: u16,
    protection: Protection,
    login: Option<Credentials>,
    from: Address,
    /// The name in `EHLO`: the domain of the sender, never the name of this machine.
    hello: ClientId,
}

impl fmt::Debug for SmtpMailer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SmtpMailer").finish_non_exhaustive()
    }
}

fn is_local(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Checks the certificate and its name, against the known authorities and `roots`.
fn tls(host: &str, roots: Vec<Certificate>) -> Result<TlsParameters, PortError> {
    roots
        .into_iter()
        .fold(
            TlsParameters::builder(host.to_owned()),
            lettre::transport::smtp::client::TlsParametersBuilder::add_root_certificate,
        )
        .build()
        .map_err(|_| PortError::Invalid("no TLS is possible with this mail server name"))
}

/// Undoes the percent-encoding of a user name or password in an address.
fn decoded(part: &str) -> String {
    // The form decoder also reads `+` and `&`, which are ordinary letters here.
    let form = format!("={}", part.replace('+', "%2B").replace('&', "%26"));
    url::form_urlencoded::parse(form.as_bytes())
        .map(|(_, value)| value)
        .collect()
}

/// The only form of a reader's address in a log line: `l***@example.com`.
fn masked(address: &Address) -> String {
    let first: String = address.user().chars().take(1).collect();
    format!("{first}***@{}", address.domain())
}

/// The error for a failed step. Keeps the code of the server and never its
/// text, which often repeats the address.
fn failed(step: &str, error: &lettre::transport::smtp::Error) -> PortError {
    let Some(code) = error.status().map(u16::from) else {
        return PortError::Unavailable(format!("mail: {step} failed"));
    };
    if code < 500 || LOGIN_CODES.contains(&code) {
        PortError::Unavailable(format!("mail: {step} failed, SMTP code {code}"))
    } else {
        PortError::Rejected(code)
    }
}

impl SmtpMailer {
    /// `url` is `smtps://` or `smtp://` with an optional login, a host and an
    /// optional port (465 and 587). `from` is a plain address.
    pub fn new(url: &Secret<String>, from: &str) -> Result<Self, PortError> {
        const BAD_URL: PortError =
            PortError::Invalid("a mail server is smtps://user:password@host:port, or smtp://");
        let url = Url::parse(url.expose()).map_err(|_| BAD_URL)?;
        let extra =
            !matches!(url.path(), "" | "/") || url.query().is_some() || url.fragment().is_some();
        if extra {
            return Err(BAD_URL);
        }
        let host = url.host_str().ok_or(BAD_URL)?;
        let host = host.trim_matches(['[', ']']);
        let (protection, port) = match url.scheme() {
            "smtps" => (Protection::Tls(tls(host, Vec::new())?), 465),
            "smtp" if is_local(host) => (Protection::None, 587),
            "smtp" => (Protection::StartTls(tls(host, Vec::new())?), 587),
            _ => return Err(BAD_URL),
        };
        let login = (!url.username().is_empty()).then(|| {
            let password = url.password().unwrap_or_default();
            Credentials::new(decoded(url.username()), decoded(password))
        });
        let from: Address = from
            .parse()
            .map_err(|_| PortError::Invalid("the sender is not one mail address"))?;
        Ok(Self {
            host: host.to_owned(),
            port: url.port().unwrap_or(port),
            protection,
            login,
            hello: ClientId::Domain(from.domain().to_owned()),
            from,
        })
    }

    /// The finished mail. Refuses what could add a header or a second reader.
    fn message(&self, mail: Mail, to: Address) -> Result<Message, PortError> {
        let id = format!("<{}@{}>", Uuid::now_v7(), self.from.domain());
        Message::builder()
            .from(Mailbox::new(None, self.from.clone()))
            .to(Mailbox::new(None, to))
            .subject(mail.subject)
            .message_id(Some(id))
            .header(ContentType::TEXT_PLAIN)
            .body(mail.text)
            .map_err(|_| PortError::Invalid("this mail cannot be written"))
    }

    /// Returns the connection as soon as the server has accepted the mail.
    async fn deliver(&self, message: &Message) -> Result<AsyncSmtpConnection, PortError> {
        let from_start = match &self.protection {
            Protection::Tls(tls) => Some(tls.clone()),
            Protection::None | Protection::StartTls(_) => None,
        };
        let server = (self.host.as_str(), self.port);
        let mut connection =
            AsyncSmtpConnection::connect_tokio1(server, None, &self.hello, from_start, None)
                .await
                .map_err(|e| failed("connection", &e))?;
        if let Protection::StartTls(tls) = &self.protection {
            // Whatever the code: the fault is the server's, not this mail's.
            connection
                .starttls(tls.clone(), &self.hello)
                .await
                .map_err(|_| PortError::Unavailable("mail: STARTTLS failed".to_owned()))?;
        }
        if let Some(login) = &self.login {
            connection
                .auth(&[Mechanism::Plain, Mechanism::Login], login)
                .await
                .map_err(|e| failed("login", &e))?;
        }
        connection
            .send(message.envelope(), &message.formatted())
            .await
            .map_err(|e| failed("sending", &e))?;
        Ok(connection)
    }
}

#[async_trait::async_trait]
impl Mailer for SmtpMailer {
    async fn send(&self, mail: Mail) -> Result<(), PortError> {
        let mut text = mail.to.chars().chain(mail.subject.chars());
        if text.any(char::is_control) {
            return Err(PortError::Invalid(
                "a control character in the address or the subject",
            ));
        }
        let to: Address = mail
            .to
            .parse()
            .map_err(|_| PortError::Invalid("not one mail address"))?;
        let reader = masked(&to);
        let message = self.message(mail, to)?;
        let deadline = Instant::now() + LIMIT;
        let sent = timeout_at(deadline, self.deliver(&message))
            .await
            .unwrap_or_else(|_| Err(PortError::Unavailable("mail: time limit".to_owned())));
        match sent {
            Ok(mut connection) => {
                tracing::info!(to = reader, "mail sent");
                // The mail has arrived: a bad goodbye must not send it again.
                let _ = timeout_at(deadline, connection.quit()).await;
                Ok(())
            }
            Err(error) => {
                tracing::warn!(to = reader, ?error, "mail not sent");
                Err(error)
            }
        }
    }
}

#[cfg(feature = "testing")]
#[derive(Debug, Default)]
pub struct FakeMailer {
    pub sent: std::sync::Mutex<Vec<Mail>>,
}

#[cfg(feature = "testing")]
#[async_trait::async_trait]
impl Mailer for FakeMailer {
    async fn send(&self, mail: Mail) -> Result<(), PortError> {
        self.sent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(mail);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};

    fn mailer(url: &str) -> Result<SmtpMailer, PortError> {
        SmtpMailer::new(&Secret::new(url.to_owned()), "no-reply@example.com")
    }

    #[test]
    fn the_address_decides_port_and_protection() {
        for (url, host, port, protection) in [
            ("smtps://mail.example.com", "mail.example.com", 465, "tls"),
            ("smtps://127.0.0.1:1", "127.0.0.1", 1, "tls"),
            ("smtp://mail.example.com/", "mail.example.com", 587, "start"),
            ("smtp://192.0.2.1:25", "192.0.2.1", 25, "start"),
            (
                "smtp://localhost.example.com",
                "localhost.example.com",
                587,
                "start",
            ),
            ("smtp://[2001:db8::1]:25", "2001:db8::1", 25, "start"),
            ("smtp://LocalHost", "LocalHost", 587, "none"),
            ("smtp://127.9.9.9", "127.9.9.9", 587, "none"),
            ("smtp://[::1]:1025", "::1", 1025, "none"),
        ] {
            let mailer = mailer(url).unwrap();
            let found = match mailer.protection {
                Protection::None => "none",
                Protection::StartTls(_) => "start",
                Protection::Tls(_) => "tls",
            };
            assert_eq!((mailer.host.as_str(), mailer.port), (host, port), "{url}");
            assert_eq!(found, protection, "{url}");
        }
    }

    #[test]
    fn other_addresses_are_refused_without_their_text() {
        for url in [
            "",
            "marke",
            "http://marke.example.com",
            "smtp:///marke",
            "smtp://marke.example.com/path",
            "smtp://marke.example.com?tls=none",
            "smtp://marke.example.com#part",
        ] {
            let error = mailer(url).err();
            assert!(matches!(error, Some(PortError::Invalid(_))), "{url}");
            assert!(!format!("{error:?}").contains("marke"), "{url}");
        }
        let secret = mailer("smtps://ten:marke@mail.example.com").unwrap();
        assert_eq!(format!("{secret:?}"), "SmtpMailer { .. }");
    }

    #[test]
    fn logins_are_decoded_and_addresses_masked() {
        for (part, text) in [
            ("a+b&c=d%20%2B%26%3D%25", "a+b&c=d +&=%"),
            ("m%E1%BA%ADt", "mật"),
            ("", ""),
        ] {
            assert_eq!(decoded(part), text);
        }
        for (address, text) in [
            ("lan.nguyen@example.com", "l***@example.com"),
            ("x@example.com", "x***@example.com"),
        ] {
            assert_eq!(masked(&address.parse().unwrap()), text);
        }
    }

    /// A folder with an authority and certificates made by it, removed at the end.
    struct Authority(PathBuf);

    impl Drop for Authority {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn openssl(folder: &Path, args: &str) {
        let output = Command::new("openssl")
            .args(args.split(' '))
            .current_dir(folder)
            .output()
            .expect("this test needs the program openssl");
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{args}: {said}");
    }

    impl Authority {
        fn new() -> Self {
            let folder = std::env::temp_dir().join(format!("pl03-{}", Uuid::now_v7()));
            std::fs::create_dir(&folder).unwrap();
            let settings = "[req]\ndistinguished_name=dn\n[dn]\n\
                [ca]\nbasicConstraints=critical,CA:TRUE\n\
                [right]\nbasicConstraints=critical,CA:FALSE\nsubjectAltName=IP:127.0.0.1\n\
                [wrong]\nbasicConstraints=critical,CA:FALSE\n\
                subjectAltName=DNS:other.example.com,IP:127.0.0.2\n";
            std::fs::write(folder.join("settings"), settings).unwrap();
            let authority = Self(folder);
            authority.sign("ca", "");
            authority.sign("right", " -CA ca.pem -CAkey ca.key");
            authority.sign("wrong", " -CA ca.pem -CAkey ca.key");
            authority
        }

        fn sign(&self, name: &str, by: &str) {
            let args = format!(
                "req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 2 \
                 -config settings -extensions {name} -subj /CN={name} \
                 -keyout {name}.key -out {name}.pem{by}"
            );
            openssl(&self.0, &args);
        }

        /// A mail server over TLS that knows all its answers before the questions.
        fn serve(&self, name: &str) -> (Child, u16) {
            let mut child = Command::new("openssl")
                .args(["s_server", "-accept", "127.0.0.1:0", "-crlf"])
                .args([
                    "-cert",
                    &format!("{name}.pem"),
                    "-key",
                    &format!("{name}.key"),
                ])
                .current_dir(&self.0)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let answers = "220 hi\n250 me\n250 ok\n250 ok\n354 go\n250 done\n221 bye\n";
            let input = child.stdin.as_mut().unwrap();
            input.write_all(answers.as_bytes()).unwrap();
            let output = BufReader::new(child.stdout.as_mut().unwrap());
            let port = output.lines().map(Result::unwrap).find_map(|line| {
                line.strip_prefix("ACCEPT ")?
                    .rsplit(':')
                    .next()?
                    .parse()
                    .ok()
            });
            (child, port.expect("a port"))
        }
    }

    /// The authority is known in both cases; only the name is another one.
    #[tokio::test]
    async fn a_certificate_for_another_name_is_refused() {
        let authority = Authority::new();
        let root = std::fs::read(authority.0.join("ca.pem")).unwrap();
        for (name, accepted) in [("right", true), ("wrong", false)] {
            let (mut server, port) = authority.serve(name);
            let mut mailer = mailer(&format!("smtps://127.0.0.1:{port}")).unwrap();
            let root = Certificate::from_pem(&root).unwrap();
            mailer.protection = Protection::Tls(tls(&mailer.host, vec![root]).unwrap());
            let mail = Mail {
                to: "lan@example.com".to_owned(),
                subject: "Chào".to_owned(),
                text: "Chào".to_owned(),
            };
            let sent = mailer.send(mail).await;
            server.kill().unwrap();
            server.wait().unwrap();
            if accepted {
                assert_eq!(sent, Ok(()));
            } else {
                let refused = "mail: connection failed".to_owned();
                assert_eq!(sent, Err(PortError::Unavailable(refused)));
            }
        }
    }
}

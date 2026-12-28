//! Shared application state (M0-29, PL-01, INTEGRATION section 4).

use std::sync::Arc;

use kernel::Clock;
use url::{Host, Url};

use crate::config::{Config, Secret};
use crate::db::Db;
use crate::module::Registry;
use crate::ports::{
    Alerter, Captcha, CdnPurger, LocalStore, LogAlerter, LogCdnPurger, LogMailer, Mailer,
    NextJsRevalidator, NoKeyCaptcha, NoopRevalidator, ObjectStore, PageRevalidator, SmtpMailer,
    TelegramAlerter, TurnstileCaptcha, UnavailableAlerter, UnavailableMailer,
    UnavailableObjectStore,
};

/// Ports to outside systems (ARCHITECTURE section 10).
pub struct Ports {
    pub page_revalidator: Arc<dyn PageRevalidator>,
    pub mailer: Arc<dyn Mailer>,
    pub alerter: Arc<dyn Alerter>,
    pub captcha: Arc<dyn Captcha>,
    pub store: Arc<dyn ObjectStore>,
    pub cdn: Arc<dyn CdnPurger>,
    /// The address of the site, for links in mails.
    pub public_origin: Url,
}

impl Default for Ports {
    fn default() -> Self {
        Self {
            page_revalidator: Arc::new(NoopRevalidator),
            mailer: Arc::new(LogMailer),
            alerter: Arc::new(LogAlerter),
            captcha: Arc::new(NoKeyCaptcha { accept: false }),
            store: Arc::new(UnavailableObjectStore),
            cdn: Arc::new(LogCdnPurger),
            public_origin: Url::parse("http://localhost:3000").expect("a valid address"),
        }
    }
}

/// Without a captcha key only a local site accepts everybody (PL-01).
fn captcha_without_key(config: &Config) -> NoKeyCaptcha {
    let accept = match config.public_origin.host() {
        Some(Host::Domain(domain)) => domain == "localhost",
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    NoKeyCaptcha { accept }
}

impl Ports {
    #[must_use]
    pub fn from_config(config: &Config) -> Self {
        let page_revalidator: Arc<dyn PageRevalidator> =
            match (&config.revalidate_url, &config.revalidate_secret) {
                (Some(url), Some(secret)) => Arc::new(NextJsRevalidator::new(
                    url.clone(),
                    Secret::new(secret.expose().clone()),
                    config.warm_base_url.clone(),
                )),
                _ => Arc::new(NoopRevalidator),
            };
        let alerter: Arc<dyn Alerter> = match (&config.telegram_token, &config.telegram_chat) {
            (Some(token), Some(chat)) => Arc::new(TelegramAlerter::new(
                Secret::new(token.expose().clone()),
                chat.clone(),
            )),
            (Some(_), None) => Arc::new(UnavailableAlerter),
            (None, _) => Arc::new(LogAlerter),
        };
        let captcha: Arc<dyn Captcha> = match &config.turnstile_secret {
            Some(secret) => Arc::new(TurnstileCaptcha::new(Secret::new(secret.expose().clone()))),
            None => Arc::new(captcha_without_key(config)),
        };
        Self {
            page_revalidator,
            mailer: mailer(config),
            alerter,
            captcha,
            store: store(config),
            cdn: Arc::new(LogCdnPurger),
            public_origin: config.public_origin.clone(),
        }
    }
}

/// Settings that cannot be used do not stop the server: one ERROR line, and
/// every mail fails loudly.
fn mailer(config: &Config) -> Arc<dyn Mailer> {
    let Some(url) = &config.smtp_url else {
        return Arc::new(LogMailer);
    };
    let from = config.mail_from.as_deref().unwrap_or_default();
    match SmtpMailer::new(url, from) {
        Ok(mailer) => Arc::new(mailer),
        Err(error) => {
            tracing::error!(
                ?error,
                "VOCUC_SMTP_URL or VOCUC_MAIL_FROM is wrong; no mail"
            );
            Arc::new(UnavailableMailer)
        }
    }
}

/// The same for the file store.
fn store(config: &Config) -> Arc<dyn ObjectStore> {
    let Some(root) = &config.media_dir else {
        return Arc::new(UnavailableObjectStore);
    };
    match LocalStore::open(root.clone()) {
        Ok(store) => Arc::new(store),
        Err(error) => {
            tracing::error!(?error, "VOCUC_MEDIA_DIR cannot be used; no file store");
            Arc::new(UnavailableObjectStore)
        }
    }
}

#[derive(Clone)]
pub struct AppState {
    pub db: Db,
    pub ports: Arc<Ports>,
    pub config: Arc<Config>,
    pub clock: Arc<dyn Clock>,
    pub registry: Arc<Registry>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::{Alert, Mail, ObjectKey, PortError};
    use bytes::Bytes;
    use std::collections::HashMap;
    use std::net::IpAddr;

    fn config(origin: &str, extra: &[(&str, &str)]) -> Config {
        let mut map: HashMap<String, String> = extra
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        map.insert(
            "VOCUC_DATABASE_URL".to_owned(),
            "postgres://app:pw@127.0.0.1:5432/vocuc".to_owned(),
        );
        map.insert("VOCUC_PUBLIC_ORIGIN".to_owned(), origin.to_owned());
        Config::from_map(&map).unwrap()
    }

    fn mail() -> Mail {
        Mail {
            to: "reader@example.com".to_owned(),
            subject: "subject".to_owned(),
            text: "text".to_owned(),
        }
    }

    fn key() -> ObjectKey {
        ObjectKey::parse(&format!("orig/{}", "0".repeat(64))).unwrap()
    }

    #[tokio::test]
    async fn default_ports_do_nothing_but_refuse_captcha() {
        let ports = Ports::default();
        assert_eq!(ports.mailer.send(mail()).await, Ok(()));
        assert_eq!(
            ports
                .alerter
                .alert(Alert {
                    text: "wake up".to_owned()
                })
                .await,
            Ok(())
        );
        assert_eq!(ports.cdn.purge(&[]).await, Ok(()));
        let ip: IpAddr = "127.0.0.1".parse().unwrap();
        assert_eq!(ports.captcha.verify("t", ip).await, Ok(false));
        assert!(matches!(
            ports.store.get(&key()).await,
            Err(PortError::Unavailable(_))
        ));
        assert_eq!(ports.page_revalidator.revalidate(&[]).await, Ok(0));
    }

    #[tokio::test]
    async fn captcha_without_key_accepts_only_local_origins() {
        let ip: IpAddr = "203.0.113.7".parse().unwrap();
        for (origin, accepts) in [
            ("http://localhost:3000", true),
            ("http://localhost", true),
            ("http://127.0.0.1:3000", true),
            ("http://127.0.0.2:3000", true),
            ("http://[::1]:3000", true),
            ("https://thuvienvocuc.example", false),
            ("http://localhost.example.com", false),
            ("http://192.168.1.10:3000", false),
            ("http://[::2]:3000", false),
        ] {
            let ports = Ports::from_config(&config(origin, &[]));
            assert_eq!(ports.captcha.verify("t", ip).await, Ok(accepts), "{origin}");
        }
    }

    #[tokio::test]
    async fn configured_services_fail_until_their_adapter() {
        let ip: IpAddr = "203.0.113.7".parse().unwrap();
        let ports = Ports::from_config(&config(
            "http://localhost:3000",
            &[
                ("VOCUC_SMTP_URL", "smtps://user:pw@mail.example:465"),
                ("VOCUC_MAIL_FROM", "@"),
                ("VOCUC_TELEGRAM_TOKEN", "123:token"),
                ("VOCUC_TELEGRAM_CHAT", "-10042"),
                ("VOCUC_TURNSTILE_SECRET", "secret"),
                ("VOCUC_MEDIA_DIR", "/nonexistent/vocuc/media"),
            ],
        ));
        assert!(matches!(
            ports.mailer.send(mail()).await,
            Err(PortError::Unavailable(_))
        ));
        // Input that the adapters refuse without a request: no other port
        // answers like this, and nobody asks Telegram or Cloudflare.
        assert_eq!(
            ports
                .alerter
                .alert(Alert {
                    text: String::new()
                })
                .await,
            Err(PortError::Invalid("an alert without text"))
        );
        assert_eq!(ports.captcha.verify("", ip).await, Ok(false));
        assert!(matches!(
            ports.store.put(&key(), Bytes::from_static(b"x")).await,
            Err(PortError::Unavailable(_))
        ));
        // No CDN setting exists yet, so the purge stays a log line.
        assert_eq!(ports.cdn.purge(&[]).await, Ok(()));

        let ports = Ports::from_config(&config("https://example.com", &[]));
        assert_eq!(ports.mailer.send(mail()).await, Ok(()));
        assert_eq!(
            ports
                .alerter
                .alert(Alert {
                    text: "wake up".to_owned()
                })
                .await,
            Ok(())
        );
    }

    #[tokio::test]
    async fn a_token_without_a_chat_fails() {
        let ports = Ports::from_config(&config(
            "http://localhost:3000",
            &[("VOCUC_TELEGRAM_TOKEN", "123:token")],
        ));
        let alert = Alert {
            text: String::new(),
        };
        let failed = ports.alerter.alert(alert).await;
        assert!(matches!(failed, Err(PortError::Unavailable(_))));
    }
}

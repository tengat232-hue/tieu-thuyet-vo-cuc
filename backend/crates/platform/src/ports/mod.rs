//! Ports to outside systems (M0-30, PL-01, ARCHITECTURE section 10): the
//! backend talks to Next.js only through `PageRevalidator`, and to mail,
//! alerts, captcha, object storage and the CDN through the ports below.
//! An unconfigured port logs one line and succeeds (captcha refuses outside
//! localhost); a port whose settings cannot be used fails instead of dropping
//! work in silence. The adapters are PL-03.

mod alerter;
mod captcha;
mod cdn;
mod mailer;
mod revalidator;
mod store;

pub use alerter::{Alert, Alerter, LogAlerter, TelegramAlerter, UnavailableAlerter};
pub use captcha::{Captcha, NoKeyCaptcha, TurnstileCaptcha, UnavailableCaptcha};
pub use cdn::{CdnPurger, LogCdnPurger};
pub use mailer::{LogMailer, Mail, Mailer, SmtpMailer, UnavailableMailer};
pub use revalidator::{NextJsRevalidator, NoopRevalidator, PageRevalidator, PortError, WarmReport};
pub use store::{LocalStore, ObjectKey, ObjectStore, UnavailableObjectStore};

#[cfg(feature = "testing")]
pub use alerter::FakeAlerter;
#[cfg(feature = "testing")]
pub use captcha::FakeCaptcha;
#[cfg(feature = "testing")]
pub use cdn::FakeCdnPurger;
#[cfg(feature = "testing")]
pub use mailer::FakeMailer;
#[cfg(feature = "testing")]
pub use revalidator::{Call, FakeRevalidator};
#[cfg(feature = "testing")]
pub use store::FakeObjectStore;

/// For requests that hold a secret: no redirect takes it elsewhere, and no
/// proxy from the environment sees it. `limit` is for the whole answer.
fn web_client(limit: std::time::Duration) -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(limit)
        .build()
        .expect("a web client needs no settings")
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;
    use std::net::IpAddr;

    fn key(start: &str, end: &str) -> ObjectKey {
        ObjectKey::parse(&format!("{start}/{}{end}", "ab01".repeat(16))).unwrap()
    }

    fn mail() -> Mail {
        Mail {
            to: "reader@example.com".to_owned(),
            subject: "subject".to_owned(),
            text: "text".to_owned(),
        }
    }

    #[tokio::test]
    async fn unconfigured_ports_log_and_succeed() {
        assert_eq!(LogMailer.send(mail()).await, Ok(()));
        assert_eq!(
            LogAlerter
                .alert(Alert {
                    text: "wake up".to_owned()
                })
                .await,
            Ok(())
        );
        assert_eq!(
            LogCdnPurger
                .purge(&["https://example.com/truyen/x".to_owned()])
                .await,
            Ok(())
        );
        assert_eq!(LogCdnPurger.purge(&[]).await, Ok(()));
    }

    #[tokio::test]
    async fn configured_but_unbuilt_ports_fail() {
        assert!(matches!(
            UnavailableMailer.send(mail()).await,
            Err(PortError::Unavailable(_))
        ));
        assert!(matches!(
            UnavailableAlerter
                .alert(Alert {
                    text: "wake up".to_owned()
                })
                .await,
            Err(PortError::Unavailable(_))
        ));
        let ip: IpAddr = "203.0.113.7".parse().unwrap();
        assert!(matches!(
            UnavailableCaptcha.verify("token", ip).await,
            Err(PortError::Unavailable(_))
        ));
        let store = UnavailableObjectStore;
        let key = key("orig", "");
        assert!(matches!(
            store.put(&key, Bytes::from_static(b"jpg")).await,
            Err(PortError::Unavailable(_))
        ));
        assert!(matches!(
            store.get(&key).await,
            Err(PortError::Unavailable(_))
        ));
        assert!(matches!(
            store.delete(&key).await,
            Err(PortError::Unavailable(_))
        ));
        assert!(matches!(
            store.list("covers/").await,
            Err(PortError::Unavailable(_))
        ));
    }

    #[tokio::test]
    async fn no_key_captcha_answers_its_setting() {
        let ip: IpAddr = "127.0.0.1".parse().unwrap();
        assert_eq!(
            NoKeyCaptcha { accept: true }.verify("t", ip).await,
            Ok(true)
        );
        assert_eq!(
            NoKeyCaptcha { accept: false }.verify("t", ip).await,
            Ok(false)
        );
    }

    #[cfg(feature = "testing")]
    #[tokio::test]
    async fn fakes_record_and_answer() {
        let mailer = FakeMailer::default();
        mailer.send(mail()).await.unwrap();
        assert_eq!(mailer.sent.lock().unwrap().as_slice(), &[mail()]);

        let alerter = FakeAlerter::default();
        let alert = Alert {
            text: "wake up".to_owned(),
        };
        alerter.alert(alert.clone()).await.unwrap();
        assert_eq!(alerter.sent.lock().unwrap().as_slice(), &[alert]);

        let ip: IpAddr = "203.0.113.7".parse().unwrap();
        assert_eq!(FakeCaptcha { answer: true }.verify("t", ip).await, Ok(true));
        assert_eq!(
            FakeCaptcha { answer: false }.verify("t", ip).await,
            Ok(false)
        );

        let cdn = FakeCdnPurger::default();
        let urls = vec!["https://example.com/a".to_owned()];
        cdn.purge(&urls).await.unwrap();
        assert_eq!(cdn.purged.lock().unwrap().as_slice(), &[urls]);

        let store = FakeObjectStore::default();
        let cover = key("orig", "");
        let avatar = key("v", "/m.webp");
        assert_eq!(store.get(&cover).await.unwrap(), None);
        store.put(&cover, Bytes::from_static(b"jpg")).await.unwrap();
        store
            .put(&avatar, Bytes::from_static(b"png"))
            .await
            .unwrap();
        assert_eq!(
            store.get(&cover).await.unwrap(),
            Some(Bytes::from_static(b"jpg"))
        );
        assert_eq!(store.list("orig/").await.unwrap(), vec![cover.clone()]);
        assert_eq!(store.list("").await.unwrap().len(), 2);
        assert_eq!(store.list("nothing/").await.unwrap(), Vec::new());
        store.delete(&cover).await.unwrap();
        assert_eq!(store.get(&cover).await.unwrap(), None);
        let text = format!("orig/{}", "ab01".repeat(16));
        assert_eq!(cover.as_str(), text);
        assert_eq!(cover.to_string(), text);
    }
}

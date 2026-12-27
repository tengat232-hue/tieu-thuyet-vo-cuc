//! Mail port (PL-01 ground; the SMTP adapter is PL-03).

use super::PortError;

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
        tracing::info!("mail not configured; mail dropped");
        Ok(())
    }
}

/// Mail is configured but the adapter is not built yet (PL-03): fail loudly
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

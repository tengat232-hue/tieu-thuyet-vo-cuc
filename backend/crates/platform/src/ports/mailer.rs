//! Mail port (PL-01); the SMTP adapter is PL-03.

use super::PortError;

pub struct Mail {
    pub to: String,
    pub subject: String,
    pub text: String,
}

#[async_trait::async_trait]
pub trait Mailer: Send + Sync {
    async fn send(&self, mail: Mail) -> Result<(), PortError>;
}

/// Without a mail server: one log line, never the address or the text.
pub struct LogMailer;

#[async_trait::async_trait]
impl Mailer for LogMailer {
    async fn send(&self, _mail: Mail) -> Result<(), PortError> {
        tracing::info!("mail not sent: no mail server is configured");
        Ok(())
    }
}

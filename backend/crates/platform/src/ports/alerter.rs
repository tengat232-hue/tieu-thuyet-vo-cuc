//! Alert port (PL-01); the Telegram adapter is PL-03.

use super::PortError;

pub struct Alert {
    pub kind: &'static str,
    pub text: String,
}

#[async_trait::async_trait]
pub trait Alerter: Send + Sync {
    async fn alert(&self, alert: Alert) -> Result<(), PortError>;
}

/// Without a bot: one log line.
pub struct LogAlerter;

#[async_trait::async_trait]
impl Alerter for LogAlerter {
    async fn alert(&self, alert: Alert) -> Result<(), PortError> {
        tracing::warn!(kind = alert.kind, "alert not sent: no bot is configured");
        Ok(())
    }
}

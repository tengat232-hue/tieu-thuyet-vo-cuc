//! Alert port (PL-01 ground; the Telegram adapter is PL-03).

use super::PortError;

/// One alert for the owner. The text never reaches a log line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub text: String,
}

#[async_trait::async_trait]
pub trait Alerter: Send + Sync {
    async fn alert(&self, alert: Alert) -> Result<(), PortError>;
}

/// Without alert configuration: one log line, no content, success.
#[derive(Debug, Default)]
pub struct LogAlerter;

#[async_trait::async_trait]
impl Alerter for LogAlerter {
    async fn alert(&self, _alert: Alert) -> Result<(), PortError> {
        tracing::info!("alerts not configured; alert dropped");
        Ok(())
    }
}

/// Alerts are configured but the adapter is not built yet (PL-03).
#[derive(Debug, Default)]
pub struct UnavailableAlerter;

#[async_trait::async_trait]
impl Alerter for UnavailableAlerter {
    async fn alert(&self, _alert: Alert) -> Result<(), PortError> {
        Err(PortError::Unavailable(
            "alert adapter is not built yet".to_owned(),
        ))
    }
}

#[cfg(feature = "testing")]
#[derive(Debug, Default)]
pub struct FakeAlerter {
    pub sent: std::sync::Mutex<Vec<Alert>>,
}

#[cfg(feature = "testing")]
#[async_trait::async_trait]
impl Alerter for FakeAlerter {
    async fn alert(&self, alert: Alert) -> Result<(), PortError> {
        self.sent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(alert);
        Ok(())
    }
}

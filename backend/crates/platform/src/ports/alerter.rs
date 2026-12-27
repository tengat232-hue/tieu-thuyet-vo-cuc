//! Alert port (PL-01) and the adapter for a Telegram bot (PL-03).

use std::fmt;
use std::time::Duration;

use reqwest::StatusCode;
use url::Url;

use super::{PortError, web_client};
use crate::config::Secret;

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

/// Alerts are configured, but not completely.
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

const TELEGRAM: &str = "https://api.telegram.org";

/// The longest alert, in characters.
const LONGEST: usize = 1_000;

/// Sends alerts as a Telegram bot, as plain text. A failed alert is repeated
/// by its job, never here.
pub struct TelegramAlerter {
    client: reqwest::Client,
    api: Url,
    token: Secret<String>,
    chat: String,
}

impl fmt::Debug for TelegramAlerter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TelegramAlerter").finish_non_exhaustive()
    }
}

/// Cuts a long text between two characters; `…` shows it.
fn shortened(text: &str) -> String {
    if text.chars().count() > LONGEST {
        text.chars().take(LONGEST - 1).chain(['…']).collect()
    } else {
        text.to_owned()
    }
}

impl TelegramAlerter {
    #[must_use]
    pub fn new(token: Secret<String>, chat: String) -> Self {
        Self {
            client: web_client(Duration::from_secs(10)),
            api: Url::parse(TELEGRAM).expect("a constant address"),
            token,
            chat,
        }
    }

    /// For tests: another server in place of Telegram.
    #[must_use]
    pub fn with_api(self, base: Url) -> Self {
        Self { api: base, ..self }
    }

    /// Holds the token: never print it.
    fn address(&self) -> Url {
        let mut address = self.api.clone();
        address.set_path(&format!("/bot{}/sendMessage", self.token.expose()));
        address
    }
}

#[async_trait::async_trait]
impl Alerter for TelegramAlerter {
    async fn alert(&self, alert: Alert) -> Result<(), PortError> {
        // Telegram refuses it as well.
        if alert.text.trim().is_empty() {
            return Err(PortError::Invalid("an alert without text"));
        }
        let message = serde_json::json!({ "chat_id": self.chat, "text": shortened(&alert.text) });
        let request = self.client.post(self.address()).json(&message);
        // An error of `reqwest` prints the address, and with it the token.
        let answer = request
            .send()
            .await
            .map_err(|e| PortError::Unavailable(format!("Telegram: {}", e.without_url())))?;
        let status = answer.status();
        if status.is_success() {
            Ok(())
        } else if status.is_client_error() && status != StatusCode::TOO_MANY_REQUESTS {
            Err(PortError::Rejected(status.as_u16()))
        } else {
            let status = status.as_u16();
            Err(PortError::Unavailable(format!("Telegram: HTTP {status}")))
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_telegram_and_shows_no_token() {
        let alerter = TelegramAlerter::new(Secret::new("123:marke".to_owned()), "-42".to_owned());
        let address = "https://api.telegram.org/bot123:marke/sendMessage";
        assert_eq!(alerter.address().as_str(), address);
        assert_eq!(format!("{alerter:?}"), "TelegramAlerter { .. }");
    }
}

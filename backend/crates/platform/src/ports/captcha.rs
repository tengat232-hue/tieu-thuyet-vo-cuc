//! Captcha port (PL-01) and the adapter for Cloudflare Turnstile (PL-03).

use std::fmt;
use std::net::IpAddr;
use std::time::Duration;

use serde_json::Value;
use url::Url;

use super::{PortError, web_client};
use crate::config::Secret;

#[async_trait::async_trait]
pub trait Captcha: Send + Sync {
    async fn verify(&self, token: &str, ip: IpAddr) -> Result<bool, PortError>;
}

/// Without a captcha key: accepts only when the public origin is `localhost`
/// or a loopback address, refuses everybody elsewhere (PL-01). The program
/// still starts without a key.
#[derive(Debug, Clone, Copy)]
pub struct NoKeyCaptcha {
    pub accept: bool,
}

#[async_trait::async_trait]
impl Captcha for NoKeyCaptcha {
    async fn verify(&self, _token: &str, _ip: IpAddr) -> Result<bool, PortError> {
        Ok(self.accept)
    }
}

/// No captcha can be checked: refuse by failing, never by accepting.
#[derive(Debug, Default)]
pub struct UnavailableCaptcha;

#[async_trait::async_trait]
impl Captcha for UnavailableCaptcha {
    async fn verify(&self, _token: &str, _ip: IpAddr) -> Result<bool, PortError> {
        Err(PortError::Unavailable(
            "captcha adapter is not built yet".to_owned(),
        ))
    }
}

const TURNSTILE: &str = "https://challenges.cloudflare.com/turnstile/v0/siteverify";

/// Longer tokens do not exist, says Cloudflare.
const LONGEST_TOKEN: usize = 2_048;

/// Asks Cloudflare whether a token is good. Without a clear yes the reader
/// is not verified; a fault never becomes an error or a yes.
pub struct TurnstileCaptcha {
    client: reqwest::Client,
    endpoint: Url,
    secret: Secret<String>,
}

impl fmt::Debug for TurnstileCaptcha {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TurnstileCaptcha").finish_non_exhaustive()
    }
}

impl TurnstileCaptcha {
    #[must_use]
    pub fn new(secret: Secret<String>) -> Self {
        Self {
            // For the whole answer, not for each part of it.
            client: web_client(Duration::from_secs(5)),
            endpoint: Url::parse(TURNSTILE).expect("a constant address"),
            secret,
        }
    }

    /// For tests: another server in place of Cloudflare.
    #[must_use]
    pub fn with_endpoint(self, url: Url) -> Self {
        Self {
            endpoint: url,
            ..self
        }
    }

    /// The answer of the service, or why there is none.
    async fn ask(&self, token: &str) -> Result<Value, String> {
        // The address of the reader stays here: with two networks (IPv4 and
        // IPv6) it can differ from the one that Cloudflare has seen.
        let form = [
            ("secret", self.secret.expose().as_str()),
            ("response", token),
        ];
        let request = self.client.post(self.endpoint.clone()).form(&form);
        let answer = request
            .send()
            .await
            .map_err(|e| e.without_url().to_string())?;
        let status = answer.status();
        if !status.is_success() {
            return Err(format!("HTTP {}", status.as_u16()));
        }
        answer.json().await.map_err(|e| e.without_url().to_string())
    }
}

/// Does Cloudflare refuse the key of the site, and not the token?
fn key_refused(answer: &Value) -> bool {
    answer["error-codes"].as_array().is_some_and(|codes| {
        codes.iter().any(|code| {
            matches!(
                code.as_str(),
                Some("invalid-input-secret" | "missing-input-secret")
            )
        })
    })
}

#[async_trait::async_trait]
impl Captcha for TurnstileCaptcha {
    async fn verify(&self, token: &str, _ip: IpAddr) -> Result<bool, PortError> {
        if !(1..=LONGEST_TOKEN).contains(&token.len()) {
            return Ok(false);
        }
        match self.ask(token).await {
            Ok(answer) => {
                if key_refused(&answer) {
                    tracing::warn!("Turnstile refuses VOCUC_TURNSTILE_SECRET; nobody is verified");
                }
                Ok(answer["success"] == Value::Bool(true))
            }
            Err(reason) => {
                tracing::warn!(reason, "Turnstile gave no answer; not verified");
                Ok(false)
            }
        }
    }
}

#[cfg(feature = "testing")]
#[derive(Debug, Clone, Copy)]
pub struct FakeCaptcha {
    pub answer: bool,
}

#[cfg(feature = "testing")]
#[async_trait::async_trait]
impl Captcha for FakeCaptcha {
    async fn verify(&self, _token: &str, _ip: IpAddr) -> Result<bool, PortError> {
        Ok(self.answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_cloudflare_and_shows_no_key() {
        let captcha = TurnstileCaptcha::new(Secret::new("marke".to_owned()));
        let endpoint = "https://challenges.cloudflare.com/turnstile/v0/siteverify";
        assert_eq!(captcha.endpoint.as_str(), endpoint);
        assert_eq!(format!("{captcha:?}"), "TurnstileCaptcha { .. }");
    }

    #[test]
    fn a_refused_key_is_told_from_a_refused_token() {
        for (codes, refused) in [
            (serde_json::json!(["missing-input-secret"]), true),
            (serde_json::json!(["other", "invalid-input-secret"]), true),
            (serde_json::json!(["invalid-input-response"]), false),
            (serde_json::json!([]), false),
            (serde_json::json!("invalid-input-secret"), false),
        ] {
            let answer = serde_json::json!({ "success": false, "error-codes": codes });
            assert_eq!(key_refused(&answer), refused, "{answer}");
        }
    }
}

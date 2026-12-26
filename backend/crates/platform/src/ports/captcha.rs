//! Captcha port (PL-01 ground; the Turnstile adapter is PL-03).

use std::net::IpAddr;

use super::PortError;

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

/// A key is configured but the adapter is not built yet (PL-03): refuse by
/// failing, never by accepting.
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

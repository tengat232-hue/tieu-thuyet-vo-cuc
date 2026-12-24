//! Captcha port (PL-01); the Turnstile adapter is PL-03.

use std::net::IpAddr;

use url::{Host, Url};

use super::PortError;

#[async_trait::async_trait]
pub trait Captcha: Send + Sync {
    async fn verify(&self, token: &str, ip: IpAddr) -> Result<bool, PortError>;
}

/// Without a key: accepts everybody on a developer's machine, nobody elsewhere.
pub struct KeylessCaptcha {
    accept: bool,
}

impl KeylessCaptcha {
    #[must_use]
    pub fn new(public_origin: &Url) -> Self {
        let accept = match public_origin.host() {
            Some(Host::Domain(name)) => name == "localhost",
            Some(Host::Ipv4(ip)) => ip.is_loopback(),
            Some(Host::Ipv6(ip)) => ip.is_loopback(),
            None => false,
        };
        Self { accept }
    }

    /// Refuses everybody.
    #[must_use]
    pub fn closed() -> Self {
        Self { accept: false }
    }
}

#[async_trait::async_trait]
impl Captcha for KeylessCaptcha {
    async fn verify(&self, _token: &str, _ip: IpAddr) -> Result<bool, PortError> {
        Ok(self.accept)
    }
}

//! CDN purge port (PL-01 ground; the Cloudflare adapter is PL-03).

use super::PortError;

#[async_trait::async_trait]
pub trait CdnPurger: Send + Sync {
    async fn purge(&self, urls: &[String]) -> Result<(), PortError>;
}

/// Without CDN configuration: one log line, no address, success.
#[derive(Debug, Default)]
pub struct LogCdnPurger;

#[async_trait::async_trait]
impl CdnPurger for LogCdnPurger {
    async fn purge(&self, _urls: &[String]) -> Result<(), PortError> {
        tracing::info!("cdn not configured; purge skipped");
        Ok(())
    }
}

#[cfg(feature = "testing")]
#[derive(Debug, Default)]
pub struct FakeCdnPurger {
    pub purged: std::sync::Mutex<Vec<Vec<String>>>,
}

#[cfg(feature = "testing")]
#[async_trait::async_trait]
impl CdnPurger for FakeCdnPurger {
    async fn purge(&self, urls: &[String]) -> Result<(), PortError> {
        self.purged
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(urls.to_vec());
        Ok(())
    }
}

//! CDN purge port (PL-01).

use super::PortError;

#[async_trait::async_trait]
pub trait CdnPurger: Send + Sync {
    async fn purge(&self, urls: &[String]) -> Result<(), PortError>;
}

/// Without a CDN: one log line.
pub struct NoCdn;

#[async_trait::async_trait]
impl CdnPurger for NoCdn {
    async fn purge(&self, urls: &[String]) -> Result<(), PortError> {
        tracing::info!(count = urls.len(), "nothing purged: no CDN is configured");
        Ok(())
    }
}

//! No-op cache (used until Redis/KV is wired).
//!
//! TODO: implement `CacheAdapter` for Redis (`REDIS_URL`).

use async_trait::async_trait;
use ttvc_domain::AppError;
use ttvc_ports::CacheAdapter;

pub struct NoopCache;

#[async_trait]
impl CacheAdapter for NoopCache {
    async fn get(&self, _key: &str) -> Result<Option<String>, AppError> {
        Ok(None)
    }

    async fn set(&self, _key: &str, _value: &str, _ttl_secs: u64) -> Result<(), AppError> {
        Ok(())
    }

    async fn del(&self, _key: &str) -> Result<(), AppError> {
        Ok(())
    }
}

//! Cache port (Redis / Workers KV / in-memory).

use async_trait::async_trait;
use ttvc_domain::AppError;

#[async_trait]
pub trait CacheAdapter: Send + Sync {
    async fn get(&self, key: &str) -> Result<Option<String>, AppError>;
    async fn set(&self, key: &str, value: &str, ttl_secs: u64) -> Result<(), AppError>;
    async fn del(&self, key: &str) -> Result<(), AppError>;
}

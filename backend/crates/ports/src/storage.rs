//! Object storage port (S3 / R2 / OCI / local).

use async_trait::async_trait;
use ttvc_domain::AppError;

#[async_trait]
pub trait StorageAdapter: Send + Sync {
    async fn put(&self, key: &str, bytes: &[u8], content_type: &str) -> Result<String, AppError>;
    async fn delete(&self, key: &str) -> Result<(), AppError>;
    /// Short-lived signed URL for private media.
    async fn signed_url(&self, key: &str, ttl_secs: u64) -> Result<String, AppError>;
}

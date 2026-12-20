//! Object storage stub.
//!
//! TODO: implement `StorageAdapter` for S3/R2/OCI (`STORAGE_DIALECT`).

use async_trait::async_trait;
use ttvc_domain::AppError;
use ttvc_ports::StorageAdapter;

pub struct StubStorage;

#[async_trait]
impl StorageAdapter for StubStorage {
    async fn put(&self, _key: &str, _bytes: &[u8], _content_type: &str) -> Result<String, AppError> {
        Err(AppError::NotImplemented(
            "object storage chưa được cấu hình (STORAGE_DIALECT)".into(),
        ))
    }

    async fn delete(&self, _key: &str) -> Result<(), AppError> {
        Err(AppError::NotImplemented(
            "object storage chưa được cấu hình (STORAGE_DIALECT)".into(),
        ))
    }

    async fn signed_url(&self, _key: &str, _ttl_secs: u64) -> Result<String, AppError> {
        Err(AppError::NotImplemented(
            "object storage chưa được cấu hình (STORAGE_DIALECT)".into(),
        ))
    }
}

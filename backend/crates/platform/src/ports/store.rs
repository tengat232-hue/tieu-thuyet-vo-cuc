//! Object store port (PL-01); the disk adapter is PL-03.

use axum::body::Bytes;

use super::PortError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectKey(pub String);

#[async_trait::async_trait]
pub trait ObjectStore: Send + Sync {
    async fn put(&self, key: &ObjectKey, bytes: Bytes) -> Result<(), PortError>;
    async fn get(&self, key: &ObjectKey) -> Result<Option<Bytes>, PortError>;
    async fn delete(&self, key: &ObjectKey) -> Result<(), PortError>;
    async fn list(&self, prefix: &str) -> Result<Vec<ObjectKey>, PortError>;
}

/// Without a media folder: every call fails.
pub struct NoStore;

fn missing() -> PortError {
    PortError::Unavailable("no media folder is configured".to_owned())
}

#[async_trait::async_trait]
impl ObjectStore for NoStore {
    async fn put(&self, _key: &ObjectKey, _bytes: Bytes) -> Result<(), PortError> {
        Err(missing())
    }

    async fn get(&self, _key: &ObjectKey) -> Result<Option<Bytes>, PortError> {
        Err(missing())
    }

    async fn delete(&self, _key: &ObjectKey) -> Result<(), PortError> {
        Err(missing())
    }

    async fn list(&self, _prefix: &str) -> Result<Vec<ObjectKey>, PortError> {
        Err(missing())
    }
}

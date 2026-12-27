//! Object store port (PL-01 ground; the local-disk adapter is PL-03).

use std::fmt;

use bytes::Bytes;

use super::PortError;

/// The name of one stored object, for example a cover image path.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectKey(String);

impl ObjectKey {
    #[must_use]
    pub fn new(key: impl Into<String>) -> Self {
        Self(key.into())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ObjectKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for ObjectKey {
    fn from(key: &str) -> Self {
        Self(key.to_owned())
    }
}

impl From<String> for ObjectKey {
    fn from(key: String) -> Self {
        Self(key)
    }
}

#[async_trait::async_trait]
pub trait ObjectStore: Send + Sync {
    async fn put(&self, key: &ObjectKey, bytes: Bytes) -> Result<(), PortError>;
    async fn get(&self, key: &ObjectKey) -> Result<Option<Bytes>, PortError>;
    async fn delete(&self, key: &ObjectKey) -> Result<(), PortError>;
    async fn list(&self, prefix: &str) -> Result<Vec<ObjectKey>, PortError>;
}

/// The adapter is not built yet (PL-03): every call fails, nothing is
/// silently dropped.
#[derive(Debug, Default)]
pub struct UnavailableObjectStore;

fn unavailable() -> PortError {
    PortError::Unavailable("object store adapter is not built yet".to_owned())
}

#[async_trait::async_trait]
impl ObjectStore for UnavailableObjectStore {
    async fn put(&self, _key: &ObjectKey, _bytes: Bytes) -> Result<(), PortError> {
        Err(unavailable())
    }

    async fn get(&self, _key: &ObjectKey) -> Result<Option<Bytes>, PortError> {
        Err(unavailable())
    }

    async fn delete(&self, _key: &ObjectKey) -> Result<(), PortError> {
        Err(unavailable())
    }

    async fn list(&self, _prefix: &str) -> Result<Vec<ObjectKey>, PortError> {
        Err(unavailable())
    }
}

#[cfg(feature = "testing")]
#[derive(Debug, Default)]
pub struct FakeObjectStore {
    pub objects: std::sync::Mutex<std::collections::BTreeMap<ObjectKey, Bytes>>,
}

#[cfg(feature = "testing")]
#[async_trait::async_trait]
impl ObjectStore for FakeObjectStore {
    async fn put(&self, key: &ObjectKey, bytes: Bytes) -> Result<(), PortError> {
        self.objects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key.clone(), bytes);
        Ok(())
    }

    async fn get(&self, key: &ObjectKey) -> Result<Option<Bytes>, PortError> {
        Ok(self
            .objects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(key)
            .cloned())
    }

    async fn delete(&self, key: &ObjectKey) -> Result<(), PortError> {
        self.objects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(key);
        Ok(())
    }

    async fn list(&self, prefix: &str) -> Result<Vec<ObjectKey>, PortError> {
        Ok(self
            .objects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .filter(|key| key.as_str().starts_with(prefix))
            .cloned()
            .collect())
    }
}

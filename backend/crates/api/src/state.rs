//! Shared application state (dependency injection root).
//!
//! Built once at startup and cloned into every handler. All dependencies
//! are trait objects — swapping an adapter never touches a route.

use std::sync::Arc;
use ttvc_adapters::{NoopCache, StubAiProvider, StubStorage};
use ttvc_common::AppConfig;
use ttvc_ports::{AiProvider, CacheAdapter, DbAdapter, StorageAdapter};

#[derive(Clone)]
pub struct AppState {
    pub db: Arc<dyn DbAdapter>,
    pub ai: Arc<dyn AiProvider>,
    pub storage: Arc<dyn StorageAdapter>,
    pub cache: Arc<dyn CacheAdapter>,
    pub config: Arc<AppConfig>,
}

impl AppState {
    pub fn new(db: Arc<dyn DbAdapter>, config: Arc<AppConfig>) -> Self {
        let ai_name = config.ai_provider.clone();
        Self {
            db,
            ai: Arc::new(StubAiProvider::new(ai_name)),
            storage: Arc::new(StubStorage),
            cache: Arc::new(NoopCache),
            config,
        }
    }
}

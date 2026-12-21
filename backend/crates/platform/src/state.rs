//! Shared application state (M0-29, INTEGRATION section 4).

use std::sync::Arc;

use kernel::Clock;

use crate::config::{Config, Secret};
use crate::db::Db;
use crate::module::Registry;
use crate::ports::{NextJsRevalidator, NoopRevalidator, PageRevalidator};

/// Ports to outside systems (ARCHITECTURE section 10).
pub struct Ports {
    pub page_revalidator: Arc<dyn PageRevalidator>,
}

impl Default for Ports {
    fn default() -> Self {
        Self {
            page_revalidator: Arc::new(NoopRevalidator),
        }
    }
}

impl Ports {
    #[must_use]
    pub fn from_config(config: &Config) -> Self {
        match (&config.revalidate_url, &config.revalidate_secret) {
            (Some(url), Some(secret)) => Self {
                page_revalidator: Arc::new(NextJsRevalidator::new(
                    url.clone(),
                    Secret::new(secret.expose().clone()),
                    config.warm_base_url.clone(),
                )),
            },
            _ => Self::default(),
        }
    }
}

#[derive(Clone)]
pub struct AppState {
    pub db: Db,
    pub ports: Arc<Ports>,
    pub config: Arc<Config>,
    pub clock: Arc<dyn Clock>,
    pub registry: Arc<Registry>,
}

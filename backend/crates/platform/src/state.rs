//! Shared application state (M0-29, INTEGRATION section 4).

use std::sync::Arc;

use kernel::Clock;

use crate::config::Config;
use crate::db::Db;
use crate::module::Registry;
use crate::ports::{NextJsRevalidator, NoopRevalidator, PageRevalidator};

/// Ports to outside systems (M0-30).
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
        let page_revalidator: Arc<dyn PageRevalidator> = match (
            config.revalidate_url.as_ref(),
            config.revalidate_secret.as_ref(),
        ) {
            (Some(url), Some(secret)) => Arc::new(NextJsRevalidator::new(
                url.clone(),
                crate::config::Secret::new(secret.expose().clone()),
                config.warm_base_url.clone(),
            )),
            _ => Arc::new(NoopRevalidator),
        };
        Self { page_revalidator }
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

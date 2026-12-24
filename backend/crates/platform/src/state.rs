//! Shared application state (M0-29, INTEGRATION section 4).

use std::sync::Arc;

use kernel::Clock;

use crate::config::{Config, Secret};
use crate::db::Db;
use crate::module::Registry;
use crate::ports::{
    Alerter, Captcha, CdnPurger, KeylessCaptcha, LogAlerter, LogMailer, Mailer, NextJsRevalidator,
    NoCdn, NoStore, NoopRevalidator, ObjectStore, PageRevalidator,
};

/// Ports to outside systems (ARCHITECTURE section 10).
pub struct Ports {
    pub page_revalidator: Arc<dyn PageRevalidator>,
    pub mailer: Arc<dyn Mailer>,
    pub alerter: Arc<dyn Alerter>,
    pub captcha: Arc<dyn Captcha>,
    pub store: Arc<dyn ObjectStore>,
    pub cdn: Arc<dyn CdnPurger>,
}

impl Default for Ports {
    fn default() -> Self {
        Self {
            page_revalidator: Arc::new(NoopRevalidator),
            mailer: Arc::new(LogMailer),
            alerter: Arc::new(LogAlerter),
            captcha: Arc::new(KeylessCaptcha::closed()),
            store: Arc::new(NoStore),
            cdn: Arc::new(NoCdn),
        }
    }
}

impl Ports {
    #[must_use]
    pub fn from_config(config: &Config) -> Self {
        let mut ports = Self {
            captcha: Arc::new(KeylessCaptcha::new(&config.public_origin)),
            ..Self::default()
        };
        if let (Some(url), Some(secret)) = (&config.revalidate_url, &config.revalidate_secret) {
            ports.page_revalidator = Arc::new(NextJsRevalidator::new(
                url.clone(),
                Secret::new(secret.expose().clone()),
                config.warm_base_url.clone(),
            ));
        }
        ports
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

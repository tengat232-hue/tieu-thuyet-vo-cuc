//! Shared application state (M0-29, INTEGRATION section 4).

use std::sync::Arc;

use kernel::Clock;

use crate::config::Config;
use crate::db::Db;
use crate::module::Registry;

/// Ports to outside systems; empty in M0-29, M0-30 adds the page
/// revalidator.
#[derive(Debug, Default)]
pub struct Ports {}

#[derive(Clone)]
pub struct AppState {
    pub db: Db,
    pub ports: Arc<Ports>,
    pub config: Arc<Config>,
    pub clock: Arc<dyn Clock>,
    pub registry: Arc<Registry>,
}

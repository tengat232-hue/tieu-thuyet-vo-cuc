//! Shared application state and ports container (M0-29 verify stub, DO NOT MERGE).

use std::sync::Arc;

use kernel::Clock;

use crate::config::Config;
use crate::db::Db;
use crate::module::Registry;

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

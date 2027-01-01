//! Stats module (M0-12, M0-31): read counting, dedupe, daily aggregates.

pub mod api;
mod app {
    pub mod viewer;
}
mod http;
mod parts;
mod runtime;

pub use api::module;

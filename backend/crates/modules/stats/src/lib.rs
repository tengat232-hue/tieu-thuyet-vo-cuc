//! Stats module (M0-12): read counting, dedupe, daily aggregates.

pub mod api;
pub(crate) mod app;
pub(crate) mod http;
pub(crate) mod runtime;

pub use api::module;

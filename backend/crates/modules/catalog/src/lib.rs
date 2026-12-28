//! Catalog module (M0-26): stories, chapters, read facades.

pub mod api;
pub(crate) mod app;
pub(crate) mod http;
pub(crate) mod jobs;
pub(crate) mod parts;

pub use api::module;

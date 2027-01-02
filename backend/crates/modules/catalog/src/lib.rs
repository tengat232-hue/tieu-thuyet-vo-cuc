//! Catalog module (M0-26, CN-02): stories, chapters, read facades and the
//! declared parts of Release 1.

pub mod api;
pub(crate) mod app;
pub(crate) mod jobs;
pub(crate) mod parts;

pub use api::module;

//! Library module (CN-02): shelf, progress and bookmarks have a home;
//! the routes are declared, LB-01 builds them.

pub mod api;
pub(crate) mod jobs;
pub(crate) mod parts;

pub use api::module;

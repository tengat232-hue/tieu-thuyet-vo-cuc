//! Community module (CN-03): comments, ratings and follows have a home;
//! the features are built by CM-01 and CM-02.

pub mod api;
mod comments;
mod jobs;
mod parts;
mod person;

pub use api::module;

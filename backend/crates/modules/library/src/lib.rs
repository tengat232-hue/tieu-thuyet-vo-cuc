//! Library module (PL-01 ground; parts are added by the contract modules).

pub mod api;
pub(crate) mod http;
mod parts;

pub use api::module;

//! Application layer: use-cases orchestrating `domain` + `ports`.
//!
//! This crate knows `ports` (traits) only — never a concrete adapter.
//! Ownership and role checks happen here, not in routes.

pub mod admin;
pub mod audit;
pub mod auth;
pub mod chapter;
pub mod comment;
pub mod interaction;
pub mod moderation;
pub mod ranking;
pub mod story;
pub mod studio;
pub mod taxonomy;
pub mod tokens;

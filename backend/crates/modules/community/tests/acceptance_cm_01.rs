//! Acceptance tests for CM-01 (comments: write, read, hide, the inbox of the author).
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/CM-01/` and checks
//! that every test below runs and passes.
//!
//! The tests ask the routes of `community` as the program serves them. What stands around
//! them (session, CSRF, limits by address) belongs to PL-02 and is not here.
#![allow(clippy::pedantic)]

#[path = "support/cm01_comments.rs"]
mod comments;
#[path = "support/cm01_counts.rs"]
mod counts;
#[path = "support/cm01_hide.rs"]
mod hide;
#[path = "support/cm01_inbox.rs"]
mod inbox;
#[path = "support/cm01_read.rs"]
mod read;
#[path = "support/cm01_support.rs"]
mod support;

//! Acceptance tests for NT-01: telling the followers, the inbox, decisions, and a deleted user.
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this
//! file. CI installs it from `acceptance/packs/NT-01/`.
//!
//! Needs `VOCUC_TEST_DATABASE_URL`.
#![allow(clippy::pedantic)]

#[path = "support/nt01_decisions.rs"]
mod decisions;
#[path = "support/nt01_fanout.rs"]
mod fanout;
#[path = "support/nt01_forget.rs"]
mod forget;
#[path = "support/nt01_inbox.rs"]
mod inbox;
#[path = "support/nt01_support.rs"]
mod support;

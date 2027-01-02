//! Acceptance tests for CT-04 (hiding content and refreshing pages).
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not
//! change this file or the files `support/ct04_*.rs`. CI installs them from
//! `acceptance/packs/CT-04/` and checks that every test runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL`.
#![allow(clippy::pedantic)]

#[path = "support/ct04_refresh.rs"]
mod refresh;
#[path = "support/ct04_support.rs"]
mod support;
#[path = "support/ct04_visibility.rs"]
mod visibility;

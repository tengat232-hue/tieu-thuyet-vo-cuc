//! Acceptance tests for CT-05 (search), the half that lies in the catalog.
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not
//! change this file or the files `support/ct05_*.rs`. CI installs them from
//! `acceptance/packs/CT-05/` and checks that every test runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` with a superuser: one test reads the plans that
//! `auto_explain` reports.
#![allow(clippy::pedantic)]

#[path = "support/ct05_search.rs"]
mod search;
#[path = "support/ct05_slow.rs"]
mod slow;
#[path = "support/ct05_support.rs"]
mod support;

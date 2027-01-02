//! Acceptance tests for CT-05 (search), the half that lies in discovery.
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not
//! change this file or the files `support/ct05_*.rs`. CI installs them from
//! `acceptance/packs/CT-05/` and checks that every test runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL`.
#![allow(clippy::pedantic)]

#[path = "support/ct05_search_api.rs"]
mod search_api;
#[path = "support/ct05_site.rs"]
mod site;
#[path = "support/ct05_suggest.rs"]
mod suggest;

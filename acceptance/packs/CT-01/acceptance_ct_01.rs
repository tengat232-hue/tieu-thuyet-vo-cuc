//! Acceptance tests for CT-01 (public catalog: genres and tags, lists, story page).
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not
//! change this file or the files `support/ct01_*.rs`. CI installs them from
//! `acceptance/packs/CT-01/` and checks that every test runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` with a superuser: one test reads the plans that
//! `auto_explain` reports.
#![allow(clippy::pedantic)]

#[path = "support/ct01_genres.rs"]
mod genres;
#[path = "support/ct01_list.rs"]
mod list;
#[path = "support/ct01_story_page.rs"]
mod story_page;
#[path = "support/ct01_support.rs"]
mod support;

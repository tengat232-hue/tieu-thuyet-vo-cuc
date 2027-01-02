//! Acceptance tests for LB-01 (bookshelf, reading progress, bookmarks).
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not
//! change this file or the files `support/lb01_*.rs`. CI installs them from
//! `acceptance/packs/LB-01/` and checks that every test runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` with a role that may create roles and databases.
#![allow(clippy::pedantic)]

#[path = "support/lb01_bitmap.rs"]
mod bitmap;
#[path = "support/lb01_bookmarks.rs"]
mod bookmarks;
#[path = "support/lb01_deletion.rs"]
mod deletion;
#[path = "support/lb01_progress.rs"]
mod progress;
#[path = "support/lb01_shelf.rs"]
mod shelf;
#[path = "support/lb01_site.rs"]
mod site;

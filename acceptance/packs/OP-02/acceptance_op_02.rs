//! Acceptance tests for OP-02 in `platform`: settings, the reason when the
//! database is gone, the queue of the log, the lines of failed jobs.
//!
//! Written before the implementation (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/OP-02/` and checks that
//! every test runs and passes. Needs `VOCUC_TEST_DATABASE_URL`.
//!
//! One program for all of them: linking is what makes a mutant slow.
#![allow(clippy::pedantic)]

#[path = "support/op02_acquire.rs"]
mod acquire;
#[allow(dead_code)]
#[path = "support/op02_common.rs"]
mod common;
#[path = "support/op02_jobs.rs"]
mod jobs;
#[path = "support/op02_queue.rs"]
mod queue;
#[path = "support/op02_settings.rs"]
mod settings;

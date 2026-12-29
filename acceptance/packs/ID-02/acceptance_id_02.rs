//! Acceptance tests for ID-02 in `identity`: registering, a new password, the own account,
//! the mails with their budget, and leaving.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-02/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

#[path = "support/id02_deletion.rs"]
mod deletion;
#[path = "support/id02_ears.rs"]
mod ears;
#[path = "support/id02_mail.rs"]
mod mail;
#[path = "support/id02_me.rs"]
mod me;
#[path = "support/id02_register.rs"]
mod register;
#[path = "support/id02_reset.rs"]
mod reset;
#[path = "support/id02_site.rs"]
mod site;

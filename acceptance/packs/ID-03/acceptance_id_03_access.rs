//! Acceptance tests for ID-03 in `identity`: the second factor, sanctions, finding accounts
//! and giving roles. The admin area of `governance` has a program of its own.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-03/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

#[path = "support/id03_admin_users.rs"]
mod admin_users;
#[path = "support/id03_roles.rs"]
mod roles;
#[path = "support/id03_sanctions.rs"]
mod sanctions;
#[path = "support/id03_site.rs"]
mod site;
#[path = "support/id03_totp.rs"]
mod totp;

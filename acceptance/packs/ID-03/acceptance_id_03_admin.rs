//! Acceptance tests for ID-03 in `governance`: settings, flags, the audit list and the banner.
//! The second factor, sanctions and roles have a program of their own in `identity`.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-03/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

#[path = "support/id03_admin_config.rs"]
mod admin_config;
#[path = "support/id03_announcement.rs"]
mod announcement;
#[path = "support/id03_audit_list.rs"]
mod audit_list;
#[path = "support/id03_desk.rs"]
mod desk;

//! Acceptance tests for OP-02 in `server`: alerts, the signal to the outside
//! service, the log of the running programs.
//!
//! Written before the implementation (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/OP-02/` and checks that
//! every test runs and passes. Needs `VOCUC_TEST_DATABASE_URL`.
//!
//! One program for all of them: linking is what makes a mutant slow. Nothing here
//! talks to anybody outside 127.0.0.1.
#![allow(clippy::pedantic)]

#[path = "support/op02_alert.rs"]
mod alert;
#[allow(dead_code)]
#[path = "support/op02_common.rs"]
mod common;
#[path = "support/op02_forecast.rs"]
mod forecast;
#[path = "support/op02_heartbeat.rs"]
mod heartbeat;
#[path = "support/op02_http.rs"]
mod http;
#[path = "support/op02_program.rs"]
mod program;
#[path = "support/op02_site.rs"]
mod site;

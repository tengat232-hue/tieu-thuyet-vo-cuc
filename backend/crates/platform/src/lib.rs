//! Throwaway reference `platform` crate for verifying M0-05 pack (DO NOT MERGE).

pub mod db;
pub mod jobs;
#[cfg(feature = "testing")]
pub mod testing;

pub use db::{Db, with_tx};

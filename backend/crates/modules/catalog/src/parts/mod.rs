//! Reference for the proof of the CT-04 pack. Never merged.
#![allow(clippy::pedantic)]

pub(crate) mod refresh;
pub(crate) mod visibility;

/// Is this planted fault switched on?
pub(crate) fn fault(name: &str) -> bool {
    std::env::var("CT04_FAULT").is_ok_and(|on| on == name)
}

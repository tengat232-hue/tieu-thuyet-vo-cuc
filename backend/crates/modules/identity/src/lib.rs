//! Identity module (PL-01 ground; parts are added by the contract modules).

pub mod api;
mod id01;
mod parts;

pub use api::module;

/// Doors for the acceptance pack of ID-01.
#[cfg(feature = "testing")]
pub mod testing {
    pub use crate::id01::{
        device_cookie, forget_user, revoke, revoke_all, set_password, ticket_user,
    };
}

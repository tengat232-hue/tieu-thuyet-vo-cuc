//! Who is acting (INTEGRATION section 3, ADR-019/030).

use crate::{AppError, Capability, CapabilitySet, Timestamp, UserId};

/// Role bundle key, e.g. "reader", "author", "staff-moderation".
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct RoleKey(pub String);

/// Anonymous device identity for read beacons / guest library merge.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct DeviceKey(pub [u8; 16]);

#[derive(Clone, Debug)]
pub enum Actor {
    Guest {
        device: Option<DeviceKey>,
    },
    User {
        id: UserId,
        roles: Vec<RoleKey>,
        capabilities: CapabilitySet,
        verified: bool,
        mfa_at: Option<Timestamp>,
        is_owner: bool,
    },
}

impl Actor {
    #[must_use]
    pub const fn user_id(&self) -> Option<UserId> {
        match self {
            Self::Guest { .. } => None,
            Self::User { id, .. } => Some(*id),
        }
    }

    #[must_use]
    pub const fn can(&self, cap: Capability) -> bool {
        match self {
            Self::Guest { .. } => false,
            Self::User { capabilities, .. } => capabilities.contains(cap),
        }
    }

    /// Guests get 401 `auth.required`; users missing the capability 403.
    pub fn require(&self, cap: Capability) -> Result<(), AppError> {
        match self {
            Self::Guest { .. } => Err(AppError {
                code: "auth.required",
                status: 401,
                fields: None,
                source: None,
                details: None,
            }),
            Self::User { .. } if self.can(cap) => Ok(()),
            Self::User { .. } => Err(AppError::forbidden("auth.forbidden")),
        }
    }
}

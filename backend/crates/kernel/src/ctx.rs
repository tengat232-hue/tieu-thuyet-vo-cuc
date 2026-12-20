//! Per-request context carried through every use case.

use crate::{Actor, Timestamp};

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct RequestId(pub String);

#[derive(Clone, Debug)]
pub struct Ctx {
    pub actor: Actor,
    pub request_id: RequestId,
    pub now: Timestamp,
}

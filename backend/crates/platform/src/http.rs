//! Request-level types shared by `server` and the modules (M0-31 contract, issue #96).

use std::net::IpAddr;

/// The real client IP, a request extension set by the `server` middleware (M0-06).
///
/// It trusts `X-Real-IP` only from `VOCUC_TRUSTED_PROXY`. It lives in `platform`
/// so module crates, which may not depend on `server`, can read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientIp(pub IpAddr);

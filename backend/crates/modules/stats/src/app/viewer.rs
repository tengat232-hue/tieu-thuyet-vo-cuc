//! The key that stands for one reader when reads are deduplicated (ADR-011).

use std::net::{IpAddr, Ipv6Addr};

use kernel::Actor;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::api::ViewerKey;

/// The network of `ip` in canonical text: /24 for IPv4, /48 for IPv6. An IPv4-mapped
/// IPv6 address counts as IPv4.
fn network(ip: IpAddr) -> String {
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            format!("{a}.{b}.{c}.0/24")
        }
        IpAddr::V6(v6) => {
            let [a, b, c, ..] = v6.segments();
            format!("{}/48", Ipv6Addr::new(a, b, c, 0, 0, 0, 0, 0))
        }
    }
}

/// The first 16 bytes of a SHA-256. A guest is a device in a network, a logged-in reader
/// is the account. The unit separator keeps different field splits apart.
#[must_use]
pub fn viewer_key(actor: &Actor, ip: IpAddr) -> ViewerKey {
    let identity = match actor {
        Actor::Guest { device } => {
            let device = device.map_or_else(String::new, |d| Uuid::from_bytes(d.0).to_string());
            format!("guest\u{1f}{device}\u{1f}{}", network(ip))
        }
        Actor::User { id, .. } => format!("user\u{1f}{id}"),
    };
    let mut key = [0; 16];
    key.copy_from_slice(&Sha256::digest(identity)[..16]);
    ViewerKey(key)
}

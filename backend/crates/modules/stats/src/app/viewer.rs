//! Viewer key hashing (ADR-011, M0-31).

use std::net::{IpAddr, Ipv6Addr};

use kernel::Actor;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::api::ViewerKey;

fn ip_prefix(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            format!("{a}.{b}.{c}.0/24")
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                let [a, b, c, _] = v4.octets();
                format!("{a}.{b}.{c}.0/24")
            } else {
                let s = v6.segments();
                let masked = Ipv6Addr::new(s[0], s[1], s[2], 0, 0, 0, 0, 0);
                format!("{masked}/48")
            }
        }
    }
}

#[must_use]
pub fn viewer_key(actor: &Actor, ip: IpAddr) -> ViewerKey {
    let mut hasher = Sha256::new();
    match actor {
        Actor::Guest { device } => {
            let dev = device
                .map(|d| Uuid::from_bytes(d.0).hyphenated().to_string())
                .unwrap_or_default();
            let prefix = ip_prefix(ip);
            hasher.update(b"guest\x1f");
            hasher.update(dev.as_bytes());
            hasher.update(b"\x1f");
            hasher.update(prefix.as_bytes());
        }
        Actor::User { id, .. } => {
            hasher.update(b"user\x1f");
            hasher.update(id.to_string().as_bytes());
        }
    }
    let digest = hasher.finalize();
    let mut out = [0u8; 16];
    out.copy_from_slice(&digest[..16]);
    ViewerKey(out)
}

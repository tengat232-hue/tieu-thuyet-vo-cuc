//! One folder per part (CN-01). Routes are declared here; ID-03 builds them.

use std::net::{IpAddr, Ipv6Addr};

pub mod admin_config;
pub mod announcement;
pub mod audit_list;

/// The network of a caller, as the audit log keeps it.
pub(crate) fn prefix(ip: IpAddr) -> String {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            format!("{a}.{b}.{c}.0/24")
        }
        IpAddr::V6(ip) => {
            let [a, b, c, ..] = ip.segments();
            format!("{}/48", Ipv6Addr::new(a, b, c, 0, 0, 0, 0, 0))
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn prefixes() {
        for (ip, network) in [
            ("203.0.113.7", "203.0.113.0/24"),
            ("::ffff:203.0.113.7", "203.0.113.0/24"),
            ("2001:db8:1:2::3", "2001:db8:1::/48"),
        ] {
            assert_eq!(super::prefix(ip.parse().unwrap()), network);
        }
    }
}

//! Addresses that a request on behalf of a stranger must not reach.

use std::net::{IpAddr, Ipv4Addr};

fn is_forbidden_v4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || v4.is_multicast()
        || o[0] == 0
        || (o[0] == 100 && (o[1] & 0xC0) == 64) // CGNAT 100.64/10
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // 192.0.0.0/24
        || (o[0] == 198 && (o[1] & 0xFE) == 18) // benchmarking 198.18/15
        || o[0] >= 240 // reserved 240/4
}

/// True for loopback, private, link-local, CGNAT, multicast, reserved and other
/// addresses that are not public, also when an IPv6 address holds one.
pub fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_v4(v4),
        IpAddr::V6(v6) => {
            if v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() {
                return true;
            }
            let seg = v6.segments();
            if (seg[0] & 0xFFC0) == 0xFE80 // link-local fe80::/10
                || (seg[0] & 0xFE00) == 0xFC00 // ULA fc00::/7
                || (seg[0] & 0xFFC0) == 0xFEC0 // site-local fec0::/10
                || (seg[0] == 0x2001 && seg[1] == 0x0DB8) // documentation
            {
                return true;
            }
            let embedded = |hi: u16, lo: u16| {
                Ipv4Addr::new((hi >> 8) as u8, hi as u8, (lo >> 8) as u8, lo as u8)
            };
            // IPv4-mapped ::ffff:a.b.c.d
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_forbidden_v4(v4);
            }
            // IPv4-compatible ::a.b.c.d
            if seg[..6].iter().all(|x| *x == 0) {
                return is_forbidden_v4(embedded(seg[6], seg[7]));
            }
            // NAT64 64:ff9b::/96
            if seg[0] == 0x64 && seg[1] == 0xFF9B && seg[2..6].iter().all(|x| *x == 0) {
                return is_forbidden_v4(embedded(seg[6], seg[7]));
            }
            // 6to4 2002:a.b.c.d::/48
            if seg[0] == 0x2002 {
                return is_forbidden_v4(embedded(seg[1], seg[2]));
            }
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The special-purpose registries of IANA (26 Dec 2026).
    #[test]
    fn only_public_addresses_pass() {
        for a in [
            "64:ff9b:1::7f00:1", "64:ff9b:1::a9fe:a9fe", "::ffff:0:7f00:1", "100::1", "100:0:0:1::1", "2001::1", "2001:2::1", "2001:10::1", "2001:db8::1", "3fff::1",
            "5f00::1", "fd00::1", "fe80::1", "fec0::1", "ff02::1", "::1", "::", "64:ff9b::a00:1", "2002:a00:1::1", "::ffff:10.0.0.1", "4000::1", "e000::1",
            "192.0.2.1", "198.51.100.1", "203.0.113.1", "192.88.99.1", "192.0.0.8", "127.0.0.1", "10.0.0.1", "169.254.169.254", "100.64.0.1", "198.18.0.1", "240.0.0.1",
        ] {
            assert!(is_forbidden_ip(a.parse().unwrap()), "{a}");
        }
        for a in ["8.8.8.8", "93.184.216.34", "2606:2800:220:1::1", "2a00:1450:4001::1", "2001:4860:4860::8888", "2001:67c::1", "64:ff9b::808:808", "2620:4f:8000::1"] {
            assert!(!is_forbidden_ip(a.parse().unwrap()), "{a}");
        }
    }
}

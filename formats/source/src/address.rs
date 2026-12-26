//! Addresses that a request on behalf of a stranger must not reach.

use std::net::{IpAddr, Ipv4Addr};

fn is_forbidden_v4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_broadcast()
        || v4.is_multicast()
        || v4.is_documentation()
        || o[0] == 0
        || (o[0] == 100 && (o[1] & 0xC0) == 64) // CGNAT 100.64/10
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // 192.0.0.0/24
        || (o[0] == 192 && o[1] == 88 && o[2] == 99) // old 6to4 relays
        || (o[0] == 198 && (o[1] & 0xFE) == 18) // benchmarking 198.18/15
        || o[0] >= 240 // reserved 240/4
}

/// True for every address that is not public (loopback, private, link-local,
/// CGNAT, documentation, reserved and so on), also when an IPv6 address holds
/// one. For IPv6 the rule names what is public: global unicast (`2000::/3`)
/// without the special blocks in it. Source: the special-purpose address
/// registries of IANA, read on 26 December 2026.
pub fn is_forbidden_ip(ip: IpAddr) -> bool {
    let v6 = match ip {
        IpAddr::V4(v4) => return is_forbidden_v4(v4),
        IpAddr::V6(v6) => v6,
    };
    let seg = v6.segments();
    let embedded = |hi: u16, lo: u16| Ipv4Addr::new((hi >> 8) as u8, hi as u8, (lo >> 8) as u8, lo as u8);
    // The addresses that only stand for an IPv4 one: ::ffff:a.b.c.d and the
    // well-known prefix of NAT64, 64:ff9b::a.b.c.d (a network without IPv4).
    let mapped = seg[..5] == [0; 5] && seg[5] == 0xFFFF;
    if mapped || seg[..6] == [0x64, 0xFF9B, 0, 0, 0, 0] {
        return is_forbidden_v4(embedded(seg[6], seg[7]));
    }
    if seg[0] == 0x2002 {
        return is_forbidden_v4(embedded(seg[1], seg[2])); // 6to4 2002:a.b.c.d::/48
    }
    (seg[0] & 0xE000) != 0x2000
        || (seg[0] == 0x2001 && seg[1] < 0x0200) // IETF protocols 2001::/23: Teredo, benchmarking, ORCHID
        || (seg[0] == 0x2001 && seg[1] == 0x0DB8) // documentation
        || (seg[0] == 0x3FFF && seg[1] < 0x1000) // documentation 3fff::/20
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

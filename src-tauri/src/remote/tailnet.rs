//! The Mac's own address on its Tailscale network, read from the network interfaces so the
//! Tailscale CLI doesn't have to be installed.

use std::ffi::CStr;
use std::net::Ipv4Addr;

/// Tailscale hands out addresses from the carrier-grade NAT range, 100.64.0.0/10.
fn in_tailnet_range(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 100 && (64..128).contains(&b)
}

/// Tailscale's interface is a tunnel: `utun*` on macOS, `tailscale*` on Linux. A carrier or
/// hotspot can put Wi-Fi in the same range, and that must never be listened on.
fn is_tunnel(name: &str) -> bool {
    name.starts_with("utun") || name.starts_with("tailscale")
}

fn pick(interfaces: impl IntoIterator<Item = (String, Ipv4Addr)>) -> Option<Ipv4Addr> {
    interfaces
        .into_iter()
        .find(|(name, ip)| is_tunnel(name) && in_tailnet_range(*ip))
        .map(|(_, ip)| ip)
}

/// Every interface that is up, with its IPv4 address.
fn interfaces() -> Vec<(String, Ipv4Addr)> {
    let mut found = Vec::new();
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: `getifaddrs` fills `list` with a linked list it owns until `freeifaddrs`; each
    // node's pointers are valid until then, and are only read while it is alive.
    unsafe {
        if libc::getifaddrs(&mut list) != 0 {
            return found;
        }
        let mut node = list;
        while !node.is_null() {
            let entry = &*node;
            node = entry.ifa_next;
            if entry.ifa_addr.is_null()
                || entry.ifa_name.is_null()
                || entry.ifa_flags & libc::IFF_UP as libc::c_uint == 0
                || i32::from((*entry.ifa_addr).sa_family) != libc::AF_INET
            {
                continue;
            }
            let address = &*(entry.ifa_addr as *const libc::sockaddr_in);
            let ip = Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr));
            let name = CStr::from_ptr(entry.ifa_name)
                .to_string_lossy()
                .into_owned();
            found.push((name, ip));
        }
        libc::freeifaddrs(list);
    }
    found
}

/// `None` while Tailscale isn't connected.
pub fn address() -> Option<Ipv4Addr> {
    pick(interfaces())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn interface(name: &str, ip: [u8; 4]) -> (String, Ipv4Addr) {
        (name.to_string(), Ipv4Addr::from(ip))
    }

    #[test]
    fn finds_the_tailscale_tunnel_among_the_others() {
        let found = pick([
            interface("lo0", [127, 0, 0, 1]),
            interface("en0", [192, 168, 1, 20]),
            interface("utun4", [10, 8, 0, 3]),
            interface("utun9", [100, 65, 216, 98]),
        ]);
        assert_eq!(found, Some(Ipv4Addr::new(100, 65, 216, 98)));
    }

    /// A phone hotspot or carrier can hand Wi-Fi an address in the same range; listening there
    /// would put the runner on a network that isn't the user's.
    #[test]
    fn an_address_in_the_range_on_wifi_is_not_tailscale() {
        assert_eq!(pick([interface("en0", [100, 72, 1, 9])]), None);
    }

    #[test]
    fn the_range_stops_at_its_edges() {
        assert!(in_tailnet_range(Ipv4Addr::new(100, 64, 0, 1)));
        assert!(in_tailnet_range(Ipv4Addr::new(100, 127, 255, 254)));
        assert!(!in_tailnet_range(Ipv4Addr::new(100, 63, 0, 1)));
        assert!(!in_tailnet_range(Ipv4Addr::new(100, 128, 0, 1)));
    }

    #[test]
    fn reading_the_real_interfaces_finds_loopback() {
        assert!(
            interfaces()
                .iter()
                .any(|(_, ip)| *ip == Ipv4Addr::LOCALHOST)
        );
    }
}

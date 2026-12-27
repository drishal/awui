//! This machine's LAN-facing names, for `HOST=0.0.0.0` mode (`src/server/network.ts`):
//! non-internal interface addresses plus the hostname, re-sampled every 30 s so a
//! DHCP or Wi-Fi change is picked up without a restart.
use std::net::IpAddr;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const TTL: Duration = Duration::from_secs(30);

/// A TCP peer that is this machine: `::1`, any `127.x`, or a v4-mapped loopback.
pub fn is_loopback_address(address: Option<&std::net::SocketAddr>) -> bool {
    match address.map(|a| a.ip()) {
        Some(IpAddr::V4(v4)) => v4.is_loopback(),
        Some(IpAddr::V6(v6)) => {
            v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
        None => false,
    }
}

/// The addresses and names this machine answers to on the LAN.
pub fn sample_lan_hosts() -> (Vec<String>, Vec<String>) {
    let mut hosts = Vec::new();
    let mut ipv4 = Vec::new();
    #[cfg(unix)]
    let list = unix::interface_addresses().unwrap_or_default();
    #[cfg(windows)]
    let list: Vec<(String, bool)> = if_addrs::get_if_addrs().unwrap_or_default().into_iter().filter(|face| !face.is_loopback()).map(|face| (face.ip().to_string(), face.ip().is_ipv4())).collect();
    for (ip, is_v4) in list {
        if is_v4 {
            hosts.push(ip.clone());
            ipv4.push(ip);
        } else {
            hosts.push(format!("[{}]", ip.to_ascii_lowercase()));
        }
    }
    if let Some(name) = hostname() {
        let name = name.to_ascii_lowercase();
        hosts.push(name.clone());
        hosts.push(format!("{name}.local"));
    }
    (hosts, ipv4)
}

fn hostname() -> Option<String> {
    #[cfg(unix)]
    {
        let mut buf = [0i8; 256];
        // SAFETY: gethostname writes at most the buffer's length, and the buffer outlives the call.
        let rc = unsafe { libc::gethostname(buf.as_mut_ptr(), buf.len()) };
        if rc != 0 {
            return None;
        }
        let bytes: Vec<u8> = buf
            .iter()
            .take_while(|c| **c != 0)
            .map(|c| *c as u8)
            .collect();
        String::from_utf8(bytes).ok().filter(|s| !s.is_empty())
    }
    #[cfg(not(unix))]
    {
        std::env::var("COMPUTERNAME").ok().filter(|s| !s.is_empty())
    }
}

#[cfg(unix)]
mod unix {
    use std::ffi::CStr;

    /// Non-internal interface addresses as (text, is_v4), from `getifaddrs`.
    pub fn interface_addresses() -> Option<Vec<(String, bool)>> {
        let mut out = Vec::new();
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        // SAFETY: getifaddrs fills the pointer to a list this call owns; freeifaddrs releases it below.
        if unsafe { libc::getifaddrs(&mut list) } != 0 {
            return None;
        }
        let mut cursor = list;
        while !cursor.is_null() {
            // SAFETY: cursor walks the list getifaddrs built, and each node stays valid until freeifaddrs.
            let node = unsafe { &*cursor };
            cursor = node.ifa_next;
            if node.ifa_addr.is_null() {
                continue;
            }
            // SAFETY: ifa_addr points at a sockaddr whose family decides how much may be read.
            let family = unsafe { (*node.ifa_addr).sa_family } as i32;
            if family != libc::AF_INET && family != libc::AF_INET6 {
                continue;
            }
            if node.ifa_flags & libc::IFF_UP as u32 == 0
                || node.ifa_flags & libc::IFF_LOOPBACK as u32 != 0
            {
                continue;
            }
            if family == libc::AF_INET {
                // SAFETY: the family said AF_INET, so the cast to sockaddr_in is the layout getifaddrs wrote.
                let addr = unsafe { &*(node.ifa_addr as *const libc::sockaddr_in) };
                let octets = addr.sin_addr.s_addr.to_ne_bytes();
                out.push((
                    format!("{}.{}.{}.{}", octets[0], octets[1], octets[2], octets[3]),
                    true,
                ));
            } else {
                // SAFETY: the family said AF_INET6, so the cast to sockaddr_in6 is right.
                let addr = unsafe { &*(node.ifa_addr as *const libc::sockaddr_in6) };
                // SAFETY: ifa_name is a NUL-terminated string owned by the list.
                let name = unsafe { CStr::from_ptr(node.ifa_name) };
                if name.to_bytes() == b"lo" {
                    continue;
                }
                out.push((
                    std::net::Ipv6Addr::from(addr.sin6_addr.s6_addr).to_string(),
                    false,
                ));
            }
        }
        // SAFETY: list came from getifaddrs and is not used after this call.
        unsafe { libc::freeifaddrs(list) };
        Some(out)
    }
}

/// The LAN names, sampled at most every 30 s (a request never waits on the interfaces).
pub fn cached_lan_hosts() -> Vec<String> {
    static CACHE: OnceLock<Mutex<(Instant, Vec<String>)>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new((Instant::now() - TTL, Vec::new())));
    let mut held = match cache.lock() {
        Ok(held) => held,
        Err(poisoned) => poisoned.into_inner(),
    };
    if held.0.elapsed() > TTL {
        let (hosts, _) = sample_lan_hosts();
        *held = (Instant::now(), hosts);
    }
    held.1.clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddr;

    #[test]
    fn only_loopback_peers_are_local() {
        assert!(is_loopback_address(Some(
            &"127.0.0.1:5".parse::<SocketAddr>().unwrap()
        )));
        assert!(is_loopback_address(Some(
            &"[::1]:5".parse::<SocketAddr>().unwrap()
        )));
        assert!(is_loopback_address(Some(
            &"[::ffff:127.0.0.1]:5".parse::<SocketAddr>().unwrap()
        )));
        assert!(!is_loopback_address(Some(
            &"192.168.1.9:5".parse::<SocketAddr>().unwrap()
        )));
        assert!(!is_loopback_address(None));
    }
}

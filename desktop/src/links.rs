// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

//! The PC's network links, so the phone can be found on any of them: Wi-Fi, a cable to the same
//! router, the phone's own hotspot, or a USB cable with USB tethering on. A tethered phone is a
//! small network of its own that Windows and Linux both support without extra drivers.

use std::net::Ipv4Addr;

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    net: u32,
    mask: u32,
    /// The router on this link. On a hotspot or USB tethering, that's the phone.
    pub gateway: Option<Ipv4Addr>,
    /// The adapter is a USB network device, such as a tethered phone.
    pub usb: bool,
}

impl Link {
    pub fn broadcast(&self) -> Ipv4Addr {
        Ipv4Addr::from(self.net | !self.mask)
    }

    fn contains(&self, ip: Ipv4Addr) -> bool {
        u32::from(ip) & self.mask == self.net
    }

    /// Every other address to ask directly: only for a small USB network whose router we don't
    /// know (the PC was told not to use it for internet). Phones ignore broadcasts there.
    pub fn sweep(&self) -> impl Iterator<Item = Ipv4Addr> {
        let small = self.usb && self.gateway.is_none() && self.mask >= 0xffff_ff00;
        let last = if small { !self.mask } else { 0 };
        let net = self.net;
        (1..last).map(move |host| Ipv4Addr::from(net | host))
    }
}

/// Whether `ip` is a phone at the other end of a USB cable, rather than something further away
/// behind a USB network adapter.
pub fn is_usb(links: &[Link], ip: Ipv4Addr) -> bool {
    links.iter().any(|l| l.usb && l.contains(ip) && l.gateway.is_none_or(|g| g == ip))
}

/// How many USB networks are up.
pub fn usb_count() -> usize {
    links().iter().filter(|l| l.usb).count()
}

/// The USB interface that carries the internet while another could, from the routing table.
#[cfg(any(target_os = "linux", test))]
fn phone_route(table: &str, is_usb: impl Fn(&str) -> bool) -> Option<String> {
    let mut ways: Vec<(u32, &str)> = table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let c: Vec<&str> = line.split_whitespace().collect();
            (c.get(1) == Some(&"00000000") && c.get(7) == Some(&"00000000"))
                .then(|| Some((c.get(6)?.parse().ok()?, *c.first()?)))?
        })
        .collect();
    ways.sort();
    let (_, first) = *ways.first()?;
    (is_usb(first) && ways.iter().any(|&(_, name)| !is_usb(name))).then(|| first.to_string())
}

/// Asks NetworkManager not to use the phone for internet. Only for as long as it's plugged in,
/// and the phone stays reachable; needs no password for the person at the computer.
#[cfg(target_os = "linux")]
pub fn keep_internet_off_phone() -> bool {
    let table = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
    let Some(name) = phone_route(&table, usb_interface) else { return true };
    std::process::Command::new("nmcli")
        .args(["device", "modify", &name, "ipv4.never-default", "yes", "ipv6.never-default", "yes"])
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Windows needs an administrator to change this, so the app only explains how.
#[cfg(not(target_os = "linux"))]
pub fn keep_internet_off_phone() -> bool {
    false
}

#[cfg(target_os = "linux")]
fn usb_interface(name: &str) -> bool {
    std::fs::read_link(format!("/sys/class/net/{name}/device/driver"))
        .ok()
        .and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned()))
        .is_some_and(|d| ["rndis_host", "cdc_ncm", "cdc_ether", "cdc_eem"].contains(&d.as_str()))
}

#[cfg(target_os = "linux")]
pub fn links() -> Vec<Link> {
    let table = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
    parse_routes(&table, usb_interface)
}

/// Reads the kernel's routing table: interface, destination, gateway, flags, _, _, _, mask, with
/// addresses as little-endian hex.
#[cfg(any(target_os = "linux", test))]
fn parse_routes(table: &str, is_usb: impl Fn(&str) -> bool) -> Vec<Link> {
    let rows: Vec<(&str, u32, u32, u32)> = table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let c: Vec<&str> = line.split_whitespace().collect();
            let hex = |i: usize| u32::from_str_radix(c.get(i)?, 16).ok().map(u32::swap_bytes);
            Some((*c.first()?, hex(1)?, hex(2)?, hex(7)?))
        })
        .collect();
    rows.iter()
        // Directly connected networks, except link-local ones.
        .filter(|&&(_, dest, gw, mask)| dest != 0 && gw == 0 && mask != 0 && mask != !0 && dest >> 16 != 0xa9fe)
        .map(|&(name, net, _, mask)| Link {
            net,
            mask,
            gateway: rows
                .iter()
                .find(|&&(n, dest, gw, _)| n == name && dest == 0 && gw != 0)
                .map(|&(_, _, gw, _)| Ipv4Addr::from(gw)),
            usb: is_usb(name),
        })
        .collect()
}

#[cfg(windows)]
pub fn links() -> Vec<Link> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
        GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN, SOCKET_ADDRESS};

    fn ipv4(a: &SOCKET_ADDRESS) -> Option<Ipv4Addr> {
        if a.lpSockaddr.is_null() {
            return None;
        }
        // SAFETY: Windows filled this in; the family says which struct it is.
        unsafe {
            if (*a.lpSockaddr).sa_family != AF_INET {
                return None;
            }
            let v4 = &*(a.lpSockaddr as *const SOCKADDR_IN);
            Some(Ipv4Addr::from(v4.sin_addr.S_un.S_addr.to_ne_bytes()))
        }
    }

    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 16 * 1024u32;
    let mut found = Vec::new();
    for _ in 0..3 {
        let mut buf = vec![0u64; size as usize / 8 + 1]; // u64 for the struct's alignment
        let first = buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
        match unsafe { GetAdaptersAddresses(AF_INET as u32, flags, std::ptr::null(), first, &mut size) } {
            0 => {}
            111 => continue, // ERROR_BUFFER_OVERFLOW: `size` now says how much it needs.
            _ => return found,
        }
        let mut next = first as *const IP_ADAPTER_ADDRESSES_LH;
        // SAFETY: a linked list inside `buf`, which outlives this loop.
        while let Some(a) = unsafe { next.as_ref() } {
            next = a.Next;
            // Up, and not loopback.
            if a.OperStatus != 1 || a.IfType == 24 {
                continue;
            }
            let Some(uni) = (unsafe { a.FirstUnicastAddress.as_ref() }) else { continue };
            let Some(ip) = ipv4(&uni.Address) else { continue };
            let prefix = uni.OnLinkPrefixLength as u32;
            if !(1..=30).contains(&prefix) || ip.is_link_local() {
                continue;
            }
            let mask = !0u32 << (32 - prefix);
            let mut text = String::new();
            let mut p = a.Description as *const u16;
            unsafe {
                while !p.is_null() && *p != 0 {
                    text.extend(char::from_u32(*p as u32));
                    p = p.add(1);
                }
            }
            let text = text.to_lowercase();
            let gateway = unsafe { a.FirstGatewayAddress.as_ref() }.and_then(|g| ipv4(&g.Address));
            let usb = ["ndis", "usbncm", "usb ncm"].iter().any(|s| text.contains(s));
            found.push(Link {
                net: u32::from(ip) & mask,
                mask,
                // A tethered phone hands out the addresses, even if it isn't used for internet.
                gateway: gateway.or_else(|| usb.then(|| ipv4(&a.Dhcpv4Server)).flatten()),
                usb,
            });
        }
        break;
    }
    found
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn links() -> Vec<Link> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT\n";

    #[test]
    fn finds_wifi_and_a_tethered_phone() {
        let table = format!("{HEAD}\
            wlan0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n\
            usb0\t00000000\t2A9AA8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0\n\
            wlan0\t0001A8C0\t00000000\t0001\t0\t0\t600\t00FFFFFF\t0\t0\t0\n\
            usb0\t009AA8C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0\n");
        let l = parse_routes(&table, |n| n == "usb0");
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].broadcast(), Ipv4Addr::new(192, 168, 1, 255));
        assert_eq!(l[1].gateway, Some(Ipv4Addr::new(192, 168, 154, 42)));
        assert!(is_usb(&l, Ipv4Addr::new(192, 168, 154, 42)));
        assert!(!is_usb(&l, Ipv4Addr::new(192, 168, 154, 7)), "not the phone itself");
        assert!(!is_usb(&l, Ipv4Addr::new(192, 168, 1, 20)));
        assert_eq!(l[1].sweep().count(), 0, "the gateway is known, so no need to ask everyone");
    }

    #[test]
    fn notices_internet_going_through_the_phone() {
        let usb = "usb0\t00000000\t2A9AA8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0\n";
        let wifi = |metric: u32| format!("wlan0\t00000000\t0101A8C0\t0003\t0\t0\t{metric}\t00000000\t0\t0\t0\n");
        let is_usb = |n: &str| n == "usb0";
        assert_eq!(phone_route(&format!("{HEAD}{}{usb}", wifi(600)), is_usb).as_deref(), Some("usb0"));
        assert_eq!(phone_route(&format!("{HEAD}{}{usb}", wifi(50)), is_usb), None, "Wi-Fi comes first");
        assert_eq!(phone_route(&format!("{HEAD}{usb}"), is_usb), None, "the phone is the only way out");
        assert_eq!(phone_route(HEAD, is_usb), None);
    }

    #[test]
    fn asks_everyone_on_a_usb_network_without_a_gateway() {
        let table = format!("{HEAD}usb0\t009AA8C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0\n");
        let l = parse_routes(&table, |_| true);
        assert_eq!(l[0].sweep().count(), 254);
        assert!(l[0].sweep().any(|ip| ip == Ipv4Addr::new(192, 168, 154, 42)));
        assert!(is_usb(&l, Ipv4Addr::new(192, 168, 154, 42)));
        let wifi = parse_routes(&table, |_| false);
        assert_eq!(wifi[0].sweep().count(), 0, "never sweep an ordinary network");
    }
}

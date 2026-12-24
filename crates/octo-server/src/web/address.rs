//! Which addresses the phone view listens on and shows.

use std::net::{IpAddr, Ipv4Addr, UdpSocket};

use super::WebBind;

/// The addresses to listen on and to show: `(listen, url host, alternative
/// host, warning)`.
type Addresses = (IpAddr, IpAddr, Option<IpAddr>, Option<String>);

pub(super) fn addresses(
    bind: &WebBind,
    tailscale: Option<IpAddr>,
    lan: Option<IpAddr>,
) -> Result<Addresses, String> {
    match bind {
        WebBind::Tailscale => {
            let ip = tailscale.ok_or("no Tailscale address found; is tailscale up?")?;
            Ok((ip, ip, None, None))
        }
        WebBind::Ip(ip) if !ip.is_unspecified() => Ok((*ip, *ip, None, None)),
        WebBind::Ip(any) => match (tailscale, lan) {
            (Some(t), lan) => Ok((*any, t, lan.filter(|l| *l != t), None)),
            (None, Some(l)) => Ok((*any, l, None, None)),
            (None, None) => Ok((
                *any,
                *any,
                None,
                Some("no LAN address found; use this computer's own".to_owned()),
            )),
        },
    }
}

/// Refuses replies on a bind the local network can reach, unless allowed.
pub(super) fn reply_bind(bind: &WebBind, reply: bool, allow_lan_reply: bool) -> Result<(), String> {
    let safe = match bind {
        WebBind::Tailscale => true,
        WebBind::Ip(ip) => ip.is_loopback(),
    };
    if !reply || allow_lan_reply || safe {
        return Ok(());
    }
    let shown = match bind {
        WebBind::Ip(ip) => ip.to_string(),
        WebBind::Tailscale => "tailscale".to_owned(),
    };
    Err(format!(
        "replies need bind = \"tailscale\" or a loopback address; set allow_lan_reply = true to allow {shown}"
    ))
}

/// The address other machines on the network reach this one at. Connecting a
/// UDP socket only picks a route: nothing is sent.
pub(super) fn lan_ip() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified()).then_some(ip)
}

/// The first address in 100.64.0.0/10 (Tailscale's range), preferring
/// interfaces named `tailscale*` (Linux) or `utun*` (macOS).
///
/// With `strict`, only those interfaces count. The range is also used by
/// carrier-grade NAT, so another interface may hold an address that other
/// customers of the provider can reach.
pub(super) fn pick_tailscale<'a>(
    addrs: impl IntoIterator<Item = (&'a str, Ipv4Addr)>,
    strict: bool,
) -> Option<Ipv4Addr> {
    let mut fallback = None;
    for (name, ip) in addrs {
        let o = ip.octets();
        if o[0] != 100 || !(64..128).contains(&o[1]) {
            continue;
        }
        if name.starts_with("tailscale") || name.starts_with("utun") {
            return Some(ip);
        }
        if !strict {
            fallback.get_or_insert(ip);
        }
    }
    fallback
}

/// This machine's Tailscale address, if it has one.
pub(super) fn tailscale_ip(strict: bool) -> Option<IpAddr> {
    let addrs = nix::ifaddrs::getifaddrs().ok()?;
    let found: Vec<(String, Ipv4Addr)> = addrs
        .filter_map(|a| {
            let ip = a.address?.as_sockaddr_in()?.ip();
            Some((a.interface_name, ip))
        })
        .collect();
    pick_tailscale(found.iter().map(|(n, ip)| (n.as_str(), *ip)), strict).map(IpAddr::V4)
}

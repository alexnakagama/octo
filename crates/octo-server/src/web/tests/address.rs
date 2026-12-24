use super::*;
use crate::web::address::pick_tailscale;

#[test]
fn reply_bind_allows_only_safe_binds() {
    let ip = |s: &str| WebBind::Ip(s.parse().unwrap());
    for lan in ["0.0.0.0", "192.168.1.5", "100.64.0.1"] {
        let err = reply_bind(&ip(lan), true, false).unwrap_err();
        assert!(
            err.contains("allow_lan_reply") && err.contains(lan),
            "{err}"
        );
    }
    assert!(reply_bind(&WebBind::Tailscale, true, false).is_ok());
    assert!(reply_bind(&ip("127.0.0.1"), true, false).is_ok());
    assert!(reply_bind(&ip("::1"), true, false).is_ok());
    assert!(reply_bind(&ip("0.0.0.0"), false, false).is_ok());
    assert!(reply_bind(&ip("0.0.0.0"), true, true).is_ok());
}

#[test]
fn addresses_for_the_unspecified_bind() {
    let any = WebBind::Ip(Ipv4Addr::UNSPECIFIED.into());
    let ip = |s: &str| s.parse::<IpAddr>().unwrap();
    let (listen, host, alt, warn) =
        addresses(&any, Some(ip("100.64.0.1")), Some(ip("192.168.1.5"))).unwrap();
    assert_eq!(listen, ip("0.0.0.0"));
    assert_eq!(
        (host, alt, warn),
        (ip("100.64.0.1"), Some(ip("192.168.1.5")), None)
    );
    let (_, host, alt, _) = addresses(&any, None, Some(ip("192.168.1.5"))).unwrap();
    assert_eq!((host, alt), (ip("192.168.1.5"), None));
    let (_, host, alt, warn) = addresses(&any, None, None).unwrap();
    assert_eq!((host, alt), (ip("0.0.0.0"), None));
    assert!(warn.is_some());
}

#[test]
fn addresses_drop_an_alternative_equal_to_tailscale() {
    let any = WebBind::Ip(Ipv4Addr::UNSPECIFIED.into());
    let t = "100.64.0.1".parse::<IpAddr>().unwrap();
    let (_, host, alt, _) = addresses(&any, Some(t), Some(t)).unwrap();
    assert_eq!((host, alt), (t, None));
}

#[test]
fn addresses_for_an_explicit_ip_and_tailscale_bind() {
    let ip = |s: &str| s.parse::<IpAddr>().unwrap();
    let lo = WebBind::Ip(ip("127.0.0.1"));
    let got = addresses(&lo, Some(ip("100.64.0.1")), Some(ip("192.168.1.5"))).unwrap();
    assert_eq!(got, (ip("127.0.0.1"), ip("127.0.0.1"), None, None));
    let got = addresses(
        &WebBind::Tailscale,
        Some(ip("100.64.0.1")),
        Some(ip("192.168.1.5")),
    );
    assert_eq!(got, Ok((ip("100.64.0.1"), ip("100.64.0.1"), None, None)));
    let err = addresses(&WebBind::Tailscale, None, Some(ip("192.168.1.5"))).unwrap_err();
    assert_eq!(err, "no Tailscale address found; is tailscale up?");
}

#[test]
fn pick_tailscale_prefers_the_tailscale_interface() {
    let ip = |a, b| Ipv4Addr::new(100, a, 0, b);
    let got = pick_tailscale([("eth0", ip(70, 1)), ("tailscale0", ip(80, 2))], false);
    assert_eq!(got, Some(ip(80, 2)));
    let got = pick_tailscale([("eth0", ip(70, 1))], false);
    assert_eq!(got, Some(ip(70, 1)));
    // A strict pick never takes an address from another interface.
    assert_eq!(pick_tailscale([("eth0", ip(70, 1))], true), None);
    let got = pick_tailscale([("eth0", ip(70, 1)), ("utun3", ip(80, 2))], true);
    assert_eq!(got, Some(ip(80, 2)));
}

#[test]
fn pick_tailscale_ignores_other_ranges() {
    let got = pick_tailscale(
        [
            ("tailscale0", Ipv4Addr::new(100, 128, 0, 1)),
            ("eth0", Ipv4Addr::new(192, 168, 1, 5)),
        ],
        false,
    );
    assert_eq!(got, None);
    assert_eq!(pick_tailscale([], false), None);
}

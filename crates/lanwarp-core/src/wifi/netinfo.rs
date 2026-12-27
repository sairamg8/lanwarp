use std::net::{IpAddr, Ipv4Addr};

use anyhow::Result;
use qrcode::render::{svg, unicode};
use qrcode::QrCode;
use rand::rngs::OsRng;
use rand::RngCore;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanInterface {
    pub name: String,
    pub ip: Ipv4Addr,
    pub priority: u8,
}

/// Generates a 128-bit cryptographic capability token for QR / URL authorization.
pub fn generate_token() -> String {
    let mut bytes = [0u8; 16];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

/// Enumerates active non-loopback IPv4 interfaces, ranking Wi-Fi, mobile hotspot,
/// and wired LAN interfaces first so the primary QR URL works immediately offline.
pub fn detect_lan_ips() -> Vec<LanInterface> {
    let mut list = Vec::new();
    if let Ok(addrs) = if_addrs::get_if_addrs() {
        for iface in addrs {
            if iface.is_loopback() {
                continue;
            }
            let IpAddr::V4(v4) = iface.ip() else {
                continue;
            };
            if v4.is_loopback() || v4.is_unspecified() || v4.is_link_local() {
                continue;
            }
            let lower = iface.name.to_lowercase();
            if lower.starts_with("docker")
                || lower.starts_with("br-")
                || lower.starts_with("veth")
                || lower.starts_with("virbr")
            {
                continue;
            }

            let priority = score_interface(&lower, v4);
            list.push(LanInterface {
                name: iface.name,
                ip: v4,
                priority,
            });
        }
    }

    list.sort_by(|a, b| {
        a.priority
            .cmp(&b.priority)
            .then_with(|| a.name.cmp(&b.name))
    });
    list.dedup_by(|a, b| a.ip == b.ip);
    if list.is_empty() {
        if let Some(ip) = fallback_udp_local_ipv4() {
            list.push(LanInterface {
                name: "wlan0".to_string(),
                ip,
                priority: 0,
            });
        }
    }
    list
}

/// Pure-Rust route-table probe used when SELinux blocks `getifaddrs` on Android 11+.
pub(crate) fn fallback_udp_local_ipv4() -> Option<Ipv4Addr> {
    for target in ["192.0.2.1:80", "10.255.255.255:80"] {
        let Ok(sock) = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else {
            continue;
        };
        if sock.connect(target).is_err() {
            continue;
        }
        if let Ok(addr) = sock.local_addr() {
            if let IpAddr::V4(ip) = addr.ip() {
                if !ip.is_loopback() && !ip.is_unspecified() && !ip.is_link_local() {
                    return Some(ip);
                }
            }
        }
    }
    None
}

fn score_interface(name: &str, ip: Ipv4Addr) -> u8 {
    let is_wifi = name.starts_with("wl")
        || name.starts_with("wifi")
        || name.starts_with("ap")
        || name.starts_with("uap")
        || name.contains("wlan");
    let is_eth = name.starts_with("en") || name.starts_with("eth");
    let is_private = ip.is_private();

    match (is_wifi, is_eth, is_private) {
        (true, _, true) => 0,
        (_, true, true) => 1,
        (_, _, true) => 2,
        _ => 3,
    }
}

/// Renders a compact half-block Unicode QR code suitable for dark and light terminals.
pub fn render_terminal_qr(url: &str) -> Result<String> {
    let code = QrCode::new(url.as_bytes())?;
    let rendered = code
        .render::<unicode::Dense1x2>()
        .dark_color(unicode::Dense1x2::Light)
        .light_color(unicode::Dense1x2::Dark)
        .quiet_zone(true)
        .build();
    Ok(rendered)
}

/// Renders a crisp inline SVG QR code suitable for desktop and mobile UIs.
pub fn render_svg_qr(url: &str) -> Result<String> {
    let code = QrCode::new(url.as_bytes())?;
    let rendered = code
        .render::<svg::Color>()
        .min_dimensions(220, 220)
        .dark_color(svg::Color("#0b0f17"))
        .light_color(svg::Color("#ffffff"))
        .quiet_zone(true)
        .build();
    let inline = rendered
        .find("<svg")
        .map(|idx| rendered[idx..].to_string())
        .unwrap_or(rendered);
    Ok(inline)
}

/// Constant-time token comparison to prevent timing side-channels on LAN/Wi-Fi.
pub fn token_matches(expected: &str, provided: &str) -> bool {
    if expected.len() != provided.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in expected.bytes().zip(provided.bytes()) {
        diff |= a ^ b;
    }
    diff == 0
}

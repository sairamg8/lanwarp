use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, ToSocketAddrs, UdpSocket};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::RngCore;
use serde::{Deserialize, Serialize};

const TICKET_PREFIX: &str = "lw1:";
const STUN_MAGIC_COOKIE: u32 = 0x2112_A442;
const STUN_SERVERS: &[&str] = &["stun.cloudflare.com:3478", "stun.l.google.com:19302"];

/// Signed, self-contained peer connection ticket combining local Wi-Fi/LAN endpoints,
/// optional STUN public UDP endpoint, pinned TLS 1.3 certificate hash, and capability token.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PeerTicket {
    pub v: u8,
    pub addrs: Vec<SocketAddr>,
    pub cert_fp: String,
    pub token: String,
    pub root_name: String,
    pub total_bytes: u64,
}

impl PeerTicket {
    pub fn encode(&self) -> Result<String> {
        let json = serde_json::to_vec(self)?;
        Ok(format!("{TICKET_PREFIX}{}", URL_SAFE_NO_PAD.encode(json)))
    }

    pub fn decode(raw: &str) -> Result<Self> {
        let body = raw
            .trim()
            .strip_prefix(TICKET_PREFIX)
            .ok_or_else(|| anyhow::anyhow!("invalid ticket prefix (expected '{TICKET_PREFIX}')"))?;
        let bytes = URL_SAFE_NO_PAD
            .decode(body)
            .context("invalid base64url in ticket")?;
        let ticket: Self = serde_json::from_slice(&bytes).context("corrupt ticket payload")?;
        if ticket.v != 1 || ticket.addrs.is_empty() || ticket.cert_fp.len() != 64 {
            bail!("unsupported or malformed ticket fields");
        }
        Ok(ticket)
    }
}

/// Probes RFC 5389 STUN on `sock` before handing it to QUIC so the external NAT port mapping
/// matches the listening QUIC socket. Gracefully returns `None` when offline.
pub fn discover_stun_reflexive_addr(sock: &UdpSocket, timeout: Duration) -> Option<SocketAddr> {
    let prev_timeout = sock.read_timeout().ok().flatten();
    let _ = sock.set_read_timeout(Some(timeout));

    let mut tx_id = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut tx_id);

    // 20-byte RFC 5389 Binding Request header
    let mut req = [0u8; 20];
    req[0..2].copy_from_slice(&0x0001u16.to_be_bytes());
    req[2..4].copy_from_slice(&0u16.to_be_bytes());
    req[4..8].copy_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
    req[8..20].copy_from_slice(&tx_id);

    let mut found = None;
    let mut resp = [0u8; 512];

    for server in STUN_SERVERS {
        let Ok(mut resolved) = server.to_socket_addrs() else {
            continue;
        };
        let Some(target) = resolved.find(|a| a.is_ipv4()) else {
            continue;
        };
        if sock.send_to(&req, target).is_err() {
            continue;
        }
        if let Ok((n, _)) = sock.recv_from(&mut resp) {
            if let Some(addr) = parse_stun_binding_response(&resp[..n], &tx_id) {
                found = Some(addr);
                break;
            }
        }
    }

    let _ = sock.set_read_timeout(prev_timeout);
    found
}

fn parse_stun_binding_response(pkt: &[u8], expected_tx: &[u8; 12]) -> Option<SocketAddr> {
    if pkt.len() < 20 {
        return None;
    }
    let msg_type = u16::from_be_bytes([pkt[0], pkt[1]]);
    let msg_len = u16::from_be_bytes([pkt[2], pkt[3]]) as usize;
    let cookie = u32::from_be_bytes([pkt[4], pkt[5], pkt[6], pkt[7]]);
    if msg_type != 0x0101 || cookie != STUN_MAGIC_COOKIE || &pkt[8..20] != expected_tx {
        return None;
    }
    let end = (20 + msg_len).min(pkt.len());
    let mut pos = 20;
    while pos + 4 <= end {
        let attr_type = u16::from_be_bytes([pkt[pos], pkt[pos + 1]]);
        let attr_len = u16::from_be_bytes([pkt[pos + 2], pkt[pos + 3]]) as usize;
        pos += 4;
        if pos + attr_len > end {
            break;
        }
        // 0x0020 = XOR-MAPPED-ADDRESS (IPv4 family = 0x01)
        if attr_type == 0x0020 && attr_len >= 8 && pkt[pos + 1] == 0x01 {
            let xport = u16::from_be_bytes([pkt[pos + 2], pkt[pos + 3]]);
            let port = xport ^ ((STUN_MAGIC_COOKIE >> 16) as u16);
            let xip = u32::from_be_bytes([pkt[pos + 4], pkt[pos + 5], pkt[pos + 6], pkt[pos + 7]]);
            let ip = Ipv4Addr::from(xip ^ STUN_MAGIC_COOKIE);
            return Some(SocketAddr::V4(SocketAddrV4::new(ip, port)));
        }
        pos += (attr_len + 3) & !3;
    }
    None
}

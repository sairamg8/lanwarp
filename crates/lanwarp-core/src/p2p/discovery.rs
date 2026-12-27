use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use tokio::net::UdpSocket;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::p2p::ticket::PeerTicket;
use crate::wifi::netinfo::fallback_udp_local_ipv4;

pub const DISCOVERY_PORT: u16 = 42889;
const MULTICAST_GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 77, 88);
const PROBE_MAGIC: &[u8] = b"LANWARP_DISCOVER_V1";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerAnnouncement {
    pub root_name: String,
    pub total_bytes: u64,
    pub ticket: String,
    pub sender_addr: Option<SocketAddr>,
}

/// Returns `(interface_ip, directed_broadcast)` for active non-loopback IPv4 LAN/Wi-Fi adapters.
fn lan_ipv4_interfaces() -> Vec<(Ipv4Addr, Option<Ipv4Addr>)> {
    let mut out = Vec::new();
    if let Ok(addrs) = if_addrs::get_if_addrs() {
        for iface in addrs {
            if iface.is_loopback() {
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
            let if_addrs::IfAddr::V4(v4) = iface.addr else {
                continue;
            };
            let ip = v4.ip;
            if ip.is_loopback() || ip.is_unspecified() || ip.is_link_local() {
                continue;
            }
            let bcast = v4.broadcast.or_else(|| {
                let mask_bits = u32::from(v4.netmask);
                let ip_bits = u32::from(ip);
                Some(Ipv4Addr::from(ip_bits | !mask_bits))
            });
            let _ = IpAddr::V4(ip);
            out.push((ip, bcast));
        }
    }
    if out.is_empty() {
        if let Some(ip) = fallback_udp_local_ipv4() {
            let o = ip.octets();
            out.push((ip, Some(Ipv4Addr::new(o[0], o[1], o[2], 255))));
        }
    }
    out
}

/// Spawns a UDP LAN/Wi-Fi discovery responder on `port` (default `DISCOVERY_PORT`).
pub async fn spawn_lan_responder(
    port: u16,
    ticket: PeerTicket,
    mut shutdown: watch::Receiver<bool>,
) -> Result<(u16, JoinHandle<()>)> {
    let sock = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port)).await?;
    let bound_port = sock.local_addr()?.port();
    let _ = sock.set_broadcast(true);
    let _ = sock.join_multicast_v4(MULTICAST_GROUP, Ipv4Addr::UNSPECIFIED);
    for (ip, _) in lan_ipv4_interfaces() {
        let _ = sock.join_multicast_v4(MULTICAST_GROUP, ip);
    }

    let encoded_ticket = ticket.encode()?;
    let reply = serde_json::to_vec(&PeerAnnouncement {
        root_name: ticket.root_name,
        total_bytes: ticket.total_bytes,
        ticket: encoded_ticket,
        sender_addr: None,
    })?;

    let handle = tokio::spawn(async move {
        let mut buf = [0u8; 256];
        loop {
            tokio::select! {
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        break;
                    }
                }
                res = sock.recv_from(&mut buf) => {
                    if let Ok((n, peer)) = res {
                        if &buf[..n] == PROBE_MAGIC {
                            let _ = sock.send_to(&reply, peer).await;
                        }
                    }
                }
            }
        }
    });

    Ok((bound_port, handle))
}

/// Broadcasts discovery probes across multicast, global broadcast, per-subnet directed broadcasts,
/// and loopback so peers are discovered even when Android or routers drop limited broadcasts.
pub async fn discover_lan_peers(port: u16, timeout: Duration) -> Result<Vec<PeerAnnouncement>> {
    discover_lan_peers_with_targets(port, timeout, &[]).await
}

/// Same as [`discover_lan_peers`], additionally sending directed broadcasts to `extra_broadcasts`
/// (e.g. subnet broadcasts read from Android `ConnectivityManager`).
pub async fn discover_lan_peers_with_targets(
    port: u16,
    timeout: Duration,
    extra_broadcasts: &[Ipv4Addr],
) -> Result<Vec<PeerAnnouncement>> {
    let sock = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)).await?;
    let _ = sock.set_broadcast(true);

    let mut targets = vec![
        SocketAddrV4::new(MULTICAST_GROUP, port),
        SocketAddrV4::new(Ipv4Addr::BROADCAST, port),
        SocketAddrV4::new(Ipv4Addr::LOCALHOST, port),
    ];
    for ip in extra_broadcasts {
        if !ip.is_unspecified() && !ip.is_loopback() {
            let addr = SocketAddrV4::new(*ip, port);
            if !targets.contains(&addr) {
                targets.push(addr);
            }
        }
    }
    let ifaces = lan_ipv4_interfaces();
    let mut iface_socks = Vec::new();
    for (ip, bcast) in ifaces {
        if let Some(bc) = bcast {
            let addr = SocketAddrV4::new(bc, port);
            if !targets.contains(&addr) {
                targets.push(addr);
            }
        }
        if let Ok(s) = UdpSocket::bind(SocketAddrV4::new(ip, 0)).await {
            let _ = s.set_broadcast(true);
            let _ = s
                .send_to(PROBE_MAGIC, SocketAddrV4::new(MULTICAST_GROUP, port))
                .await;
            if let Some(bc) = bcast {
                let _ = s.send_to(PROBE_MAGIC, SocketAddrV4::new(bc, port)).await;
            }
            for extra in extra_broadcasts {
                if !extra.is_unspecified() && !extra.is_loopback() {
                    let _ = s
                        .send_to(PROBE_MAGIC, SocketAddrV4::new(*extra, port))
                        .await;
                }
            }
            iface_socks.push(s);
        }
    }
    for target in targets {
        let _ = sock.send_to(PROBE_MAGIC, target).await;
    }

    let deadline = Instant::now() + timeout;
    let mut seen_tickets = HashSet::new();
    let mut peers = Vec::new();
    let mut buf = [0u8; 4096];

    while Instant::now() < deadline {
        let rem = deadline.saturating_duration_since(Instant::now());
        let mut received = None;
        if let Ok(Ok(res)) = tokio::time::timeout(
            rem.min(Duration::from_millis(120)),
            sock.recv_from(&mut buf),
        )
        .await
        {
            received = Some(res);
        } else {
            for s in &iface_socks {
                if let Ok(Ok(res)) =
                    tokio::time::timeout(Duration::from_millis(25), s.recv_from(&mut buf)).await
                {
                    received = Some(res);
                    break;
                }
            }
        }
        if let Some((n, addr)) = received {
            if let Ok(mut ann) = serde_json::from_slice::<PeerAnnouncement>(&buf[..n]) {
                if seen_tickets.insert(ann.ticket.clone()) {
                    ann.sender_addr = Some(addr);
                    peers.push(ann);
                }
            }
        }
    }

    Ok(peers)
}

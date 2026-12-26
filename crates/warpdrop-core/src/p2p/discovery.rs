use std::collections::HashSet;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use tokio::net::UdpSocket;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::p2p::ticket::PeerTicket;

pub const DISCOVERY_PORT: u16 = 42889;
const MULTICAST_GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 77, 88);
const PROBE_MAGIC: &[u8] = b"WARPDROP_DISCOVER_V1";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerAnnouncement {
    pub root_name: String,
    pub total_bytes: u64,
    pub ticket: String,
    pub sender_addr: Option<SocketAddr>,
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

/// Broadcasts a discovery probe across Wi-Fi/LAN multicast, broadcast, and loopback,
/// returning all active WarpDrop senders found within `timeout`.
pub async fn discover_lan_peers(port: u16, timeout: Duration) -> Result<Vec<PeerAnnouncement>> {
    let sock = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)).await?;
    let _ = sock.set_broadcast(true);

    let targets = [
        SocketAddrV4::new(MULTICAST_GROUP, port),
        SocketAddrV4::new(Ipv4Addr::BROADCAST, port),
        SocketAddrV4::new(Ipv4Addr::LOCALHOST, port),
    ];
    for target in targets {
        let _ = sock.send_to(PROBE_MAGIC, target).await;
    }

    let deadline = Instant::now() + timeout;
    let mut seen_tickets = HashSet::new();
    let mut peers = Vec::new();
    let mut buf = [0u8; 4096];

    while Instant::now() < deadline {
        let rem = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(rem, sock.recv_from(&mut buf)).await {
            Ok(Ok((n, addr))) => {
                if let Ok(mut ann) = serde_json::from_slice::<PeerAnnouncement>(&buf[..n]) {
                    if seen_tickets.insert(ann.ticket.clone()) {
                        ann.sender_addr = Some(addr);
                        peers.push(ann);
                    }
                }
            }
            _ => break,
        }
    }

    Ok(peers)
}

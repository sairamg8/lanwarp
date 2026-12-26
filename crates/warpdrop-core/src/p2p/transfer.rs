use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket as StdUdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use quinn::{Connection, Endpoint, EndpointConfig, TokioRuntime};
use tokio::sync::Mutex;

use crate::core::{SourceReader, TransferManifest, TransferReceiver};
use crate::p2p::cert::{build_pinned_client_config, generate_quic_server_config};
use crate::p2p::protocol::{
    read_chunk_frame, read_json_frame, write_chunk_frame, write_json_frame, P2pRequest,
};
use crate::p2p::ticket::{discover_stun_reflexive_addr, PeerTicket};
use crate::wifi::netinfo::{detect_lan_ips, generate_token, token_matches};

#[derive(Debug, Clone, Copy)]
pub struct P2pProgress {
    pub completed_bytes: u64,
    pub total_bytes: u64,
    pub bytes_per_sec: f64,
}

pub struct P2pSender {
    endpoint: Endpoint,
    ticket: PeerTicket,
    reader: Arc<SourceReader>,
}

impl P2pSender {
    pub fn bind(
        bind_addr: SocketAddr,
        reader: Arc<SourceReader>,
        enable_stun: bool,
    ) -> Result<Self> {
        let std_sock = StdUdpSocket::bind(bind_addr)?;
        let local_port = std_sock.local_addr()?.port();

        let stun_addr = if enable_stun {
            discover_stun_reflexive_addr(&std_sock, Duration::from_millis(450))
        } else {
            None
        };
        std_sock.set_nonblocking(true)?;

        let id = generate_quic_server_config()?;
        let endpoint = Endpoint::new(
            EndpointConfig::default(),
            Some(id.server_config),
            std_sock,
            Arc::new(TokioRuntime),
        )?;

        let mut addrs: Vec<SocketAddr> = if bind_addr.ip().is_unspecified() {
            detect_lan_ips()
                .into_iter()
                .map(|iface| SocketAddr::new(IpAddr::V4(iface.ip), local_port))
                .collect()
        } else {
            vec![SocketAddr::new(bind_addr.ip(), local_port)]
        };
        if addrs.is_empty() {
            addrs.push(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), local_port));
        }
        if let Some(ext) = stun_addr {
            if !addrs.contains(&ext) {
                addrs.push(ext);
            }
        }

        let token = generate_token();
        let manifest = reader.manifest();
        let ticket = PeerTicket {
            v: 1,
            addrs,
            cert_fp: id.cert_fingerprint,
            token,
            root_name: manifest.root_name.clone(),
            total_bytes: manifest.total_bytes,
        };

        Ok(Self {
            endpoint,
            ticket,
            reader,
        })
    }

    pub fn ticket(&self) -> &PeerTicket {
        &self.ticket
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    /// Serves concurrent QUIC connections until the endpoint is closed.
    pub async fn run(&self) {
        while let Some(incoming) = self.endpoint.accept().await {
            let reader = self.reader.clone();
            let expected_token = self.ticket.token.clone();
            tokio::spawn(async move {
                if let Ok(conn) = incoming.await {
                    handle_connection(conn, reader, expected_token).await;
                }
            });
        }
    }
}

async fn handle_connection(conn: Connection, reader: Arc<SourceReader>, expected_token: String) {
    while let Ok((mut send, mut recv)) = conn.accept_bi().await {
        let reader_cl = reader.clone();
        let tok = expected_token.clone();
        tokio::spawn(async move {
            let Ok(req) = read_json_frame::<P2pRequest>(&mut recv).await else {
                return;
            };
            match req {
                P2pRequest::GetManifest { token } => {
                    if !token_matches(&tok, &token) {
                        let _ = send.reset(403u32.into());
                        return;
                    }
                    let _ = write_json_frame(&mut send, reader_cl.manifest()).await;
                    let _ = send.finish();
                }
                P2pRequest::GetChunk { token, index } => {
                    if !token_matches(&tok, &token) {
                        let _ = write_chunk_frame(&mut send, Err("invalid capability token")).await;
                        let _ = send.finish();
                        return;
                    }
                    let res =
                        tokio::task::spawn_blocking(move || reader_cl.read_chunk(index)).await;
                    match res {
                        Ok(Ok(bytes)) => {
                            let _ = write_chunk_frame(&mut send, Ok(&bytes)).await;
                        }
                        Ok(Err(e)) => {
                            let msg = e.to_string();
                            let _ = write_chunk_frame(&mut send, Err(&msg)).await;
                        }
                        Err(e) => {
                            let msg = e.to_string();
                            let _ = write_chunk_frame(&mut send, Err(&msg)).await;
                        }
                    }
                    let _ = send.finish();
                }
            }
        });
    }
}

/// Connects to `ticket` (preferring direct Wi-Fi/LAN endpoints, then external NAT endpoints)
/// and pulls only missing chunks across `parallel_streams` concurrent QUIC streams.
pub async fn pull_from_ticket<F>(
    ticket: &PeerTicket,
    output_dir: &Path,
    parallel_streams: usize,
    on_progress: F,
) -> Result<Vec<PathBuf>>
where
    F: Fn(P2pProgress) + Send + Sync + 'static,
{
    let client_cfg = build_pinned_client_config(&ticket.cert_fp)?;
    let mut endpoint = Endpoint::client("0.0.0.0:0".parse()?)?;
    endpoint.set_default_client_config(client_cfg);

    let conn = connect_any(&endpoint, &ticket.addrs).await?;
    let manifest = fetch_manifest(&conn, &ticket.token).await?;
    let receiver = Arc::new(TransferReceiver::open(output_dir, manifest.clone())?);

    let missing = receiver.missing_chunks();
    let initial_done = receiver.bitfield_snapshot().completed_bytes(&manifest);
    let done_bytes = Arc::new(AtomicU64::new(initial_done));
    let transferred_now = Arc::new(AtomicU64::new(0));
    let queue = Arc::new(Mutex::new(missing.into_iter()));
    let progress_cb = Arc::new(on_progress);
    let t0 = Instant::now();

    let workers = parallel_streams.clamp(1, 32);
    let mut handles = Vec::with_capacity(workers);

    for _ in 0..workers {
        let conn_cl = conn.clone();
        let tok = ticket.token.clone();
        let rx = receiver.clone();
        let q = queue.clone();
        let done_cl = done_bytes.clone();
        let sent_cl = transferred_now.clone();
        let cb = progress_cb.clone();
        let total = manifest.total_bytes;
        let max_chunk = manifest.chunk_size as usize;

        handles.push(tokio::spawn(async move {
            loop {
                let next_idx = { q.lock().await.next() };
                let Some(idx) = next_idx else {
                    break;
                };
                let (mut send, mut recv) = conn_cl.open_bi().await?;
                write_json_frame(
                    &mut send,
                    &P2pRequest::GetChunk {
                        token: tok.clone(),
                        index: idx,
                    },
                )
                .await?;
                send.finish()?;

                let data = read_chunk_frame(&mut recv, max_chunk).await?;
                let rx_block = rx.clone();
                let len = data.len() as u64;
                let newly =
                    tokio::task::spawn_blocking(move || rx_block.write_chunk(idx, &data)).await??;
                if newly {
                    let cur = done_cl.fetch_add(len, Ordering::Relaxed) + len;
                    let now_bytes = sent_cl.fetch_add(len, Ordering::Relaxed) + len;
                    let secs = t0.elapsed().as_secs_f64().max(0.001);
                    cb(P2pProgress {
                        completed_bytes: cur,
                        total_bytes: total,
                        bytes_per_sec: (now_bytes as f64) / secs,
                    });
                }
            }
            Ok::<(), anyhow::Error>(())
        }));
    }

    for h in handles {
        h.await??;
    }

    conn.close(0u32.into(), b"done");
    receiver.finalize()
}

async fn connect_any(endpoint: &Endpoint, addrs: &[SocketAddr]) -> Result<Connection> {
    let mut last_err = None;
    for &addr in addrs {
        let connecting = match endpoint.connect(addr, "warpdrop.p2p") {
            Ok(c) => c,
            Err(e) => {
                last_err = Some(anyhow::Error::from(e));
                continue;
            }
        };
        match tokio::time::timeout(Duration::from_secs(3), connecting).await {
            Ok(Ok(conn)) => return Ok(conn),
            Ok(Err(e)) => last_err = Some(anyhow::Error::from(e)),
            Err(_) => last_err = Some(anyhow::anyhow!("connection to {addr} timed out")),
        }
    }
    bail!(
        "could not connect to any peer address: {}",
        last_err.map(|e| e.to_string()).unwrap_or_default()
    )
}

async fn fetch_manifest(conn: &Connection, token: &str) -> Result<TransferManifest> {
    let (mut send, mut recv) = conn
        .open_bi()
        .await
        .context("failed opening manifest stream")?;
    write_json_frame(
        &mut send,
        &P2pRequest::GetManifest {
            token: token.to_string(),
        },
    )
    .await?;
    send.finish()?;
    read_json_frame(&mut recv).await
}

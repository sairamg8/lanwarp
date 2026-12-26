use std::fs;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use tokio::sync::{watch, Mutex};
use tokio::task::{AbortHandle, JoinHandle};
use warpdrop_core::core::{build_manifest, SourceReader, DEFAULT_CHUNK_SIZE};
use warpdrop_core::p2p::{
    discover_lan_peers, pull_from_ticket, spawn_lan_responder, P2pSender, PeerAnnouncement,
    PeerTicket, DISCOVERY_PORT,
};
use warpdrop_core::wifi::{generate_token, render_svg_qr, WifiMode, WifiServer};

pub use crate::types::{PullProgressEvent, PullResultInfo, ReceiveSessionInfo, ShareSessionInfo};

struct ActiveP2p {
    sender: Arc<P2pSender>,
    task: JoinHandle<()>,
    stop_tx: watch::Sender<bool>,
    discovery_task: Option<JoinHandle<()>>,
}

struct ActiveSession {
    wifi_task: JoinHandle<()>,
    p2p: Option<ActiveP2p>,
}

impl ActiveSession {
    fn stop(self) {
        self.wifi_task.abort();
        if let Some(p2p) = self.p2p {
            let _ = p2p.stop_tx.send(true);
            if let Some(disc) = p2p.discovery_task {
                disc.abort();
            }
            p2p.task.abort();
            p2p.sender.endpoint().close(0u32.into(), b"stopped");
        }
    }
}

pub struct AppService {
    bind_ip: Ipv4Addr,
    discovery_port: u16,
    enable_stun: bool,
    session: Mutex<Option<ActiveSession>>,
    active_pull: Mutex<Option<AbortHandle>>,
}

impl Default for AppService {
    fn default() -> Self {
        Self::new()
    }
}

impl AppService {
    pub fn new() -> Self {
        Self::with_options(Ipv4Addr::UNSPECIFIED, DISCOVERY_PORT, true)
    }

    pub fn with_options(bind_ip: Ipv4Addr, discovery_port: u16, enable_stun: bool) -> Self {
        Self {
            bind_ip,
            discovery_port,
            enable_stun,
            session: Mutex::new(None),
            active_pull: Mutex::new(None),
        }
    }

    pub async fn start_share(&self, paths: Vec<String>) -> Result<ShareSessionInfo> {
        if paths.is_empty() {
            bail!("Select a file or folder to share");
        }
        if paths.len() > 1 {
            bail!("Select a single file or folder to share");
        }

        let source_path = PathBuf::from(&paths[0]);
        if !source_path.exists() {
            bail!("Path does not exist: {}", source_path.display());
        }

        self.stop_session().await;

        let index_path = source_path.clone();
        let manifest =
            tokio::task::spawn_blocking(move || build_manifest(&index_path, DEFAULT_CHUNK_SIZE))
                .await
                .context("indexing task failed")??;
        let file_count = manifest.files.len();
        let total_bytes = manifest.total_bytes;
        let root_name = manifest.root_name.clone();
        let reader = Arc::new(SourceReader::new(&source_path, manifest)?);

        let bind_addr = SocketAddr::V4(SocketAddrV4::new(self.bind_ip, 0));
        let token = generate_token();
        let server = WifiServer::bind(
            bind_addr,
            token,
            WifiMode::Share {
                reader: reader.clone(),
                source_root: source_path,
            },
        )
        .await?;
        let urls = server.share_urls();
        let qr_svg = render_svg_qr(&urls[0])?;

        let sender = Arc::new(P2pSender::bind(bind_addr, reader, self.enable_stun)?);
        let ticket_obj = sender.ticket().clone();
        let ticket = ticket_obj.encode()?;

        let (stop_tx, rx_stop) = watch::channel(false);
        let discovery_task = spawn_lan_responder(self.discovery_port, ticket_obj, rx_stop)
            .await
            .ok()
            .map(|(_, handle)| handle);

        let wifi_task = tokio::spawn(async move {
            let _ = server.run().await;
        });
        let sender_cl = sender.clone();
        let p2p_task = tokio::spawn(async move {
            sender_cl.run().await;
        });

        *self.session.lock().await = Some(ActiveSession {
            wifi_task,
            p2p: Some(ActiveP2p {
                sender,
                task: p2p_task,
                stop_tx,
                discovery_task,
            }),
        });

        Ok(ShareSessionInfo {
            qr_svg,
            urls,
            ticket,
            root_name,
            total_bytes,
            file_count,
        })
    }

    pub async fn start_receive(&self, out_dir: String) -> Result<ReceiveSessionInfo> {
        let dir = PathBuf::from(out_dir.trim());
        if out_dir.trim().is_empty() {
            bail!("Select a destination folder");
        }
        fs::create_dir_all(&dir)
            .with_context(|| format!("failed creating folder '{}'", dir.display()))?;

        self.stop_session().await;

        let bind_addr = SocketAddr::V4(SocketAddrV4::new(self.bind_ip, 0));
        let token = generate_token();
        let server = WifiServer::bind(
            bind_addr,
            token,
            WifiMode::Receive {
                output_dir: dir.clone(),
                chunk_size: DEFAULT_CHUNK_SIZE,
            },
        )
        .await?;
        let urls = server.share_urls();
        let qr_svg = render_svg_qr(&urls[0])?;

        let wifi_task = tokio::spawn(async move {
            let _ = server.run().await;
        });

        *self.session.lock().await = Some(ActiveSession {
            wifi_task,
            p2p: None,
        });

        Ok(ReceiveSessionInfo {
            qr_svg,
            urls,
            output_dir: dir.to_string_lossy().into_owned(),
        })
    }

    pub async fn stop_session(&self) {
        if let Some(session) = self.session.lock().await.take() {
            session.stop();
        }
    }

    pub async fn scan_peers(&self, timeout_ms: Option<u64>) -> Result<Vec<PeerAnnouncement>> {
        let wait = Duration::from_millis(timeout_ms.unwrap_or(800).clamp(100, 10_000));
        discover_lan_peers(self.discovery_port, wait).await
    }

    pub async fn pull_peer<F>(
        &self,
        ticket: String,
        out_dir: String,
        streams: Option<usize>,
        on_progress: F,
    ) -> Result<PullResultInfo>
    where
        F: Fn(PullProgressEvent) + Send + Sync + 'static,
    {
        let trimmed_ticket = ticket.trim();
        if trimmed_ticket.is_empty() {
            bail!("Enter a WarpDrop ticket or 'auto'");
        }
        let dir = PathBuf::from(out_dir.trim());
        if out_dir.trim().is_empty() {
            bail!("Select a destination folder");
        }
        fs::create_dir_all(&dir)
            .with_context(|| format!("failed creating folder '{}'", dir.display()))?;

        let parsed = if trimmed_ticket.eq_ignore_ascii_case("auto") {
            let peers = self.scan_peers(Some(800)).await?;
            if peers.is_empty() {
                bail!("No WarpDrop senders discovered on local Wi-Fi / LAN");
            }
            if peers.len() > 1 {
                bail!("Multiple LAN peers found; select a peer from Nearby Radar");
            }
            PeerTicket::decode(&peers[0].ticket)?
        } else {
            PeerTicket::decode(trimmed_ticket)?
        };

        let stream_count = streams.unwrap_or(8).clamp(1, 32);
        let total_bytes = parsed.total_bytes;
        let cb = Arc::new(on_progress);
        let cb_task = cb.clone();

        let handle = tokio::spawn(async move {
            pull_from_ticket(&parsed, &dir, stream_count, move |p| {
                let percent = if p.total_bytes == 0 {
                    100.0
                } else {
                    (p.completed_bytes as f64 / p.total_bytes as f64) * 100.0
                };
                cb_task(PullProgressEvent {
                    completed_bytes: p.completed_bytes,
                    total_bytes: p.total_bytes,
                    bytes_per_sec: p.bytes_per_sec,
                    percent,
                    status: "transferring".to_string(),
                });
            })
            .await
        });

        let prev = self.active_pull.lock().await.replace(handle.abort_handle());
        if let Some(old) = prev {
            old.abort();
        }

        let res = handle.await;
        *self.active_pull.lock().await = None;

        match res {
            Ok(Ok(paths)) => {
                cb(PullProgressEvent {
                    completed_bytes: total_bytes,
                    total_bytes,
                    bytes_per_sec: 0.0,
                    percent: 100.0,
                    status: "completed".to_string(),
                });
                Ok(PullResultInfo {
                    files: paths
                        .into_iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect(),
                })
            }
            Ok(Err(err)) => Err(err),
            Err(join_err) if join_err.is_cancelled() => bail!("Transfer paused"),
            Err(join_err) => Err(join_err.into()),
        }
    }

    pub async fn cancel_pull(&self) -> bool {
        if let Some(handle) = self.active_pull.lock().await.take() {
            handle.abort();
            true
        } else {
            false
        }
    }
}

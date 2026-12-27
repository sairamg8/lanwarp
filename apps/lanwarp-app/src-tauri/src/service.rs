use std::fs;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{bail, Context, Result};
use lanwarp_core::core::{build_manifest_multi, SourceReader, DEFAULT_CHUNK_SIZE};
use lanwarp_core::p2p::{
    pull_from_ticket, spawn_lan_responder, P2pSender, PeerTicket, DISCOVERY_PORT,
};
use lanwarp_core::wifi::{generate_token, render_svg_qr, WifiMode, WifiServer, DEFAULT_WIFI_PORT};
use tokio::sync::{watch, Mutex};
use tokio::task::{AbortHandle, JoinHandle};

pub use crate::types::{
    BrowseRootInput, BrowseSessionInfo, PullProgressEvent, PullResultInfo, ReceiveSessionInfo,
    ShareSessionInfo,
};

pub(crate) struct ActiveP2p {
    sender: Arc<P2pSender>,
    task: JoinHandle<()>,
    stop_tx: watch::Sender<bool>,
    discovery_task: Option<JoinHandle<()>>,
}

pub(crate) struct ActiveSession {
    pub(crate) wifi_task: JoinHandle<()>,
    pub(crate) p2p: Option<ActiveP2p>,
}

impl ActiveSession {
    pub(crate) fn stop(self) {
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
    pub(crate) bind_ip: Ipv4Addr,
    pub(crate) discovery_port: u16,
    enable_stun: bool,
    pub(crate) session: Mutex<Option<ActiveSession>>,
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
            bail!("Select at least one file or folder to share");
        }
        let mut sources = Vec::with_capacity(paths.len());
        for raw in paths {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let p = PathBuf::from(trimmed);
            if !p.exists() {
                bail!("Path does not exist: {}", p.display());
            }
            sources.push(p);
        }
        if sources.is_empty() {
            bail!("Select at least one file or folder to share");
        }

        self.stop_session().await;

        let index_sources = sources.clone();
        let (manifest, disk_paths) = tokio::task::spawn_blocking(move || {
            build_manifest_multi(&index_sources, DEFAULT_CHUNK_SIZE)
        })
        .await
        .context("indexing task failed")??;
        let (file_count, total_bytes, root_name) = (
            manifest.files.len(),
            manifest.total_bytes,
            manifest.root_name.clone(),
        );
        let reader = Arc::new(SourceReader::from_paths(disk_paths, manifest)?);

        let bind_addr = SocketAddr::V4(SocketAddrV4::new(self.bind_ip, 0));
        let token = generate_token();
        let mode = WifiMode::Share {
            reader: reader.clone(),
            source_root: sources[0].clone(),
        };
        let server =
            WifiServer::bind_preferred(self.bind_ip, DEFAULT_WIFI_PORT, token, mode).await?;
        let (urls, short_urls, pin) = (
            server.share_urls(),
            server.short_urls(),
            server.pin().to_string(),
        );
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
            short_urls,
            pin,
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

        let token = generate_token();
        let mode = WifiMode::Receive {
            output_dir: dir.clone(),
            chunk_size: DEFAULT_CHUNK_SIZE,
        };
        let server =
            WifiServer::bind_preferred(self.bind_ip, DEFAULT_WIFI_PORT, token, mode).await?;
        let (urls, short_urls, pin) = (
            server.share_urls(),
            server.short_urls(),
            server.pin().to_string(),
        );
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
            short_urls,
            pin,
            output_dir: dir.to_string_lossy().into_owned(),
        })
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
            bail!("Enter a LanWarp ticket or 'auto'");
        }
        let dir = PathBuf::from(out_dir.trim());
        if out_dir.trim().is_empty() {
            bail!("Select a destination folder");
        }
        fs::create_dir_all(&dir)
            .with_context(|| format!("failed creating folder '{}'", dir.display()))?;

        let parsed = if trimmed_ticket.eq_ignore_ascii_case("auto") {
            let peers = self.scan_peers(Some(800), None).await?;
            if peers.is_empty() {
                bail!("No LanWarp senders discovered on local Wi-Fi / LAN");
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

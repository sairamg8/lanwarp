use std::net::{SocketAddr, SocketAddrV4};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{bail, Result};
use warpdrop_core::p2p::{discover_lan_peers, PeerAnnouncement};
use warpdrop_core::wifi::{
    detect_default_roots, generate_token, render_svg_qr, BrowseRoot, WifiMode, WifiServer,
};

use crate::service::{ActiveSession, AppService};
use crate::types::{BrowseRootInput, BrowseSessionInfo};

impl AppService {
    pub async fn start_browse(
        &self,
        custom_roots: Option<Vec<BrowseRootInput>>,
        read_only: bool,
    ) -> Result<BrowseSessionInfo> {
        let roots: Vec<BrowseRoot> = match custom_roots {
            Some(list) if !list.is_empty() => list
                .into_iter()
                .filter_map(|r| {
                    let p = PathBuf::from(r.path.trim());
                    p.is_dir().then_some(BrowseRoot {
                        id: r.id,
                        label: r.label,
                        path: p,
                    })
                })
                .collect(),
            _ => detect_default_roots(),
        };
        if roots.is_empty() {
            bail!("No accessible storage folders found");
        }

        self.stop_session().await;
        let root_statuses = roots.iter().map(BrowseRoot::with_status).collect();
        let bind_addr = SocketAddr::V4(SocketAddrV4::new(self.bind_ip, 0));
        let token = generate_token();
        let server = WifiServer::bind(bind_addr, token, WifiMode::browse(roots, read_only)).await?;
        let urls = server.share_urls();
        let qr_svg = render_svg_qr(&urls[0])?;

        let wifi_task = tokio::spawn(async move {
            let _ = server.run().await;
        });
        *self.session.lock().await = Some(ActiveSession {
            wifi_task,
            p2p: None,
        });

        Ok(BrowseSessionInfo {
            qr_svg,
            urls,
            roots: root_statuses,
            read_only,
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
}

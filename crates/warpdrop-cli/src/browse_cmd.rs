use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;

use crate::cli::format_bytes;
use crate::commands::{print_wifi_banner, spawn_public_tunnel};
use warpdrop_core::p2p::{discover_lan_peers, DISCOVERY_PORT};
use warpdrop_core::wifi::{detect_default_roots, generate_token, BrowseRoot, WifiMode, WifiServer};

pub async fn run_wifi_browse(
    custom_roots: &[PathBuf],
    read_only: bool,
    port: u16,
    chunk_mib: u32,
    public_web: bool,
) -> Result<()> {
    let roots = if custom_roots.is_empty() {
        detect_default_roots()
    } else {
        custom_roots
            .iter()
            .enumerate()
            .map(|(i, p)| BrowseRoot {
                id: format!("root-{i}"),
                label: p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Folder")
                    .to_string(),
                path: p.clone(),
            })
            .collect()
    };
    let chunk_size = chunk_mib.max(1) * 1024 * 1024;
    let bind = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port));
    let token = generate_token();
    let server = WifiServer::bind(
        bind,
        token.clone(),
        WifiMode::Browse {
            roots,
            read_only,
            chunk_size,
        },
    )
    .await?;

    print_wifi_banner(if read_only { "BROWSE RO" } else { "BROWSE" }, &server);
    let _tunnel = if public_web {
        spawn_public_tunnel(server.local_addr().port(), &token).await?
    } else {
        None
    };

    tokio::select! {
        res = server.run() => res,
        _ = tokio::signal::ctrl_c() => {
            println!("\nStopping Wi-Fi file manager.");
            Ok(())
        }
    }
}

pub async fn run_peers(timeout_ms: u64) -> Result<()> {
    let peers = discover_lan_peers(DISCOVERY_PORT, Duration::from_millis(timeout_ms)).await?;
    if peers.is_empty() {
        println!("No active WarpDrop peers found on local Wi-Fi / LAN.");
        return Ok(());
    }
    for p in peers {
        let from = p
            .sender_addr
            .map(|a| a.to_string())
            .unwrap_or_else(|| "local".into());
        println!(
            "{} ({}) from {}\n  ticket: {}",
            p.root_name,
            format_bytes(p.total_bytes),
            from,
            p.ticket
        );
    }
    Ok(())
}

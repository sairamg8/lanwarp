use std::io::{self, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::watch;

use crate::browse_cmd::{run_peers, run_wifi_browse};
use crate::cli::{format_bytes, Commands};
use lanwarp_core::core::{build_manifest_multi, SourceReader};
use lanwarp_core::p2p::{
    discover_lan_peers, pull_from_ticket, spawn_lan_responder, P2pSender, PeerTicket,
    DISCOVERY_PORT,
};
use lanwarp_core::wifi::{
    generate_token, render_terminal_qr, WifiMode, WifiServer, DEFAULT_WIFI_PORT,
};

pub async fn execute(cmd: Commands) -> Result<()> {
    match cmd {
        Commands::Share {
            paths,
            port,
            chunk_mib,
            public_web,
        } => run_wifi_share(&paths, port, chunk_mib, public_web).await,
        Commands::Receive {
            out,
            port,
            chunk_mib,
            public_web,
        } => run_wifi_receive(&out, port, chunk_mib, public_web).await,
        Commands::Browse {
            roots,
            read_only,
            port,
            chunk_mib,
            public_web,
        } => run_wifi_browse(&roots, read_only, port, chunk_mib, public_web).await,
        Commands::Send {
            paths,
            port,
            chunk_mib,
            no_stun,
            no_discovery,
        } => run_p2p_send(&paths, port, chunk_mib, !no_stun, !no_discovery).await,
        Commands::Pull {
            ticket,
            out,
            streams,
        } => run_p2p_pull(&ticket, &out, streams).await,
        Commands::Peers { timeout_ms } => run_peers(timeout_ms).await,
    }
}

async fn run_wifi_share(
    paths: &[PathBuf],
    port: u16,
    chunk_mib: u32,
    public_web: bool,
) -> Result<()> {
    let chunk_size = chunk_mib.max(1) * 1024 * 1024;
    println!("Indexing {} item(s) with BLAKE3...", paths.len());
    let (manifest, disk_paths) = build_manifest_multi(paths, chunk_size)?;
    println!(
        "Ready: {} file(s), {} across {} chunks",
        manifest.files.len(),
        format_bytes(manifest.total_bytes),
        manifest.total_chunks()
    );

    let reader = Arc::new(SourceReader::from_paths(disk_paths, manifest)?);
    let token = generate_token();
    let mode = WifiMode::Share {
        reader,
        source_root: paths[0].clone(),
    };
    let server = bind_wifi_server(port, token.clone(), mode).await?;

    print_wifi_banner("SHARE", &server);
    let _tunnel = if public_web {
        spawn_public_tunnel(server.local_addr().port(), &token).await?
    } else {
        None
    };

    tokio::select! {
        res = server.run() => res,
        _ = tokio::signal::ctrl_c() => {
            println!("\nStopping Wi-Fi share server.");
            Ok(())
        }
    }
}

async fn run_wifi_receive(out: &Path, port: u16, chunk_mib: u32, public_web: bool) -> Result<()> {
    let chunk_size = chunk_mib.max(1) * 1024 * 1024;
    let token = generate_token();
    let mode = WifiMode::Receive {
        output_dir: out.to_path_buf(),
        chunk_size,
    };
    let server = bind_wifi_server(port, token.clone(), mode).await?;

    println!("Receiving browser uploads into '{}'", out.display());
    print_wifi_banner("RECEIVE", &server);
    let _tunnel = if public_web {
        spawn_public_tunnel(server.local_addr().port(), &token).await?
    } else {
        None
    };

    tokio::select! {
        res = server.run() => res,
        _ = tokio::signal::ctrl_c() => {
            println!("\nStopping Wi-Fi receive dropzone.");
            Ok(())
        }
    }
}

pub(crate) async fn bind_wifi_server(
    port: u16,
    token: String,
    mode: WifiMode,
) -> Result<WifiServer> {
    if port == 0 {
        WifiServer::bind_preferred(Ipv4Addr::UNSPECIFIED, DEFAULT_WIFI_PORT, token, mode).await
    } else {
        let bind = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port));
        WifiServer::bind(bind, token, mode).await
    }
}

pub(crate) fn print_wifi_banner(label: &str, server: &WifiServer) {
    let urls = server.share_urls();
    let short = server.short_urls();
    println!("\n=== LanWarp Wi-Fi / Hotspot / LAN [{label}] ===");
    println!("  Manual : {}  (PIN: {})", short[0], server.pin());
    for (idx, u) in urls.iter().enumerate() {
        let tag = if idx == 0 { "QR URL " } else { "Alt    " };
        println!("  {tag}: {u}");
    }
    if let Ok(qr) = render_terminal_qr(&urls[0]) {
        println!("\n{qr}");
    }
    println!("Press Ctrl+C to stop.");
}

pub(crate) async fn spawn_public_tunnel(local_port: u16, token: &str) -> Result<Option<Child>> {
    let mut child = Command::new("cloudflared")
        .args([
            "tunnel",
            "--no-autoupdate",
            "--url",
            &format!("http://127.0.0.1:{local_port}"),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("failed starting `cloudflared` for --public-web (install cloudflared or omit --public-web)")?;

    if let Some(stderr) = child.stderr.take() {
        let tok = token.to_string();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(start) = line.find("https://") {
                    let end = line[start..]
                        .find(|c: char| c.is_whitespace() || c == '|')
                        .map(|i| start + i)
                        .unwrap_or(line.len());
                    let base = &line[start..end];
                    if base.contains("trycloudflare.com") {
                        let public_url = format!("{}/s/{tok}", base.trim_end_matches('/'));
                        println!("\nPublic Internet Browser Link: {public_url}");
                        if let Ok(qr) = render_terminal_qr(&public_url) {
                            println!("{qr}");
                        }
                    }
                }
            }
        });
    }
    Ok(Some(child))
}

async fn run_p2p_send(
    paths: &[PathBuf],
    port: u16,
    chunk_mib: u32,
    enable_stun: bool,
    enable_discovery: bool,
) -> Result<()> {
    let chunk_size = chunk_mib.max(1) * 1024 * 1024;
    println!("Indexing {} item(s) with BLAKE3...", paths.len());
    let (manifest, disk_paths) = build_manifest_multi(paths, chunk_size)?;
    let reader = Arc::new(SourceReader::from_paths(disk_paths, manifest)?);

    let bind = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port));
    let sender = P2pSender::bind(bind, reader, enable_stun)?;
    let ticket_str = sender.ticket().encode()?;

    let (tx_stop, rx_stop) = watch::channel(false);
    if enable_discovery {
        let _ = spawn_lan_responder(DISCOVERY_PORT, sender.ticket().clone(), rx_stop).await;
    }

    println!("\n=== LanWarp QUIC P2P Sender Ready ===");
    println!(
        "  Payload : {} ({})",
        sender.ticket().root_name,
        format_bytes(sender.ticket().total_bytes)
    );
    println!("  Routes  : {:?}", sender.ticket().addrs);
    println!("\nReceive anywhere with:\n  lanwarp pull {ticket_str}\n");
    if enable_discovery {
        println!("Or on the same Wi-Fi / LAN:\n  lanwarp pull auto\n");
    }
    println!("Press Ctrl+C to stop.");

    tokio::select! {
        _ = sender.run() => {}
        _ = tokio::signal::ctrl_c() => {
            println!("\nClosing QUIC endpoint.");
        }
    }
    let _ = tx_stop.send(true);
    sender.endpoint().close(0u32.into(), b"done");
    Ok(())
}

async fn run_p2p_pull(ticket_arg: &str, out: &Path, streams: usize) -> Result<()> {
    let ticket = if ticket_arg.eq_ignore_ascii_case("auto") {
        let peers = discover_lan_peers(DISCOVERY_PORT, Duration::from_millis(800)).await?;
        if peers.is_empty() {
            bail!("no LanWarp senders discovered on local Wi-Fi / LAN");
        }
        if peers.len() > 1 {
            println!("Multiple peers discovered; pass an explicit ticket:");
            for p in &peers {
                println!(
                    "  {} ({}) -> {}",
                    p.root_name,
                    format_bytes(p.total_bytes),
                    p.ticket
                );
            }
            bail!("multiple LAN peers active");
        }
        println!("Discovered '{}' on local network.", peers[0].root_name);
        PeerTicket::decode(&peers[0].ticket)?
    } else {
        PeerTicket::decode(ticket_arg)?
    };

    println!(
        "Pulling '{}' ({}) into '{}' using {} QUIC streams...",
        ticket.root_name,
        format_bytes(ticket.total_bytes),
        out.display(),
        streams
    );

    let paths = pull_from_ticket(&ticket, out, streams, |p| {
        let pct = if p.total_bytes == 0 {
            100.0
        } else {
            (p.completed_bytes as f64 / p.total_bytes as f64) * 100.0
        };
        print!(
            "\r  {:5.1}% • {} / {} • {}/s    ",
            pct,
            format_bytes(p.completed_bytes),
            format_bytes(p.total_bytes),
            format_bytes(p.bytes_per_sec as u64)
        );
        let _ = io::stdout().flush();
    })
    .await?;

    println!("\nVerified {} file(s) with BLAKE3.", paths.len());
    Ok(())
}

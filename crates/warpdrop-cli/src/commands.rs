use std::io::{self, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::watch;

use crate::cli::{format_bytes, Commands};
use warpdrop_core::core::{build_manifest, SourceReader};
use warpdrop_core::p2p::{
    discover_lan_peers, pull_from_ticket, spawn_lan_responder, P2pSender, PeerTicket,
    DISCOVERY_PORT,
};
use warpdrop_core::wifi::{generate_token, render_terminal_qr, WifiMode, WifiServer};

pub async fn execute(cmd: Commands) -> Result<()> {
    match cmd {
        Commands::Share {
            path,
            port,
            chunk_mib,
            public_web,
        } => run_wifi_share(&path, port, chunk_mib, public_web).await,
        Commands::Receive {
            out,
            port,
            chunk_mib,
            public_web,
        } => run_wifi_receive(&out, port, chunk_mib, public_web).await,
        Commands::Send {
            path,
            port,
            chunk_mib,
            no_stun,
            no_discovery,
        } => run_p2p_send(&path, port, chunk_mib, !no_stun, !no_discovery).await,
        Commands::Pull {
            ticket,
            out,
            streams,
        } => run_p2p_pull(&ticket, &out, streams).await,
        Commands::Peers { timeout_ms } => run_peers(timeout_ms).await,
    }
}

async fn run_wifi_share(path: &Path, port: u16, chunk_mib: u32, public_web: bool) -> Result<()> {
    let chunk_size = chunk_mib.max(1) * 1024 * 1024;
    println!("Indexing '{}' with BLAKE3...", path.display());
    let manifest = build_manifest(path, chunk_size)?;
    println!(
        "Ready: {} file(s), {} across {} chunks",
        manifest.files.len(),
        format_bytes(manifest.total_bytes),
        manifest.total_chunks()
    );

    let reader = Arc::new(SourceReader::new(path, manifest)?);
    let bind = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port));
    let token = generate_token();
    let server = WifiServer::bind(
        bind,
        token.clone(),
        WifiMode::Share {
            reader,
            source_root: path.to_path_buf(),
        },
    )
    .await?;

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
    let bind = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port));
    let token = generate_token();
    let server = WifiServer::bind(
        bind,
        token.clone(),
        WifiMode::Receive {
            output_dir: out.to_path_buf(),
            chunk_size,
        },
    )
    .await?;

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

fn print_wifi_banner(label: &str, server: &WifiServer) {
    let urls = server.share_urls();
    println!("\n=== WarpDrop Wi-Fi / Hotspot / LAN [{label}] ===");
    for (idx, u) in urls.iter().enumerate() {
        let tag = if idx == 0 { "Primary" } else { "Alt    " };
        println!("  {tag}: {u}");
    }
    if let Ok(qr) = render_terminal_qr(&urls[0]) {
        println!("\n{qr}");
    }
    println!("Press Ctrl+C to stop.");
}

async fn spawn_public_tunnel(local_port: u16, token: &str) -> Result<Option<Child>> {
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
    path: &Path,
    port: u16,
    chunk_mib: u32,
    enable_stun: bool,
    enable_discovery: bool,
) -> Result<()> {
    let chunk_size = chunk_mib.max(1) * 1024 * 1024;
    println!("Indexing '{}' with BLAKE3...", path.display());
    let manifest = build_manifest(path, chunk_size)?;
    let reader = Arc::new(SourceReader::new(path, manifest)?);

    let bind = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port));
    let sender = P2pSender::bind(bind, reader, enable_stun)?;
    let ticket_str = sender.ticket().encode()?;

    let (tx_stop, rx_stop) = watch::channel(false);
    if enable_discovery {
        let _ = spawn_lan_responder(DISCOVERY_PORT, sender.ticket().clone(), rx_stop).await;
    }

    println!("\n=== WarpDrop QUIC P2P Sender Ready ===");
    println!(
        "  Payload : {} ({})",
        sender.ticket().root_name,
        format_bytes(sender.ticket().total_bytes)
    );
    println!("  Routes  : {:?}", sender.ticket().addrs);
    println!("\nReceive anywhere with:\n  warpdrop pull {ticket_str}\n");
    if enable_discovery {
        println!("Or on the same Wi-Fi / LAN:\n  warpdrop pull auto\n");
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
            bail!("no WarpDrop senders discovered on local Wi-Fi / LAN");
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

async fn run_peers(timeout_ms: u64) -> Result<()> {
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

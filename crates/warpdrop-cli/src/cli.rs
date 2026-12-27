use std::path::PathBuf;

use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(
    name = "warpdrop",
    version,
    about = "High-speed, crash-resumable file transfer across Wi-Fi, LAN, hotspots, and Internet P2P"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Share one or more files/folders over Wi-Fi, hotspot, or LAN with QR and ZIP64 download
    Share {
        /// Files or directories to share
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        /// TCP port to bind (0 selects an available port)
        #[arg(short, long, default_value_t = 0)]
        port: u16,
        /// Chunk size in MiB
        #[arg(long, default_value_t = 4)]
        chunk_mib: u32,
        /// Expose the browser UI over a public HTTPS cloudflared tunnel if installed
        #[arg(long)]
        public_web: bool,
    },
    /// Open a Wi-Fi / LAN browser dropzone with a QR code to receive files and nested folders
    Receive {
        /// Destination directory for incoming files
        #[arg(default_value = ".")]
        out: PathBuf,
        /// TCP port to bind (0 selects an available port)
        #[arg(short, long, default_value_t = 0)]
        port: u16,
        /// Chunk size in MiB
        #[arg(long, default_value_t = 4)]
        chunk_mib: u32,
        /// Expose the dropzone over a public HTTPS cloudflared tunnel if installed
        #[arg(long)]
        public_web: bool,
    },
    /// Start an X-plore style two-way Wi-Fi File Manager over HTTP with QR code
    Browse {
        /// Optional root directories (defaults to Home, Downloads, and mounted disks)
        roots: Vec<PathBuf>,
        /// Disable uploads, folder creation, renaming, and deletion
        #[arg(long)]
        read_only: bool,
        /// TCP port to bind (0 selects an available port)
        #[arg(short, long, default_value_t = 0)]
        port: u16,
        /// Chunk size in MiB
        #[arg(long, default_value_t = 4)]
        chunk_mib: u32,
        /// Expose the browser UI over a public HTTPS cloudflared tunnel if installed
        #[arg(long)]
        public_web: bool,
    },
    /// Send one or more files/folders peer-to-peer over parallel QUIC streams
    Send {
        /// Files or directories to send
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        /// UDP port to bind (0 selects an available port)
        #[arg(short, long, default_value_t = 0)]
        port: u16,
        /// Chunk size in MiB
        #[arg(long, default_value_t = 4)]
        chunk_mib: u32,
        /// Disable external STUN endpoint probing (offline LAN/Wi-Fi only)
        #[arg(long)]
        no_stun: bool,
        /// Disable local UDP LAN/Wi-Fi peer discovery responder
        #[arg(long)]
        no_discovery: bool,
    },
    /// Pull from a peer `wd1:...` ticket (or pass `auto` to pull from a discovered LAN/Wi-Fi peer)
    Pull {
        /// Peer ticket (`wd1:...`) or `auto` for local Wi-Fi/LAN discovery
        ticket: String,
        /// Destination directory
        #[arg(short, long, default_value = ".")]
        out: PathBuf,
        /// Concurrent QUIC chunk streams (1..=32)
        #[arg(short, long, default_value_t = 8)]
        streams: usize,
    },
    /// Discover active WarpDrop senders on the current Wi-Fi, hotspot, or wired LAN
    Peers {
        /// Discovery wait time in milliseconds
        #[arg(long, default_value_t = 800)]
        timeout_ms: u64,
    },
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "KiB", "MiB", "GiB", "TiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut val = bytes as f64;
    let mut idx = 0;
    while val >= 1024.0 && idx + 1 < UNITS.len() {
        val /= 1024.0;
        idx += 1;
    }
    format!("{val:.1} {}", UNITS[idx])
}

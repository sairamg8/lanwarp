# WarpDrop

High-speed, crash-resumable file and directory transfer across **offline Wi-Fi, phone hotspots, wired LAN, and Internet P2P** in a single Rust binary.

[![CI](https://github.com/sairamg8/warpdrop/actions/workflows/ci.yml/badge.svg)](https://github.com/sairamg8/warpdrop/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/sairamg8/warpdrop)](https://github.com/sairamg8/warpdrop/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

## Why WarpDrop?

- **Crash-Safe 4 MiB Chunk Resume:** Atomic on-disk bitfields (`.part.bitfield`) track verified chunks so interrupted 50+ GB transfers resume from the exact missing chunk—even when switching transports between Wi-Fi HTTP and QUIC P2P.
- **BLAKE3 End-to-End Integrity:** Every chunk and full file root is verified with SIMD-accelerated BLAKE3 before completion.
- **Zero-Install Wi-Fi & Hotspot Browser UI:** Scan a terminal QR code on any phone or laptop to download with `HTTP 206` byte-range support or upload huge files via parallel `File.slice()` chunk workers—even with zero internet access.
- **Parallel Multiplexed QUIC P2P:** Certificate-pinned TLS 1.3 over QUIC (`quinn` + `rustls`), local UDP LAN/Wi-Fi peer discovery, and RFC 5389 STUN endpoint discovery across networks.

## Quick Start

### Build from Source

```bash
git clone https://github.com/sairamg8/warpdrop.git
cd warpdrop
cargo build --release
```

### Usage

```bash
# 1. Share a file or folder to any phone/laptop browser over Wi-Fi, hotspot, or LAN (prints QR)
warpdrop share ./dataset.tar.zst

# 2. Open a Wi-Fi/LAN browser dropzone to receive large files from phones or laptops (prints QR)
warpdrop receive ./incoming

# 3. Send peer-to-peer over QUIC (LAN direct UDP + STUN internet address ticket)
warpdrop send ./video-4k.mkv

# 4. Pull from a peer ticket across parallel QUIC streams (resumes automatically if interrupted)
warpdrop pull <TICKET> --out ./downloads

# 5. Discover nearby peers on the current Wi-Fi or wired LAN (no internet required)
warpdrop peers
```

## Architecture

```text
src/
├── core/       # 4 MiB BLAKE3 manifest, parallel chunk indexer, atomic bitfield, random-access writer
├── wifi/       # Axum HTTP server, token capability auth, Range downloads, parallel chunk uploads, QR
├── p2p/        # Certificate-pinned QUIC (quinn), multiplexed chunk streams, UDP LAN discovery, STUN
└── cli.rs      # Subcommand definitions and terminal throughput meter
web/            # Embedded zero-dependency browser UI (index.html, style.css, app.js)
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for development workflow, module boundaries, and pull request guidelines.

## License

Released under the [MIT License](LICENSE).

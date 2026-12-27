# WarpDrop

High-speed, crash-resumable file and directory transfer across **offline Wi-Fi, phone hotspots, wired LAN, and Internet P2P** — powered by Rust, Tauri v2, and a zero-install QR Web UI.

[![CI](https://github.com/sairamg8/warpdrop/actions/workflows/ci.yml/badge.svg)](https://github.com/sairamg8/warpdrop/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/sairamg8/warpdrop)](https://github.com/sairamg8/warpdrop/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

## Platforms

- **Desktop GUI (Tauri v2):** Linux (`.AppImage` / `.deb` / `.rpm`), macOS (`.dmg`), Windows (`.msi` / `.exe`) — simultaneous Wi-Fi QR sharing, Receive dropzone, Nearby LAN radar, and parallel QUIC P2P pull with pause/resume.
- **Native Android App (`.apk`):** ARM64 app with Android Share Sheet (`ACTION_SEND` / `ACTION_SEND_MULTIPLE`), foreground `dataSync` service with wake/Wi-Fi locks to survive screen lock, and multicast lock for offline LAN discovery.
- **Zero-Install Web UI (iOS & Guests):** Scan a QR code from any phone or laptop browser to download via `HTTP 206` byte ranges or upload via parallel `File.slice()` chunk workers — no internet or app required.
- **CLI (`warpdrop`):** Single-binary command-line tool for Linux, macOS, and Windows.

## Why WarpDrop?

- **Crash-Safe 4 MiB Chunk Resume:** Atomic on-disk bitfields (`.part.bitfield`) track verified chunks so interrupted 50+ GB transfers resume from the exact missing chunk — even across Wi-Fi HTTP and QUIC P2P.
- **BLAKE3 End-to-End Integrity:** Every chunk and full file root is verified with SIMD-accelerated BLAKE3 before completion.
- **Parallel Multiplexed QUIC P2P:** Certificate-pinned TLS 1.3 over QUIC (`quinn` + `rustls`), local UDP LAN/Wi-Fi peer discovery, and RFC 5389 STUN endpoint discovery across networks.

## Quick Start

### Prebuilt Releases

Download desktop installers, the Android ARM64 `.apk`, or CLI archives from [GitHub Releases](https://github.com/sairamg8/warpdrop/releases).

### Build from Source

```bash
git clone https://github.com/sairamg8/warpdrop.git
cd warpdrop
cargo build --release --package warpdrop-cli
```

Desktop GUI and Android app builds use Tauri v2 (`apps/warpdrop-app`):

```bash
# Desktop GUI
cd apps/warpdrop-app && cargo tauri build

# Android ARM64 APK
cd apps/warpdrop-app && cargo tauri android build --apk --target aarch64
```

### CLI Usage

```bash
# 1. Share a file or folder over Wi-Fi, hotspot, or LAN (prints QR)
warpdrop share ./dataset.tar.zst

# 2. Open a Wi-Fi/LAN browser dropzone to receive files (prints QR)
warpdrop receive ./incoming

# 3. Send peer-to-peer over QUIC (LAN direct UDP + STUN internet ticket)
warpdrop send ./video-4k.mkv

# 4. Pull from a peer ticket across parallel QUIC streams (auto-resumes)
warpdrop pull <TICKET> --out ./downloads

# 5. Discover nearby peers on local Wi-Fi or wired LAN
warpdrop peers
```

## Architecture

```text
warpdrop/
├── crates/
│   ├── warpdrop-core/   # 4 MiB BLAKE3 manifest, bitfield resume, Wi-Fi HTTP/QR, QUIC P2P, embedded Web UI
│   └── warpdrop-cli/    # `warpdrop` CLI binary (share, receive, send, pull, peers)
└── apps/
    └── warpdrop-app/
        ├── ui/          # Framework-free HTML/CSS/JS UI + Android bridge glue
        └── src-tauri/   # Tauri v2 desktop & Android wrapper (Share Sheet, TransferService)
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for development workflow, module boundaries, and pull request guidelines.

## License

Released under the [MIT License](LICENSE).

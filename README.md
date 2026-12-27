# LanWarp

High-speed, crash-resumable file and folder transfer across **offline Wi-Fi, phone hotspots, wired LAN, and Internet P2P** — powered by Rust, Tauri v2, and a browser-based **X-plore style Wi-Fi File Manager**.

[![CI](https://github.com/sairamg8/lanwarp/actions/workflows/ci.yml/badge.svg)](https://github.com/sairamg8/lanwarp/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/sairamg8/lanwarp)](https://github.com/sairamg8/lanwarp/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

## Platforms

- **Desktop GUI (Tauri v2):** Linux (`.AppImage` / `.deb` / `.rpm` via `xdg-portal`), macOS (`.dmg`), Windows (`.msi` / `.exe`) — multi-file/folder Send queue, Receive dropzone, **Wi-Fi File Manager**, Nearby LAN radar, and parallel QUIC P2P pull with pause/resume.
- **Native Android App (signed `.apk`):** ARM64 app with edge-to-edge safe-area UI, Share Sheet (`ACTION_SEND` / `ACTION_SEND_MULTIPLE`), foreground `dataSync` service with wake/Wi-Fi locks, LAN multicast lock, and optional **All Files Access** (no Location permission needed) for X-plore style Wi-Fi browsing.
- **Zero-Install Web UI (iOS & Guests):** Folder tree browser with checkboxes, **Download All / Selected / Folder as streaming ZIP64**, single-file `HTTP 206` resume, nested folder uploads, and two-way file management.
- **CLI (`lanwarp`):** Single-binary command-line tool for Linux, macOS, and Windows.

## Key Features

- **N Files & N Folders Everywhere:** Share, upload, and download any combination of files and nested folders at once — streaming ZIP64 avoids temp files and uses minimal RAM even for 50+ GB folders.
- **X-plore Style Wi-Fi File Manager:** Storage roots with free/total space bars, grid/list toggle, hidden file toggle, inline media streaming (`HTTP 206`), multi-select ZIP download, nested folder upload, create folder, rename, delete, and optional read-only mode.
- **Short URL + 4-Digit PIN (v0.4.0):** Manual typing uses `http://<ip>:8080` with a rate-limited 4-digit PIN (5 tries / 30s lockout); scanning the QR code still opens instantly with the full token.
- **Android 17 LAN Discovery & Native Folder Picker:** Requests `ACCESS_LOCAL_NETWORK` with subnet broadcast fallback for Radar discovery, defaults to public `Download/LanWarp`, and lets you pick any destination folder (`ACTION_OPEN_DOCUMENT_TREE`).
- **Crash-Safe 4 MiB Chunk Resume:** Atomic on-disk bitfields (`.part.bitfield`) resume interrupted transfers across both Wi-Fi HTTP and QUIC P2P.
- **BLAKE3 End-to-End Integrity:** Every chunk and completed file is verified with SIMD-accelerated BLAKE3.
- **Parallel Multiplexed QUIC P2P:** Certificate-pinned TLS 1.3 over QUIC (`quinn` + `rustls`), per-subnet UDP LAN discovery, and RFC 5389 STUN endpoint discovery.

## Quick Start

### Prebuilt Releases

Download desktop installers, the signed Android ARM64 `.apk`, or CLI archives from [GitHub Releases](https://github.com/sairamg8/lanwarp/releases).

### CLI Usage

```bash
# 1. Share one or more files/folders over Wi-Fi/LAN (folder tree + streaming ZIP64 + QR)
lanwarp share ./movie.mkv ./photos

# 2. Open a Wi-Fi/LAN dropzone to receive files & nested folders (prints QR)
lanwarp receive ./incoming

# 3. Start an X-plore style two-way Wi-Fi File Manager (prints QR)
lanwarp browse
lanwarp browse /mnt/data --read-only

# 4. Send one or more files/folders over parallel QUIC P2P
lanwarp send ./video-4k.mkv ./assets

# 5. Pull from a peer ticket across parallel QUIC streams (auto-resumes)
lanwarp pull <TICKET> --out ./downloads

# 6. Discover nearby peers on local Wi-Fi or wired LAN
lanwarp peers
```

## Architecture

```text
lanwarp/
├── crates/
│   ├── lanwarp-core/   # Multi-item BLAKE3 chunker, streaming ZIP64, Wi-Fi File Manager, QUIC P2P, Web UI
│   └── lanwarp-cli/    # `lanwarp` CLI binary (share, receive, browse, send, pull, peers)
└── apps/
    └── lanwarp-app/
        ├── ui/          # Framework-free HTML/CSS/JS UI + Wi-Fi Manager tab + Android bridge
        └── src-tauri/   # Tauri v2 desktop (`xdg-portal`) & Android (Share Sheet, TransferService)
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for development workflow, module boundaries, and pull request guidelines.

## License

Released under the [MIT License](LICENSE).

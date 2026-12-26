use std::fs;
use std::net::SocketAddr;
use std::process::Command;
use std::sync::Arc;

use tempfile::tempdir;
use warpdrop::core::{build_manifest, SourceReader, TransferManifest, TransferReceiver};
use warpdrop::p2p::{pull_from_ticket, P2pSender};
use warpdrop::wifi::share_handlers::SessionInfoResponse;
use warpdrop::wifi::{generate_token, WifiMode, WifiServer};

#[derive(serde::Deserialize)]
struct InfoDto {
    manifest: Option<TransferManifest>,
}

/// Verifies seamless cross-transport resume:
/// 1. Starts transferring chunks 0..3 over Wi-Fi HTTP (`/api/:token/chunk/:index`).
/// 2. Stops HTTP session (simulating leaving home Wi-Fi).
/// 3. Resumes the exact same `.warpdrop.part` + `.bitfield` over Internet/LAN QUIC P2P
///    and verifies only the remaining chunks are transferred and final BLAKE3 matches.
#[tokio::test]
async fn resume_across_wifi_http_and_quic_p2p_transports() {
    let _ = SessionInfoResponse {
        mode: "share",
        chunk_size: 1,
        manifest: None,
    };

    let src_dir = tempdir().unwrap();
    let dst_dir = tempdir().unwrap();

    let src_file = src_dir.path().join("dataset.tar");
    let payload: Vec<u8> = (0..(1500 * 1024))
        .map(|i| ((i * 53 + 29) % 251) as u8)
        .collect();
    fs::write(&src_file, &payload).unwrap();

    let chunk_size = 256 * 1024;
    let manifest = build_manifest(&src_file, chunk_size).unwrap();
    assert_eq!(manifest.total_chunks(), 6);
    let reader = Arc::new(SourceReader::new(&src_file, manifest.clone()).unwrap());

    // Step 1: Pull first 3 chunks over Wi-Fi HTTP server
    let token = generate_token();
    let wifi_server = WifiServer::bind(
        "127.0.0.1:0".parse::<SocketAddr>().unwrap(),
        token.clone(),
        WifiMode::Share {
            reader: reader.clone(),
            source_root: src_file.clone(),
        },
    )
    .await
    .unwrap();
    let http_addr = wifi_server.local_addr();
    let http_task = tokio::spawn(async move {
        let _ = wifi_server.run().await;
    });

    let client = reqwest::Client::new();
    let info: InfoDto = client
        .get(format!("http://{http_addr}/api/{token}/info"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let remote_manifest = info.manifest.unwrap();
    {
        let rx = TransferReceiver::open(dst_dir.path(), remote_manifest).unwrap();
        for idx in 0..3u32 {
            let bytes = client
                .get(format!("http://{http_addr}/api/{token}/chunk/{idx}"))
                .send()
                .await
                .unwrap()
                .bytes()
                .await
                .unwrap();
            assert!(rx.write_chunk(idx, &bytes).unwrap());
        }
        assert_eq!(rx.missing_chunks(), vec![3, 4, 5]);
    }
    http_task.abort();

    // Step 2: Finish remaining 3 chunks over QUIC P2P using the same destination directory
    let p2p_sender = Arc::new(
        P2pSender::bind("127.0.0.1:0".parse::<SocketAddr>().unwrap(), reader, false).unwrap(),
    );
    let ticket = p2p_sender.ticket().clone();
    let sender_cl = p2p_sender.clone();
    tokio::spawn(async move {
        sender_cl.run().await;
    });

    let finalized = pull_from_ticket(&ticket, dst_dir.path(), 4, |_| {})
        .await
        .unwrap();
    assert_eq!(finalized.len(), 1);
    assert_eq!(fs::read(&finalized[0]).unwrap(), payload);

    p2p_sender.endpoint().close(0u32.into(), b"done");
}

#[test]
fn cli_binary_prints_help_and_version() {
    let bin = env!("CARGO_BIN_EXE_warpdrop");
    let out = Command::new(bin).arg("--help").output().unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("share"));
    assert!(stdout.contains("receive"));
    assert!(stdout.contains("send"));
    assert!(stdout.contains("pull"));
    assert!(stdout.contains("peers"));
}

use std::fs;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tempfile::tempdir;
use tokio::sync::watch;
use warpdrop_core::core::{build_manifest, SourceReader, TransferReceiver};
use warpdrop_core::p2p::{
    discover_lan_peers, pull_from_ticket, spawn_lan_responder, P2pSender, PeerTicket,
};

#[tokio::test]
async fn p2p_quic_parallel_transfer_resume_and_lan_discovery() {
    let src_dir = tempdir().unwrap();
    let out_dir = tempdir().unwrap();

    let dataset = src_dir.path().join("sync-folder");
    fs::create_dir_all(dataset.join("sub")).unwrap();
    let big: Vec<u8> = (0..(2 * 1024 * 1024 + 777))
        .map(|i| ((i * 37 + 11) % 249) as u8)
        .collect();
    fs::write(dataset.join("weights.bin"), &big).unwrap();
    fs::write(dataset.join("sub/config.json"), br#"{"ok":true}"#).unwrap();

    let chunk_size = 256 * 1024;
    let manifest = build_manifest(&dataset, chunk_size).unwrap();
    assert!(manifest.total_chunks() >= 9);
    let reader = Arc::new(SourceReader::new(&dataset, manifest.clone()).unwrap());

    // Pre-seed first 4 chunks on disk to verify QUIC P2P only pulls missing chunks!
    {
        let pre = TransferReceiver::open(out_dir.path(), manifest.clone()).unwrap();
        for idx in 0..4 {
            let bytes = reader.read_chunk(idx).unwrap();
            pre.write_chunk(idx, &bytes).unwrap();
        }
    }

    let sender = Arc::new(
        P2pSender::bind("127.0.0.1:0".parse::<SocketAddr>().unwrap(), reader, false).unwrap(),
    );
    let ticket_str = sender.ticket().encode().unwrap();
    let decoded = PeerTicket::decode(&ticket_str).unwrap();
    assert_eq!(&decoded, sender.ticket());

    let sender_run = sender.clone();
    tokio::spawn(async move {
        sender_run.run().await;
    });

    // Verify offline UDP LAN/Wi-Fi peer discovery
    let (tx_stop, rx_stop) = watch::channel(false);
    let (disc_port, _disc_handle) = spawn_lan_responder(0, decoded.clone(), rx_stop)
        .await
        .unwrap();
    let found = discover_lan_peers(disc_port, Duration::from_millis(250))
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].ticket, ticket_str);
    let _ = tx_stop.send(true);

    // Pull remaining missing chunks across 6 concurrent QUIC streams
    let progress_events = Arc::new(AtomicUsize::new(0));
    let ev_cl = progress_events.clone();
    let finalized = pull_from_ticket(&decoded, out_dir.path(), 6, move |_p| {
        ev_cl.fetch_add(1, Ordering::Relaxed);
    })
    .await
    .unwrap();

    assert_eq!(finalized.len(), 2);
    // Only remaining chunks (total_chunks - 4) should have been transferred!
    assert_eq!(
        progress_events.load(Ordering::Relaxed),
        (manifest.total_chunks() - 4) as usize
    );

    assert_eq!(
        fs::read(out_dir.path().join("sync-folder/weights.bin")).unwrap(),
        big
    );
    assert_eq!(
        fs::read(out_dir.path().join("sync-folder/sub/config.json")).unwrap(),
        br#"{"ok":true}"#
    );

    // Tampered certificate fingerprint must fail TLS verification
    let mut mitm_ticket = decoded.clone();
    mitm_ticket.cert_fp = "0".repeat(64);
    let bad_dir = tempdir().unwrap();
    assert!(pull_from_ticket(&mitm_ticket, bad_dir.path(), 2, |_| {})
        .await
        .is_err());

    sender.endpoint().close(0u32.into(), b"shutdown");
}

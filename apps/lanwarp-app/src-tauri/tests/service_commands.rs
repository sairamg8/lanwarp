use std::fs;
use std::net::{Ipv4Addr, UdpSocket};
use std::sync::{Arc, Mutex};

use lanwarp_app_lib::service::{AppService, PullProgressEvent};
use tempfile::tempdir;

fn reserve_udp_port() -> u16 {
    let sock = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    sock.local_addr().unwrap().port()
}

fn loopback_url(share_url: &str) -> (String, String) {
    let (base, token) = share_url.split_once("/s/").unwrap();
    let port = base.rsplit(':').next().unwrap();
    (format!("http://127.0.0.1:{port}"), token.to_string())
}

#[tokio::test]
async fn start_share_runs_wifi_and_p2p_and_renders_svg_qr() {
    let src_dir = tempdir().unwrap();
    let dst_dir = tempdir().unwrap();
    let file_path = src_dir.path().join("archive.bin");
    let payload: Vec<u8> = (0..(1024 * 1024))
        .map(|i| ((i * 31 + 17) % 251) as u8)
        .collect();
    fs::write(&file_path, &payload).unwrap();

    let disc_port = reserve_udp_port();
    let svc = AppService::with_options(Ipv4Addr::LOCALHOST, disc_port, false);
    let share = svc
        .start_share(vec![file_path.to_string_lossy().into_owned()])
        .await
        .unwrap();

    assert!(share.qr_svg.trim_start().starts_with("<svg"));
    assert!(share.qr_svg.trim_end().ends_with("</svg>"));
    assert!(share.ticket.starts_with("lw1:"));
    assert_eq!(share.pin.len(), 4);
    assert!(share.pin.chars().all(|c| c.is_ascii_digit()));
    assert!(!share.short_urls[0].contains("/s/"));
    assert_eq!(share.root_name, "archive.bin");
    assert_eq!(share.total_bytes, payload.len() as u64);
    assert_eq!(share.file_count, 1);

    let (base, token) = loopback_url(&share.urls[0]);
    let client = reqwest::Client::new();
    let info_res = client
        .get(format!("{base}/api/{token}/info"))
        .send()
        .await
        .unwrap();
    assert!(info_res.status().is_success());
    let info_json: serde_json::Value = info_res.json().await.unwrap();
    assert_eq!(info_json["mode"], "share");

    let events: Arc<Mutex<Vec<PullProgressEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let ev_cl = events.clone();
    let pulled = svc
        .pull_peer(
            share.ticket.clone(),
            dst_dir.path().to_string_lossy().into_owned(),
            Some(4),
            move |e| ev_cl.lock().unwrap().push(e),
        )
        .await
        .unwrap();

    assert_eq!(pulled.files.len(), 1);
    assert_eq!(fs::read(&pulled.files[0]).unwrap(), payload);
    assert!(events
        .lock()
        .unwrap()
        .iter()
        .any(|e| e.status == "completed"));

    svc.stop_session().await;
}

#[tokio::test]
async fn start_receive_serves_dropzone_and_accepts_qr() {
    let out_dir = tempdir().unwrap();
    let svc = AppService::with_options(Ipv4Addr::LOCALHOST, reserve_udp_port(), false);

    let rx = svc
        .start_receive(out_dir.path().to_string_lossy().into_owned())
        .await
        .unwrap();
    assert!(rx.qr_svg.trim_start().starts_with("<svg"));
    assert!(!rx.urls.is_empty());
    assert_eq!(rx.pin.len(), 4);
    assert!(!rx.short_urls[0].contains("/s/"));

    let (base, token) = loopback_url(&rx.urls[0]);
    let res = reqwest::get(format!("{base}/s/{token}")).await.unwrap();
    assert!(res.status().is_success());
    svc.stop_session().await;
}

#[tokio::test]
async fn scan_peers_discovers_active_share_session() {
    let src_dir = tempdir().unwrap();
    let file_path = src_dir.path().join("photo.jpg");
    fs::write(&file_path, b"lanwarp-discovery-payload").unwrap();

    let svc = AppService::with_options(Ipv4Addr::LOCALHOST, reserve_udp_port(), false);
    let share = svc
        .start_share(vec![file_path.to_string_lossy().into_owned()])
        .await
        .unwrap();

    let peers = svc.scan_peers(Some(350), None).await.unwrap();
    assert!(
        peers
            .iter()
            .any(|p| p.ticket == share.ticket && p.root_name == "photo.jpg"),
        "expected active share session in radar results: {peers:?}"
    );
    svc.stop_session().await;
}

#[tokio::test]
async fn start_share_accepts_multiple_files_and_folders() {
    let base = tempdir().unwrap();
    let f1 = base.path().join("a.txt");
    let dir = base.path().join("docs");
    fs::create_dir_all(&dir).unwrap();
    fs::write(&f1, b"alpha").unwrap();
    fs::write(dir.join("b.txt"), b"beta").unwrap();

    let svc = AppService::with_options(Ipv4Addr::LOCALHOST, reserve_udp_port(), false);
    let share = svc
        .start_share(vec![
            f1.to_string_lossy().into_owned(),
            dir.to_string_lossy().into_owned(),
        ])
        .await
        .unwrap();
    assert_eq!(share.file_count, 2);
    assert_eq!(share.total_bytes, 9);
    assert_eq!(share.root_name, "LanWarp-2-items");
    svc.stop_session().await;
}

#[tokio::test]
async fn start_browse_serves_xplore_roots_and_list() {
    let base = tempdir().unwrap();
    fs::write(base.path().join("sample.txt"), b"hi").unwrap();

    let svc = AppService::with_options(Ipv4Addr::LOCALHOST, reserve_udp_port(), false);
    let br = svc
        .start_browse(
            Some(vec![lanwarp_app_lib::types::BrowseRootInput {
                id: "t1".into(),
                label: "Temp".into(),
                path: base.path().to_string_lossy().into_owned(),
            }]),
            false,
        )
        .await
        .unwrap();
    assert!(br.qr_svg.trim_start().starts_with("<svg"));
    assert_eq!(br.roots.len(), 1);
    assert_eq!(br.pin.len(), 4);
    assert!(!br.short_urls[0].contains("/s/"));

    let (base_url, token) = loopback_url(&br.urls[0]);
    let list: serde_json::Value = reqwest::get(format!("{base_url}/api/{token}/fs/list?root=t1"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list["entries"][0]["name"], "sample.txt");
    svc.stop_session().await;
}

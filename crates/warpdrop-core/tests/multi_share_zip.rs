use std::fs;
use std::net::SocketAddr;
use std::sync::Arc;

use reqwest::{header, StatusCode};
use tempfile::tempdir;
use warpdrop_core::core::{build_manifest_multi, SourceReader};
use warpdrop_core::wifi::upload_handlers::{UploadCompleteResponse, UploadInitResponse};
use warpdrop_core::wifi::{generate_token, WifiMode, WifiServer};

#[tokio::test]
async fn multi_item_share_serves_streaming_zip_and_nested_upload() {
    let base = tempdir().unwrap();
    let single_file = base.path().join("notes.txt");
    fs::write(&single_file, b"hello warpdrop multi-item").unwrap();

    let folder = base.path().join("album");
    fs::create_dir_all(folder.join("sub")).unwrap();
    fs::write(folder.join("cover.bin"), vec![1u8; 4096]).unwrap();
    fs::write(folder.join("sub/track.bin"), vec![2u8; 8192]).unwrap();

    let sources = vec![single_file.clone(), folder.clone()];
    let (manifest, disk_paths) = build_manifest_multi(&sources, 1024 * 1024).unwrap();
    assert!(manifest.is_dir);
    assert_eq!(manifest.files.len(), 3);
    assert_eq!(manifest.root_name, "WarpDrop-2-items");

    let reader = Arc::new(SourceReader::from_paths(disk_paths, manifest).unwrap());
    let token = generate_token();
    let server = WifiServer::bind(
        "127.0.0.1:0".parse::<SocketAddr>().unwrap(),
        token.clone(),
        WifiMode::Share {
            reader,
            source_root: single_file,
        },
    )
    .await
    .unwrap();
    let addr = server.local_addr();
    tokio::spawn(async move {
        let _ = server.run().await;
    });

    let client = reqwest::Client::new();

    // Download ALL as streaming ZIP
    let zip_all = client
        .get(format!("http://{addr}/api/{token}/archive"))
        .send()
        .await
        .unwrap();
    assert_eq!(zip_all.status(), StatusCode::OK);
    assert_eq!(
        zip_all.headers().get(header::CONTENT_TYPE).unwrap(),
        "application/zip"
    );
    let bytes = zip_all.bytes().await.unwrap();
    assert_eq!(&bytes[0..4], b"PK\x03\x04");
    assert!(bytes.windows(9).any(|w| w == b"notes.txt"));
    assert!(bytes.windows(15).any(|w| w == b"album/cover.bin"));
    assert!(bytes.windows(19).any(|w| w == b"album/sub/track.bin"));

    // Download selected folder prefix via POST form
    let zip_sub = client
        .post(format!("http://{addr}/api/{token}/archive"))
        .form(&[("prefix", "album/sub")])
        .send()
        .await
        .unwrap();
    assert_eq!(zip_sub.status(), StatusCode::OK);
    let sub_bytes = zip_sub.bytes().await.unwrap();
    assert!(sub_bytes.windows(13).any(|w| w == b"sub/track.bin"));
    assert!(!sub_bytes.windows(9).any(|w| w == b"notes.txt"));

    // Verify nested folder upload preserves subdirectory hierarchy
    let out_dir = tempdir().unwrap();
    let rx_token = generate_token();
    let rx_server = WifiServer::bind(
        "127.0.0.1:0".parse::<SocketAddr>().unwrap(),
        rx_token.clone(),
        WifiMode::receive(out_dir.path().to_path_buf()),
    )
    .await
    .unwrap();
    let rx_addr = rx_server.local_addr();
    tokio::spawn(async move {
        let _ = rx_server.run().await;
    });

    let payload = b"nested folder upload bytes".to_vec();
    let init: UploadInitResponse = client
        .post(format!("http://{rx_addr}/api/{rx_token}/upload/init"))
        .json(&serde_json::json!({
            "filename": "trip/day1/photo.jpg",
            "size": payload.len(),
            "last_modified": 1u64
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let put = client
        .put(format!(
            "http://{rx_addr}/api/{rx_token}/upload/{}/chunk/0",
            init.upload_id
        ))
        .body(payload.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(put.status(), StatusCode::NO_CONTENT);
    let fin: UploadCompleteResponse = client
        .post(format!(
            "http://{rx_addr}/api/{rx_token}/upload/{}/complete",
            init.upload_id
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(fin.filename, "trip/day1/photo.jpg");
    assert_eq!(
        fs::read(out_dir.path().join("trip/day1/photo.jpg")).unwrap(),
        payload
    );
}

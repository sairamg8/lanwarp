use std::fs;
use std::net::SocketAddr;
use std::sync::Arc;

use reqwest::{header, StatusCode};
use tempfile::tempdir;
use warpdrop_core::core::{build_manifest, SourceReader};
use warpdrop_core::wifi::upload_handlers::{UploadCompleteResponse, UploadInitResponse};
use warpdrop_core::wifi::{
    generate_token, render_svg_qr, render_terminal_qr, WifiMode, WifiServer,
};

#[tokio::test]
async fn wifi_share_enforces_token_and_supports_http_range_and_chunk_api() {
    let dir = tempdir().unwrap();
    let file_path = dir.path().join("movie.bin");
    let payload: Vec<u8> = (0..(900 * 1024)).map(|i| (i % 251) as u8).collect();
    fs::write(&file_path, &payload).unwrap();

    let manifest = build_manifest(&file_path, 256 * 1024).unwrap();
    let reader = Arc::new(SourceReader::new(&file_path, manifest.clone()).unwrap());
    let token = generate_token();

    let server = WifiServer::bind(
        "127.0.0.1:0".parse::<SocketAddr>().unwrap(),
        token.clone(),
        WifiMode::Share {
            reader,
            source_root: file_path.clone(),
        },
    )
    .await
    .unwrap();

    let addr = server.local_addr();
    let qr = render_terminal_qr(&server.share_urls()[0]).unwrap();
    assert!(!qr.is_empty());
    let qr_svg = render_svg_qr(&server.share_urls()[0]).unwrap();
    assert!(qr_svg.trim_start().starts_with("<svg"));
    assert!(qr_svg.trim_end().ends_with("</svg>"));

    tokio::spawn(async move {
        let _ = server.run().await;
    });

    let client = reqwest::Client::new();

    // Wrong token must return 403 Forbidden
    let bad = client
        .get(format!("http://{addr}/api/wrongtoken/info"))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), StatusCode::FORBIDDEN);

    // HTTP 206 Partial Content byte-range slice
    let range_res = client
        .get(format!("http://{addr}/api/{token}/file/0"))
        .header(header::RANGE, "bytes=1000-4999")
        .send()
        .await
        .unwrap();
    assert_eq!(range_res.status(), StatusCode::PARTIAL_CONTENT);
    let partial = range_res.bytes().await.unwrap();
    assert_eq!(&partial[..], &payload[1000..=4999]);

    // Raw verified chunk download endpoint
    let chunk_res = client
        .get(format!("http://{addr}/api/{token}/chunk/1"))
        .send()
        .await
        .unwrap();
    assert_eq!(chunk_res.status(), StatusCode::OK);
    let hdr_hash = chunk_res
        .headers()
        .get("x-chunk-hash")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert_eq!(hdr_hash, manifest.chunks[1].hash);
    let chunk_bytes = chunk_res.bytes().await.unwrap();
    assert_eq!(&chunk_bytes[..], &payload[256 * 1024..512 * 1024]);
}

#[tokio::test]
async fn wifi_receive_supports_parallel_chunk_upload_and_resume() {
    let out_dir = tempdir().unwrap();
    let token = generate_token();
    let chunk_size = 128 * 1024u32;

    let server = WifiServer::bind(
        "127.0.0.1:0".parse::<SocketAddr>().unwrap(),
        token.clone(),
        WifiMode::Receive {
            output_dir: out_dir.path().to_path_buf(),
            chunk_size,
        },
    )
    .await
    .unwrap();
    let addr = server.local_addr();
    tokio::spawn(async move {
        let _ = server.run().await;
    });

    let payload: Vec<u8> = (0..(550 * 1024))
        .map(|i| ((i * 19 + 7) % 253) as u8)
        .collect();
    let expected_hash = blake3::hash(&payload).to_hex().to_string();
    let client = reqwest::Client::new();

    // First session: init and upload only chunks 0, 2, 4 (simulate Wi-Fi disconnect)
    let init1: UploadInitResponse = client
        .post(format!("http://{addr}/api/{token}/upload/init"))
        .json(&serde_json::json!({
            "filename": "phone-capture.mp4",
            "size": payload.len(),
            "last_modified": 1700000000u64
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(init1.total_chunks, 5);
    assert_eq!(init1.missing_chunks, vec![0, 1, 2, 3, 4]);

    for idx in [0u32, 2, 4] {
        let start = (idx * chunk_size) as usize;
        let end = payload.len().min(start + chunk_size as usize);
        let r = client
            .put(format!(
                "http://{addr}/api/{token}/upload/{}/chunk/{idx}",
                init1.upload_id
            ))
            .body(payload[start..end].to_vec())
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::NO_CONTENT);
    }

    // Re-init after reconnect: server must report only chunks [1, 3] missing!
    let init2: UploadInitResponse = client
        .post(format!("http://{addr}/api/{token}/upload/init"))
        .json(&serde_json::json!({
            "filename": "phone-capture.mp4",
            "size": payload.len(),
            "last_modified": 1700000000u64
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(init2.upload_id, init1.upload_id);
    assert_eq!(init2.missing_chunks, vec![1, 3]);

    for idx in init2.missing_chunks {
        let start = (idx * chunk_size) as usize;
        let end = payload.len().min(start + chunk_size as usize);
        let r = client
            .put(format!(
                "http://{addr}/api/{token}/upload/{}/chunk/{idx}",
                init2.upload_id
            ))
            .body(payload[start..end].to_vec())
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::NO_CONTENT);
    }

    let fin: UploadCompleteResponse = client
        .post(format!(
            "http://{addr}/api/{token}/upload/{}/complete",
            init2.upload_id
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    assert_eq!(fin.blake3, expected_hash);
    assert_eq!(
        fs::read(out_dir.path().join("phone-capture.mp4")).unwrap(),
        payload
    );
}

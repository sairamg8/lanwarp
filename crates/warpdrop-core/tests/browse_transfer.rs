use std::fs;
use std::net::SocketAddr;

use reqwest::{header, StatusCode};
use tempfile::tempdir;
use warpdrop_core::wifi::upload_handlers::UploadInitResponse;
use warpdrop_core::wifi::{generate_token, BrowseRoot, WifiMode, WifiServer};

async fn spawn_browse(root_dir: &std::path::Path, read_only: bool) -> (SocketAddr, String) {
    let token = generate_token();
    let roots = vec![BrowseRoot {
        id: "main".into(),
        label: "Test Storage".into(),
        path: root_dir.to_path_buf(),
    }];
    let server = WifiServer::bind(
        "127.0.0.1:0".parse::<SocketAddr>().unwrap(),
        token.clone(),
        WifiMode::browse(roots, read_only),
    )
    .await
    .unwrap();
    let addr = server.local_addr();
    tokio::spawn(async move {
        let _ = server.run().await;
    });
    (addr, token)
}

#[tokio::test]
async fn browse_mode_supports_xplore_crud_range_zip_and_upload() {
    let dir = tempdir().unwrap();
    fs::create_dir_all(dir.path().join("Movies")).unwrap();
    fs::write(dir.path().join("Movies/clip.mp4"), b"0123456789abcdef").unwrap();
    fs::write(dir.path().join(".hidden"), b"secret").unwrap();
    fs::write(dir.path().join("readme.txt"), b"hello").unwrap();

    let (addr, token) = spawn_browse(dir.path(), false).await;
    let client = reqwest::Client::new();

    // Roots endpoint
    let roots: serde_json::Value = client
        .get(format!("http://{addr}/api/{token}/fs/roots"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(roots[0]["id"], "main");

    // List hides dotfiles by default, reveals with hidden=1
    let list_def: serde_json::Value = client
        .get(format!("http://{addr}/api/{token}/fs/list?root=main"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list_def["entries"].as_array().unwrap().len(), 2);
    assert_eq!(list_def["entries"][0]["name"], "Movies");

    let list_hid: serde_json::Value = client
        .get(format!(
            "http://{addr}/api/{token}/fs/list?root=main&hidden=1"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list_hid["entries"].as_array().unwrap().len(), 3);

    // HTTP 206 Range streaming
    let range = client
        .get(format!(
            "http://{addr}/api/{token}/fs/file?root=main&path=Movies/clip.mp4&inline=1"
        ))
        .header(header::RANGE, "bytes=4-9")
        .send()
        .await
        .unwrap();
    assert_eq!(range.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        range.headers().get(header::CONTENT_TYPE).unwrap(),
        "video/mp4"
    );
    assert_eq!(&range.bytes().await.unwrap()[..], b"456789");

    // Multi-item (folder + file) ZIP archive
    let zip = client
        .post(format!("http://{addr}/api/{token}/fs/archive"))
        .form(&[("root", "main"), ("paths", "Movies\nreadme.txt")])
        .send()
        .await
        .unwrap();
    assert_eq!(zip.status(), StatusCode::OK);
    let zbytes = zip.bytes().await.unwrap();
    assert_eq!(&zbytes[0..4], b"PK\x03\x04");
    assert!(zbytes.windows(15).any(|w| w == b"Movies/clip.mp4"));
    assert!(zbytes.windows(10).any(|w| w == b"readme.txt"));

    // Traversal rejected
    let trav = client
        .get(format!(
            "http://{addr}/api/{token}/fs/file?root=main&path=../../etc/passwd"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(trav.status(), StatusCode::BAD_REQUEST);

    // mkdir -> nested upload -> rename -> delete
    let mk = client
        .post(format!("http://{addr}/api/{token}/fs/mkdir"))
        .json(&serde_json::json!({ "root": "main", "path": "", "name": "Inbox" }))
        .send()
        .await
        .unwrap();
    assert_eq!(mk.status(), StatusCode::CREATED);

    let init: UploadInitResponse = client
        .post(format!("http://{addr}/api/{token}/fs/upload/init"))
        .json(&serde_json::json!({
            "root": "main",
            "dir": "Inbox",
            "filename": "sub/note.txt",
            "size": 5
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    client
        .put(format!(
            "http://{addr}/api/{token}/upload/{}/chunk/0",
            init.upload_id
        ))
        .body(b"notes".to_vec())
        .send()
        .await
        .unwrap();
    client
        .post(format!(
            "http://{addr}/api/{token}/upload/{}/complete",
            init.upload_id
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(
        fs::read(dir.path().join("Inbox/sub/note.txt")).unwrap(),
        b"notes"
    );

    let ren = client
        .post(format!("http://{addr}/api/{token}/fs/rename"))
        .json(&serde_json::json!({ "root": "main", "path": "Inbox", "new_name": "Saved" }))
        .send()
        .await
        .unwrap();
    assert_eq!(ren.status(), StatusCode::NO_CONTENT);
    assert!(dir.path().join("Saved/sub/note.txt").exists());

    let del = client
        .post(format!("http://{addr}/api/{token}/fs/delete"))
        .json(&serde_json::json!({ "root": "main", "paths": ["Saved"] }))
        .send()
        .await
        .unwrap();
    assert_eq!(del.status(), StatusCode::NO_CONTENT);
    assert!(!dir.path().join("Saved").exists());
}

#[tokio::test]
async fn browse_mode_blocks_writes_when_read_only() {
    let dir = tempdir().unwrap();
    let (addr, token) = spawn_browse(dir.path(), true).await;
    let client = reqwest::Client::new();

    let mk = client
        .post(format!("http://{addr}/api/{token}/fs/mkdir"))
        .json(&serde_json::json!({ "root": "main", "path": "", "name": "Nope" }))
        .send()
        .await
        .unwrap();
    assert_eq!(mk.status(), StatusCode::FORBIDDEN);
}

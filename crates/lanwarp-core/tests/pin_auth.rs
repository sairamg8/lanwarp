use std::net::{Ipv4Addr, SocketAddr};

use lanwarp_core::wifi::{generate_token, WifiMode, WifiServer};
use reqwest::StatusCode;
use tempfile::tempdir;

#[tokio::test]
async fn short_url_pin_auth_enforces_lockout_and_redirects_to_token() {
    let out_dir = tempdir().unwrap();
    let token = generate_token();
    let server = WifiServer::bind(
        "127.0.0.1:0".parse::<SocketAddr>().unwrap(),
        token.clone(),
        WifiMode::receive(out_dir.path().to_path_buf()),
    )
    .await
    .unwrap();
    let addr = server.local_addr();
    let pin = server.pin().to_string();
    assert_eq!(pin.len(), 4);
    assert!(pin.chars().all(|c| c.is_ascii_digit()));
    assert!(!server.short_urls()[0].contains("/s/"));

    tokio::spawn(async move {
        let _ = server.run().await;
    });

    let client = reqwest::Client::new();
    let page = client.get(format!("http://{addr}/")).send().await.unwrap();
    assert_eq!(page.status(), StatusCode::OK);
    let html = page.text().await.unwrap();
    assert!(html.contains("/auth/pin"));

    let wrong = if pin == "0000" { "9999" } else { "0000" };
    for _ in 0..4 {
        let r = client
            .post(format!("http://{addr}/auth/pin"))
            .json(&serde_json::json!({ "pin": wrong }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::FORBIDDEN);
    }

    let r5 = client
        .post(format!("http://{addr}/auth/pin"))
        .json(&serde_json::json!({ "pin": wrong }))
        .send()
        .await
        .unwrap();
    assert_eq!(r5.status(), StatusCode::TOO_MANY_REQUESTS);
    let r_locked = client
        .post(format!("http://{addr}/auth/pin"))
        .json(&serde_json::json!({ "pin": pin }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_locked.status(), StatusCode::TOO_MANY_REQUESTS);

    let server2 = WifiServer::bind(
        "127.0.0.1:0".parse::<SocketAddr>().unwrap(),
        token.clone(),
        WifiMode::receive(out_dir.path().to_path_buf()),
    )
    .await
    .unwrap();
    let addr2 = server2.local_addr();
    let pin2 = server2.pin().to_string();
    tokio::spawn(async move {
        let _ = server2.run().await;
    });

    let ok_res = client
        .post(format!("http://{addr2}/auth/pin"))
        .json(&serde_json::json!({ "pin": pin2 }))
        .send()
        .await
        .unwrap();
    assert_eq!(ok_res.status(), StatusCode::OK);
    let json: serde_json::Value = ok_res.json().await.unwrap();
    let redirect = json["redirect"].as_str().unwrap();
    assert_eq!(redirect, format!("/s/{token}"));
    let ui = client
        .get(format!("http://{addr2}{redirect}"))
        .send()
        .await
        .unwrap();
    assert_eq!(ui.status(), StatusCode::OK);
}

#[tokio::test]
async fn bind_preferred_uses_requested_port_and_falls_back_when_busy() {
    let dir = tempdir().unwrap();
    let first = WifiServer::bind_preferred(
        Ipv4Addr::LOCALHOST,
        0,
        generate_token(),
        WifiMode::receive(dir.path().to_path_buf()),
    )
    .await
    .unwrap();
    let busy_port = first.local_addr().port();

    let second = WifiServer::bind_preferred(
        Ipv4Addr::LOCALHOST,
        busy_port,
        generate_token(),
        WifiMode::receive(dir.path().to_path_buf()),
    )
    .await
    .unwrap();
    assert_ne!(second.local_addr().port(), busy_port);
    assert!(second.local_addr().port() > busy_port);
}

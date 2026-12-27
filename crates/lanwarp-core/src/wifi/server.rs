use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use axum::extract::{DefaultBodyLimit, Path as AxumPath, State};
use axum::http::{header, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::Router;
use tokio::net::TcpListener;
use tokio::sync::Mutex;

use crate::core::{SourceReader, DEFAULT_CHUNK_SIZE};
use crate::wifi::browse_archive::{fs_archive_get, fs_archive_post};
use crate::wifi::browse_handlers::{fs_file, fs_list, fs_roots};
use crate::wifi::browse_roots::BrowseRoot;
use crate::wifi::browse_write::{fs_delete, fs_mkdir, fs_rename, fs_upload_init};
use crate::wifi::netinfo::{detect_lan_ips, token_matches};
use crate::wifi::pin_auth::{generate_pin, serve_pin_page, verify_pin_post, PinGate};
use crate::wifi::share_handlers::{
    download_archive_get, download_archive_post, download_chunk, download_file, session_info,
};
use crate::wifi::upload_handlers::{complete_upload, init_upload, put_upload_chunk, ActiveUpload};

pub const DEFAULT_WIFI_PORT: u16 = 8080;

const INDEX_HTML: &str = include_str!("../../web/index.html");
const STYLE_CSS: &str = include_str!("../../web/style.css");
const APP_JS: &str = include_str!("../../web/app.js");
const SHARE_JS: &str = include_str!("../../web/share.js");
const UPLOAD_JS: &str = include_str!("../../web/upload.js");
const BROWSE_JS: &str = include_str!("../../web/browse.js");

#[derive(Clone)]
pub enum WifiMode {
    Share {
        reader: Arc<SourceReader>,
        source_root: PathBuf,
    },
    Receive {
        output_dir: PathBuf,
        chunk_size: u32,
    },
    Browse {
        roots: Vec<BrowseRoot>,
        read_only: bool,
        chunk_size: u32,
    },
}

impl WifiMode {
    pub fn receive(output_dir: PathBuf) -> Self {
        Self::Receive {
            output_dir,
            chunk_size: DEFAULT_CHUNK_SIZE,
        }
    }

    pub fn browse(roots: Vec<BrowseRoot>, read_only: bool) -> Self {
        Self::Browse {
            roots,
            read_only,
            chunk_size: DEFAULT_CHUNK_SIZE,
        }
    }
}

#[derive(Clone)]
pub struct AppState {
    pub token: String,
    pub pin_gate: PinGate,
    pub mode: WifiMode,
    pub uploads: Arc<Mutex<HashMap<String, Arc<ActiveUpload>>>>,
}

impl AppState {
    pub fn verify_token(&self, candidate: &str) -> Result<(), (StatusCode, &'static str)> {
        if token_matches(&self.token, candidate) {
            Ok(())
        } else {
            Err((StatusCode::FORBIDDEN, "invalid capability token"))
        }
    }
}

pub struct WifiServer {
    local_addr: SocketAddr,
    token: String,
    pin: String,
    listener: TcpListener,
    router: Router,
}

impl WifiServer {
    pub async fn bind(bind_addr: SocketAddr, token: String, mode: WifiMode) -> Result<Self> {
        let listener = TcpListener::bind(bind_addr).await?;
        Self::from_listener(listener, token, mode)
    }

    /// Tries `preferred_port..=preferred_port+10` when non-zero, falling back to an OS port if busy.
    pub async fn bind_preferred(
        bind_ip: Ipv4Addr,
        preferred_port: u16,
        token: String,
        mode: WifiMode,
    ) -> Result<Self> {
        let listener = if preferred_port == 0 {
            TcpListener::bind((bind_ip, 0)).await?
        } else {
            let mut bound = None;
            let mut last_err = None;
            for port in preferred_port..=preferred_port.saturating_add(10) {
                match TcpListener::bind((bind_ip, port)).await {
                    Ok(l) => {
                        bound = Some(l);
                        break;
                    }
                    Err(err) if err.kind() == ErrorKind::AddrInUse => {
                        last_err = Some(err);
                    }
                    Err(err) => return Err(err.into()),
                }
            }
            match bound {
                Some(l) => l,
                None => match TcpListener::bind((bind_ip, 0)).await {
                    Ok(l) => l,
                    Err(_) => {
                        return Err(last_err.expect("at least one bind attempt failed").into())
                    }
                },
            }
        };
        Self::from_listener(listener, token, mode)
    }

    fn from_listener(listener: TcpListener, token: String, mode: WifiMode) -> Result<Self> {
        let max_body = match &mode {
            WifiMode::Share { reader, .. } => (reader.manifest().chunk_size as usize) + 1024 * 1024,
            WifiMode::Receive { chunk_size, .. } | WifiMode::Browse { chunk_size, .. } => {
                (*chunk_size as usize) + 1024 * 1024
            }
        };

        let pin = generate_pin();
        let state = AppState {
            token: token.clone(),
            pin_gate: PinGate::new(pin.clone()),
            mode,
            uploads: Arc::new(Mutex::new(HashMap::new())),
        };

        let router = Router::new()
            .route("/", get(serve_pin_page))
            .route("/auth/pin", post(verify_pin_post))
            .route("/s/:token", get(serve_index))
            .route(
                "/assets/style.css",
                get(|| async { serve_static("text/css; charset=utf-8", STYLE_CSS) }),
            )
            .route(
                "/assets/app.js",
                get(|| async { serve_static("application/javascript; charset=utf-8", APP_JS) }),
            )
            .route(
                "/assets/share.js",
                get(|| async { serve_static("application/javascript; charset=utf-8", SHARE_JS) }),
            )
            .route(
                "/assets/upload.js",
                get(|| async { serve_static("application/javascript; charset=utf-8", UPLOAD_JS) }),
            )
            .route(
                "/assets/browse.js",
                get(|| async { serve_static("application/javascript; charset=utf-8", BROWSE_JS) }),
            )
            .route("/api/:token/info", get(session_info))
            .route("/api/:token/chunk/:index", get(download_chunk))
            .route("/api/:token/file/:file_index", get(download_file))
            .route(
                "/api/:token/archive",
                get(download_archive_get).post(download_archive_post),
            )
            .route("/api/:token/upload/init", post(init_upload))
            .route("/api/:token/upload/:id/chunk/:index", put(put_upload_chunk))
            .route("/api/:token/upload/:id/complete", post(complete_upload))
            .route("/api/:token/fs/roots", get(fs_roots))
            .route("/api/:token/fs/list", get(fs_list))
            .route("/api/:token/fs/file", get(fs_file))
            .route(
                "/api/:token/fs/archive",
                get(fs_archive_get).post(fs_archive_post),
            )
            .route("/api/:token/fs/upload/init", post(fs_upload_init))
            .route("/api/:token/fs/mkdir", post(fs_mkdir))
            .route("/api/:token/fs/rename", post(fs_rename))
            .route("/api/:token/fs/delete", post(fs_delete))
            .layer(DefaultBodyLimit::max(max_body.max(16 * 1024 * 1024)))
            .with_state(state);

        let local_addr = listener.local_addr()?;
        Ok(Self {
            local_addr,
            token,
            pin,
            listener,
            router,
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn pin(&self) -> &str {
        &self.pin
    }

    /// Returns short manual-typing URLs (without token) across detected LAN interfaces.
    pub fn short_urls(&self) -> Vec<String> {
        let port = self.local_addr.port();
        let ifaces = detect_lan_ips();
        if ifaces.is_empty() {
            return vec![format!("http://127.0.0.1:{port}")];
        }
        ifaces
            .into_iter()
            .map(|i| format!("http://{}:{port}", i.ip))
            .collect()
    }

    /// Returns candidate browser URLs across detected Wi-Fi, hotspot, and wired LAN interfaces.
    pub fn share_urls(&self) -> Vec<String> {
        let port = self.local_addr.port();
        let ifaces = detect_lan_ips();
        if ifaces.is_empty() {
            return vec![format!("http://127.0.0.1:{port}/s/{}", self.token)];
        }
        ifaces
            .into_iter()
            .map(|i| format!("http://{}:{port}/s/{}", i.ip, self.token))
            .collect()
    }

    pub async fn run(self) -> Result<()> {
        axum::serve(self.listener, self.router).await?;
        Ok(())
    }
}

async fn serve_index(
    State(state): State<AppState>,
    AxumPath(token): AxumPath<String>,
) -> Result<Html<String>, (StatusCode, &'static str)> {
    state.verify_token(&token)?;
    Ok(Html(INDEX_HTML.replace("__LANWARP_TOKEN__", &state.token)))
}

fn serve_static(content_type: &'static str, body: &'static str) -> Response {
    ([(header::CONTENT_TYPE, content_type)], body).into_response()
}

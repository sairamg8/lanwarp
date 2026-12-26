use std::collections::HashMap;
use std::net::SocketAddr;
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
use crate::wifi::netinfo::{detect_lan_ips, token_matches};
use crate::wifi::share_handlers::{download_chunk, download_file, session_info};
use crate::wifi::upload_handlers::{complete_upload, init_upload, put_upload_chunk, ActiveUpload};

const INDEX_HTML: &str = include_str!("../../web/index.html");
const STYLE_CSS: &str = include_str!("../../web/style.css");
const APP_JS: &str = include_str!("../../web/app.js");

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
}

impl WifiMode {
    pub fn receive(output_dir: PathBuf) -> Self {
        Self::Receive {
            output_dir,
            chunk_size: DEFAULT_CHUNK_SIZE,
        }
    }
}

#[derive(Clone)]
pub struct AppState {
    pub token: String,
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
    listener: TcpListener,
    router: Router,
}

impl WifiServer {
    pub async fn bind(bind_addr: SocketAddr, token: String, mode: WifiMode) -> Result<Self> {
        let max_body = match &mode {
            WifiMode::Share { reader, .. } => (reader.manifest().chunk_size as usize) + 1024 * 1024,
            WifiMode::Receive { chunk_size, .. } => (*chunk_size as usize) + 1024 * 1024,
        };

        let state = AppState {
            token: token.clone(),
            mode,
            uploads: Arc::new(Mutex::new(HashMap::new())),
        };

        let router = Router::new()
            .route("/s/:token", get(serve_index))
            .route("/assets/style.css", get(serve_css))
            .route("/assets/app.js", get(serve_js))
            .route("/api/:token/info", get(session_info))
            .route("/api/:token/chunk/:index", get(download_chunk))
            .route("/api/:token/file/:file_index", get(download_file))
            .route("/api/:token/upload/init", post(init_upload))
            .route("/api/:token/upload/:id/chunk/:index", put(put_upload_chunk))
            .route("/api/:token/upload/:id/complete", post(complete_upload))
            .layer(DefaultBodyLimit::max(max_body.max(16 * 1024 * 1024)))
            .with_state(state);

        let listener = TcpListener::bind(bind_addr).await?;
        let local_addr = listener.local_addr()?;

        Ok(Self {
            local_addr,
            token,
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
    Ok(Html(INDEX_HTML.replace("__WARPDROP_TOKEN__", &state.token)))
}

async fn serve_css() -> Response {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        STYLE_CSS,
    )
        .into_response()
}

async fn serve_js() -> Response {
    (
        [(
            header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        APP_JS,
    )
        .into_response()
}

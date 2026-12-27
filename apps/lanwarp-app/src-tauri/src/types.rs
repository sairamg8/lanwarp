use lanwarp_core::wifi::BrowseRootStatus;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShareSessionInfo {
    pub qr_svg: String,
    pub urls: Vec<String>,
    pub short_urls: Vec<String>,
    pub pin: String,
    pub ticket: String,
    pub root_name: String,
    pub total_bytes: u64,
    pub file_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReceiveSessionInfo {
    pub qr_svg: String,
    pub urls: Vec<String>,
    pub short_urls: Vec<String>,
    pub pin: String,
    pub output_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowseRootInput {
    pub id: String,
    pub label: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowseSessionInfo {
    pub qr_svg: String,
    pub urls: Vec<String>,
    pub short_urls: Vec<String>,
    pub pin: String,
    pub roots: Vec<BrowseRootStatus>,
    pub read_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PullProgressEvent {
    pub completed_bytes: u64,
    pub total_bytes: u64,
    pub bytes_per_sec: f64,
    pub percent: f64,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PullResultInfo {
    pub files: Vec<String>,
}

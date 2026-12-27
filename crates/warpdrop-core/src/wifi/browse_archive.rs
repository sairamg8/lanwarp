use std::fs;
use std::path::{Path, PathBuf};

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::Form;
use serde::Deserialize;

use crate::wifi::browse_handlers::{browse_mode, resolve_in_root};
use crate::wifi::server::AppState;
use crate::wifi::zip_stream::{stream_zip_response, ZipInput};

#[derive(Debug, Deserialize)]
pub struct ArchiveParams {
    pub root: String,
    #[serde(default)]
    pub paths: String,
}

pub async fn fs_archive_get(
    State(state): State<AppState>,
    AxumPath(token): AxumPath<String>,
    Query(params): Query<ArchiveParams>,
) -> Result<Response, (StatusCode, String)> {
    fs_archive_impl(&state, &token, params).await
}

pub async fn fs_archive_post(
    State(state): State<AppState>,
    AxumPath(token): AxumPath<String>,
    Form(params): Form<ArchiveParams>,
) -> Result<Response, (StatusCode, String)> {
    fs_archive_impl(&state, &token, params).await
}

async fn fs_archive_impl(
    state: &AppState,
    token: &str,
    params: ArchiveParams,
) -> Result<Response, (StatusCode, String)> {
    state.verify_token(token).map_err(|(c, m)| (c, m.into()))?;
    let (roots, _, _) = browse_mode(state)?;
    let selected: Vec<String> = params
        .paths
        .split('\n')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if selected.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "select at least one file or folder".into(),
        ));
    }
    let mut targets = Vec::with_capacity(selected.len());
    for rel in &selected {
        let (_, disk, clean) = resolve_in_root(roots, &params.root, rel)?;
        targets.push((disk, clean));
    }
    let zip_name = if targets.len() == 1 {
        let n = Path::new(&targets[0].1)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("warpdrop");
        format!("{n}.zip")
    } else {
        format!("warpdrop-{}-items.zip", targets.len())
    };
    let entries = tokio::task::spawn_blocking(move || collect_zip_inputs(&targets))
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if entries.is_empty() {
        return Err((
            StatusCode::NOT_FOUND,
            "no regular files found in selection".into(),
        ));
    }
    Ok(stream_zip_response(&zip_name, entries))
}

fn collect_zip_inputs(targets: &[(PathBuf, String)]) -> Vec<ZipInput> {
    let mut out = Vec::new();
    for (disk, clean) in targets {
        let base_name = disk
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(clean.as_str())
            .to_string();
        if disk.is_file() {
            out.push(ZipInput {
                archive_path: base_name,
                disk_path: disk.clone(),
            });
        } else if disk.is_dir() {
            collect_dir_zip(disk, disk, &base_name, &mut out);
        }
    }
    out
}

fn collect_dir_zip(root: &Path, cur: &Path, prefix: &str, out: &mut Vec<ZipInput>) {
    let Ok(rd) = fs::read_dir(cur) else { return };
    for entry in rd.flatten() {
        let p = entry.path();
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_dir() {
            collect_dir_zip(root, &p, prefix, out);
        } else if ft.is_file() {
            if let Ok(sub) = p.strip_prefix(root) {
                let sub_s = sub.to_string_lossy().replace('\\', "/");
                out.push(ZipInput {
                    archive_path: format!("{prefix}/{sub_s}"),
                    disk_path: p,
                });
            }
        }
    }
}

use std::io::SeekFrom;
use std::path::{Path, PathBuf};

use axum::body::Body;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Form, Json};
use serde::{Deserialize, Serialize};
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

use crate::core::{sanitize_rel_path, TransferManifest};
use crate::wifi::browse_roots::{BrowseRoot, BrowseRootStatus};
use crate::wifi::server::{AppState, WifiMode};
use crate::wifi::zip_stream::{stream_zip_response, ZipInput};

#[derive(Debug, Serialize)]
pub struct SessionInfoResponse {
    pub mode: &'static str,
    pub chunk_size: u32,
    pub manifest: Option<TransferManifest>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roots: Option<Vec<BrowseRootStatus>>,
}

#[derive(Debug, Deserialize)]
pub struct ShareArchiveParams {
    #[serde(default)]
    pub prefix: Option<String>,
    #[serde(default)]
    pub indices: Option<String>,
}

pub async fn session_info(
    State(state): State<AppState>,
    AxumPath(token): AxumPath<String>,
) -> Result<Json<SessionInfoResponse>, (StatusCode, &'static str)> {
    state.verify_token(&token)?;
    match &state.mode {
        WifiMode::Share { reader, .. } => Ok(Json(SessionInfoResponse {
            mode: "share",
            chunk_size: reader.manifest().chunk_size,
            manifest: Some(reader.manifest().clone()),
            read_only: None,
            roots: None,
        })),
        WifiMode::Receive { chunk_size, .. } => Ok(Json(SessionInfoResponse {
            mode: "receive",
            chunk_size: *chunk_size,
            manifest: None,
            read_only: None,
            roots: None,
        })),
        WifiMode::Browse {
            roots,
            read_only,
            chunk_size,
        } => Ok(Json(SessionInfoResponse {
            mode: "browse",
            chunk_size: *chunk_size,
            manifest: None,
            read_only: Some(*read_only),
            roots: Some(roots.iter().map(BrowseRoot::with_status).collect()),
        })),
    }
}

pub async fn download_chunk(
    State(state): State<AppState>,
    AxumPath((token, index)): AxumPath<(String, u32)>,
) -> Result<Response, (StatusCode, String)> {
    state
        .verify_token(&token)
        .map_err(|(c, m)| (c, m.to_string()))?;
    let WifiMode::Share { reader, .. } = &state.mode else {
        return Err((
            StatusCode::BAD_REQUEST,
            "server is not in share mode".into(),
        ));
    };
    let meta = reader
        .manifest()
        .chunk(index)
        .cloned()
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("chunk {index} not found")))?;
    let reader_cl = reader.clone();
    let data = tokio::task::spawn_blocking(move || reader_cl.read_chunk(index))
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE.as_str(), "application/octet-stream"),
            ("x-chunk-hash", meta.hash.as_str()),
        ],
        data,
    )
        .into_response())
}

pub async fn download_file(
    State(state): State<AppState>,
    AxumPath((token, file_index)): AxumPath<(String, usize)>,
    headers: HeaderMap,
) -> Result<Response, (StatusCode, String)> {
    state
        .verify_token(&token)
        .map_err(|(c, m)| (c, m.to_string()))?;
    let WifiMode::Share {
        reader,
        source_root,
    } = &state.mode
    else {
        return Err((
            StatusCode::BAD_REQUEST,
            "server is not in share mode".into(),
        ));
    };
    let manifest = reader.manifest();
    let entry = manifest
        .files
        .get(file_index)
        .ok_or_else(|| (StatusCode::NOT_FOUND, "file index out of bounds".into()))?;
    let disk_path = reader
        .disk_path(file_index)
        .map(Path::to_path_buf)
        .map(Ok)
        .unwrap_or_else(|| resolve_shared_path(source_root, manifest.is_dir, &entry.rel_path))
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;

    let mut file = File::open(&disk_path)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let total = entry.size;
    let file_name = entry
        .rel_path
        .rsplit('/')
        .next()
        .unwrap_or(&entry.rel_path)
        .replace('"', "_");
    let disposition = format!("attachment; filename=\"{file_name}\"");

    if let Some(range_hdr) = headers.get(header::RANGE).and_then(|v| v.to_str().ok()) {
        if total == 0 {
            return Err((StatusCode::RANGE_NOT_SATISFIABLE, "empty file".into()));
        }
        let Some((start, end)) = parse_byte_range(range_hdr, total) else {
            return Err((
                StatusCode::RANGE_NOT_SATISFIABLE,
                "invalid byte range".into(),
            ));
        };
        let len = end - start + 1;
        file.seek(SeekFrom::Start(start))
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        return Ok((
            StatusCode::PARTIAL_CONTENT,
            [
                (header::CONTENT_TYPE, "application/octet-stream".to_string()),
                (header::ACCEPT_RANGES, "bytes".to_string()),
                (header::CONTENT_LENGTH, len.to_string()),
                (
                    header::CONTENT_RANGE,
                    format!("bytes {start}-{end}/{total}"),
                ),
                (header::CONTENT_DISPOSITION, disposition),
            ],
            Body::from_stream(ReaderStream::new(file.take(len))),
        )
            .into_response());
    }

    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_string()),
            (header::ACCEPT_RANGES, "bytes".to_string()),
            (header::CONTENT_LENGTH, total.to_string()),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        Body::from_stream(ReaderStream::new(file)),
    )
        .into_response())
}

pub async fn download_archive_get(
    State(state): State<AppState>,
    AxumPath(token): AxumPath<String>,
    Query(params): Query<ShareArchiveParams>,
) -> Result<Response, (StatusCode, String)> {
    download_archive_impl(&state, &token, params).await
}

pub async fn download_archive_post(
    State(state): State<AppState>,
    AxumPath(token): AxumPath<String>,
    Form(params): Form<ShareArchiveParams>,
) -> Result<Response, (StatusCode, String)> {
    download_archive_impl(&state, &token, params).await
}

async fn download_archive_impl(
    state: &AppState,
    token: &str,
    params: ShareArchiveParams,
) -> Result<Response, (StatusCode, String)> {
    state
        .verify_token(token)
        .map_err(|(c, m)| (c, m.to_string()))?;
    let WifiMode::Share {
        reader,
        source_root,
    } = &state.mode
    else {
        return Err((
            StatusCode::BAD_REQUEST,
            "server is not in share mode".into(),
        ));
    };
    let manifest = reader.manifest();
    let idx_filter: Option<Vec<usize>> = params
        .indices
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.split(',')
                .filter_map(|p| p.trim().parse::<usize>().ok())
                .collect()
        });
    let prefix_filter = params
        .prefix
        .as_deref()
        .map(|s| s.trim().replace('\\', "/").trim_matches('/').to_string())
        .filter(|s| !s.is_empty());

    let mut entries = Vec::new();
    for (idx, file) in manifest.files.iter().enumerate() {
        if let Some(ref allowed) = idx_filter {
            if !allowed.contains(&idx) {
                continue;
            }
        }
        if let Some(ref pfx) = prefix_filter {
            let folder_pfx = format!("{pfx}/");
            if !file.rel_path.starts_with(&folder_pfx) && file.rel_path != *pfx {
                continue;
            }
        }
        let disk_path = reader
            .disk_path(idx)
            .map(Path::to_path_buf)
            .unwrap_or_else(|| {
                resolve_shared_path(source_root, manifest.is_dir, &file.rel_path)
                    .unwrap_or_default()
            });
        let archive_path = match &prefix_filter {
            Some(pfx) if file.rel_path.starts_with(&format!("{pfx}/")) => {
                let top = pfx.rsplit('/').next().unwrap_or(pfx);
                format!("{top}/{}", &file.rel_path[pfx.len() + 1..])
            }
            _ => file.rel_path.clone(),
        };
        entries.push(ZipInput {
            archive_path,
            disk_path,
        });
    }
    if entries.is_empty() {
        return Err((StatusCode::NOT_FOUND, "no files matched selection".into()));
    }
    let zip_name = prefix_filter
        .as_deref()
        .and_then(|p| p.rsplit('/').next())
        .filter(|s| !s.is_empty())
        .unwrap_or(&manifest.root_name);
    Ok(stream_zip_response(zip_name, entries))
}

fn resolve_shared_path(
    source_root: &Path,
    is_dir: bool,
    rel_path: &str,
) -> anyhow::Result<PathBuf> {
    if !is_dir {
        return Ok(source_root.to_path_buf());
    }
    let parent = source_root.parent().unwrap_or_else(|| Path::new("."));
    Ok(parent.join(sanitize_rel_path(rel_path)?))
}

pub(crate) fn parse_byte_range(header_val: &str, total: u64) -> Option<(u64, u64)> {
    let spec = header_val.strip_prefix("bytes=")?;
    let first_range = spec.split(',').next()?.trim();
    let (start_s, end_s) = first_range.split_once('-')?;
    if start_s.is_empty() {
        let suffix: u64 = end_s.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        Some((total.saturating_sub(suffix), total - 1))
    } else {
        let start: u64 = start_s.parse().ok()?;
        if start >= total {
            return None;
        }
        let end = if end_s.is_empty() {
            total - 1
        } else {
            end_s.parse::<u64>().ok()?.min(total - 1)
        };
        (start <= end).then_some((start, end))
    }
}

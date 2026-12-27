use std::fs;
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use axum::body::Body;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

use crate::core::sanitize_rel_path;
use crate::wifi::browse_roots::{BrowseRoot, BrowseRootStatus};
use crate::wifi::server::{AppState, WifiMode};
use crate::wifi::share_handlers::parse_byte_range;

#[derive(Debug, Serialize)]
pub struct FsEntry {
    pub name: String,
    pub rel_path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified_ms: u64,
}

#[derive(Debug, Serialize)]
pub struct FsListResponse {
    pub root: BrowseRootStatus,
    pub path: String,
    pub read_only: bool,
    pub entries: Vec<FsEntry>,
}

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    pub root: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub hidden: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct FileQuery {
    pub root: String,
    pub path: String,
    #[serde(default)]
    pub inline: Option<String>,
}

pub(crate) fn browse_mode(
    state: &AppState,
) -> Result<(&[BrowseRoot], bool, u32), (StatusCode, String)> {
    match &state.mode {
        WifiMode::Browse {
            roots,
            read_only,
            chunk_size,
        } => Ok((roots.as_slice(), *read_only, *chunk_size)),
        _ => Err((
            StatusCode::BAD_REQUEST,
            "server is not in browse mode".into(),
        )),
    }
}

pub(crate) fn resolve_in_root(
    roots: &[BrowseRoot],
    root_id: &str,
    rel_path: &str,
) -> Result<(BrowseRoot, PathBuf, String), (StatusCode, String)> {
    let root = roots
        .iter()
        .find(|r| r.id == root_id)
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("unknown root '{root_id}'")))?;
    let trimmed = rel_path.trim().replace('\\', "/");
    let clean_rel = trimmed.trim_matches('/');
    let base_canon = fs::canonicalize(&root.path).unwrap_or_else(|_| root.path.clone());
    if clean_rel.is_empty() {
        return Ok((root.clone(), base_canon, String::new()));
    }
    let safe = sanitize_rel_path(clean_rel)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("invalid path: {e}")))?;
    let joined = base_canon.join(&safe);
    if let Ok(canon) = fs::canonicalize(&joined) {
        if !canon.starts_with(&base_canon) {
            return Err((StatusCode::FORBIDDEN, "path escapes storage root".into()));
        }
        return Ok((root.clone(), canon, clean_rel.to_string()));
    }
    Ok((root.clone(), joined, clean_rel.to_string()))
}

pub async fn fs_roots(
    State(state): State<AppState>,
    AxumPath(token): AxumPath<String>,
) -> Result<Json<Vec<BrowseRootStatus>>, (StatusCode, String)> {
    state.verify_token(&token).map_err(|(c, m)| (c, m.into()))?;
    let (roots, _, _) = browse_mode(&state)?;
    Ok(Json(roots.iter().map(BrowseRoot::with_status).collect()))
}

pub async fn fs_list(
    State(state): State<AppState>,
    AxumPath(token): AxumPath<String>,
    Query(q): Query<ListQuery>,
) -> Result<Json<FsListResponse>, (StatusCode, String)> {
    state.verify_token(&token).map_err(|(c, m)| (c, m.into()))?;
    let (roots, read_only, _) = browse_mode(&state)?;
    let (root, dir_path, clean_rel) = resolve_in_root(roots, &q.root, &q.path)?;
    let show_hidden = matches!(q.hidden.as_deref(), Some("1" | "true" | "yes"));

    let entries = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<FsEntry>> {
        let mut out = Vec::new();
        for item in fs::read_dir(&dir_path)? {
            let Ok(item) = item else { continue };
            let name = item.file_name().to_string_lossy().into_owned();
            if !show_hidden && name.starts_with('.') {
                continue;
            }
            let Ok(meta) = item.metadata() else { continue };
            let is_dir = meta.is_dir();
            let size = if is_dir { 0 } else { meta.len() };
            let modified_ms = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            let rel_path = if clean_rel.is_empty() {
                name.clone()
            } else {
                format!("{clean_rel}/{name}")
            };
            out.push(FsEntry {
                name,
                rel_path,
                is_dir,
                size,
                modified_ms,
            });
        }
        out.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(out)
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let rel = q
        .path
        .trim()
        .replace('\\', "/")
        .trim_matches('/')
        .to_string();
    Ok(Json(FsListResponse {
        root: root.with_status(),
        path: rel,
        read_only,
        entries,
    }))
}

pub async fn fs_file(
    State(state): State<AppState>,
    AxumPath(token): AxumPath<String>,
    Query(q): Query<FileQuery>,
    headers: HeaderMap,
) -> Result<Response, (StatusCode, String)> {
    state.verify_token(&token).map_err(|(c, m)| (c, m.into()))?;
    let (roots, _, _) = browse_mode(&state)?;
    let (_, disk_path, clean_rel) = resolve_in_root(roots, &q.root, &q.path)?;
    if clean_rel.is_empty() || !disk_path.is_file() {
        return Err((StatusCode::NOT_FOUND, "file not found".into()));
    }
    let inline = matches!(q.inline.as_deref(), Some("1" | "true" | "yes"));
    let mut file = File::open(&disk_path)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let total = file
        .metadata()
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .len();
    let name = disk_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file")
        .replace('"', "_");
    let mime = guess_mime(&disk_path);
    let disp = if inline {
        format!("inline; filename=\"{name}\"")
    } else {
        format!("attachment; filename=\"{name}\"")
    };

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
                (header::CONTENT_TYPE, mime.to_string()),
                (header::ACCEPT_RANGES, "bytes".to_string()),
                (header::CONTENT_LENGTH, len.to_string()),
                (
                    header::CONTENT_RANGE,
                    format!("bytes {start}-{end}/{total}"),
                ),
                (header::CONTENT_DISPOSITION, disp),
            ],
            Body::from_stream(ReaderStream::new(file.take(len))),
        )
            .into_response());
    }

    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, mime.to_string()),
            (header::ACCEPT_RANGES, "bytes".to_string()),
            (header::CONTENT_LENGTH, total.to_string()),
            (header::CONTENT_DISPOSITION, disp),
        ],
        Body::from_stream(ReaderStream::new(file)),
    )
        .into_response())
}

fn guess_mime(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("mp4" | "m4v") => "video/mp4",
        Some("webm") => "video/webm",
        Some("mkv") => "video/x-matroska",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("m4a" | "aac") => "audio/mp4",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        Some("pdf") => "application/pdf",
        Some("txt" | "md" | "log" | "json") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

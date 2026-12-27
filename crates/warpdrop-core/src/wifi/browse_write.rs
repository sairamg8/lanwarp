use std::fs;

use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;

use crate::wifi::browse_handlers::{browse_mode, resolve_in_root};
use crate::wifi::server::AppState;
use crate::wifi::upload_handlers::{init_upload_in_dir, UploadInitRequest, UploadInitResponse};

#[derive(Debug, Deserialize)]
pub struct FsUploadInitRequest {
    pub root: String,
    #[serde(default)]
    pub dir: String,
    pub filename: String,
    pub size: u64,
    pub last_modified: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct MkdirRequest {
    pub root: String,
    #[serde(default)]
    pub path: String,
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct RenameRequest {
    pub root: String,
    pub path: String,
    pub new_name: String,
}

#[derive(Debug, Deserialize)]
pub struct DeleteRequest {
    pub root: String,
    pub paths: Vec<String>,
}

fn ensure_valid_name(name: &str) -> Result<&str, (StatusCode, String)> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed == "."
        || trimmed == ".."
    {
        return Err((StatusCode::BAD_REQUEST, "invalid name".into()));
    }
    Ok(trimmed)
}

pub async fn fs_upload_init(
    State(state): State<AppState>,
    AxumPath(token): AxumPath<String>,
    Json(req): Json<FsUploadInitRequest>,
) -> Result<Json<UploadInitResponse>, (StatusCode, String)> {
    state.verify_token(&token).map_err(|(c, m)| (c, m.into()))?;
    let (roots, read_only, chunk_size) = browse_mode(&state)?;
    if read_only {
        return Err((StatusCode::FORBIDDEN, "read-only mode enabled".into()));
    }
    let (_, dir_path, _) = resolve_in_root(roots, &req.root, &req.dir)?;
    init_upload_in_dir(
        &state,
        &dir_path,
        chunk_size,
        UploadInitRequest {
            filename: req.filename,
            size: req.size,
            last_modified: req.last_modified,
        },
    )
    .await
}

pub async fn fs_mkdir(
    State(state): State<AppState>,
    AxumPath(token): AxumPath<String>,
    Json(req): Json<MkdirRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    state.verify_token(&token).map_err(|(c, m)| (c, m.into()))?;
    let (roots, read_only, _) = browse_mode(&state)?;
    if read_only {
        return Err((StatusCode::FORBIDDEN, "read-only mode enabled".into()));
    }
    let name = ensure_valid_name(&req.name)?;
    let (_, parent, _) = resolve_in_root(roots, &req.root, &req.path)?;
    fs::create_dir_all(parent.join(name))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(StatusCode::CREATED)
}

pub async fn fs_rename(
    State(state): State<AppState>,
    AxumPath(token): AxumPath<String>,
    Json(req): Json<RenameRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    state.verify_token(&token).map_err(|(c, m)| (c, m.into()))?;
    let (roots, read_only, _) = browse_mode(&state)?;
    if read_only {
        return Err((StatusCode::FORBIDDEN, "read-only mode enabled".into()));
    }
    let new_name = ensure_valid_name(&req.new_name)?;
    let (_, src, clean) = resolve_in_root(roots, &req.root, &req.path)?;
    if clean.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "cannot rename storage root".into()));
    }
    let Some(parent) = src.parent() else {
        return Err((StatusCode::BAD_REQUEST, "cannot rename root".into()));
    };
    fs::rename(&src, parent.join(new_name))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn fs_delete(
    State(state): State<AppState>,
    AxumPath(token): AxumPath<String>,
    Json(req): Json<DeleteRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    state.verify_token(&token).map_err(|(c, m)| (c, m.into()))?;
    let (roots, read_only, _) = browse_mode(&state)?;
    if read_only {
        return Err((StatusCode::FORBIDDEN, "read-only mode enabled".into()));
    }
    for rel in &req.paths {
        let (_, target, clean) = resolve_in_root(roots, &req.root, rel)?;
        if clean.is_empty() {
            return Err((StatusCode::BAD_REQUEST, "cannot delete storage root".into()));
        }
        let res = if target.is_dir() {
            fs::remove_dir_all(&target)
        } else {
            fs::remove_file(&target)
        };
        res.map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    }
    Ok(StatusCode::NO_CONTENT)
}

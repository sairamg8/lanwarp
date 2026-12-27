use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};

use axum::body::Bytes;
use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::Json;
use serde::{Deserialize, Serialize};

use crate::core::{sanitize_rel_path, ChunkBitfield};
use crate::wifi::server::{AppState, WifiMode};

pub struct ActiveUpload {
    pub upload_id: String,
    pub rel_path: String,
    pub size: u64,
    pub chunk_size: u32,
    pub total_chunks: u32,
    pub part_path: PathBuf,
    pub final_path: PathBuf,
    pub bitfield_path: PathBuf,
    pub bitfield: StdMutex<ChunkBitfield>,
}

#[derive(Debug, Deserialize)]
pub struct UploadInitRequest {
    pub filename: String,
    pub size: u64,
    pub last_modified: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct UploadInitResponse {
    pub upload_id: String,
    pub chunk_size: u32,
    pub total_chunks: u32,
    pub missing_chunks: Vec<u32>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct UploadCompleteResponse {
    pub filename: String,
    pub size: u64,
    pub blake3: String,
}

pub async fn init_upload(
    State(state): State<AppState>,
    AxumPath(token): AxumPath<String>,
    Json(req): Json<UploadInitRequest>,
) -> Result<Json<UploadInitResponse>, (StatusCode, String)> {
    state
        .verify_token(&token)
        .map_err(|(c, m)| (c, m.to_string()))?;
    let WifiMode::Receive {
        output_dir,
        chunk_size,
    } = &state.mode
    else {
        return Err((
            StatusCode::BAD_REQUEST,
            "server is not in receive mode".into(),
        ));
    };
    init_upload_in_dir(&state, output_dir, *chunk_size, req).await
}

/// Initializes or resumes a chunked upload inside `output_dir`, preserving nested relative paths.
pub async fn init_upload_in_dir(
    state: &AppState,
    output_dir: &Path,
    chunk_size: u32,
    req: UploadInitRequest,
) -> Result<Json<UploadInitResponse>, (StatusCode, String)> {
    let normalized = req.filename.replace('\\', "/");
    let trimmed = normalized.trim().trim_start_matches('/');
    let safe_rel = sanitize_rel_path(trimmed)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("invalid filename: {e}")))?;
    let rel_str = safe_rel.to_string_lossy().replace('\\', "/");

    let mut id_hasher = blake3::Hasher::new();
    id_hasher.update(output_dir.to_string_lossy().as_bytes());
    id_hasher.update(&[0]);
    id_hasher.update(rel_str.as_bytes());
    id_hasher.update(&req.size.to_le_bytes());
    id_hasher.update(&req.last_modified.unwrap_or(0).to_le_bytes());
    id_hasher.update(&chunk_size.to_le_bytes());
    let upload_id = id_hasher.finalize().to_hex()[..24].to_string();

    let total_chunks = if req.size == 0 {
        0
    } else {
        req.size.div_ceil(chunk_size as u64) as u32
    };

    let mut guard = state.uploads.lock().await;
    let session = if let Some(existing) = guard.get(&upload_id) {
        existing.clone()
    } else {
        let final_path = output_dir.join(&safe_rel);
        if let Some(parent) = final_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        }
        let mut part_os = final_path.clone().into_os_string();
        part_os.push(".warpdrop.part");
        let part_path = PathBuf::from(part_os);
        let bitfield_path = output_dir.join(format!(".warpdrop-up-{upload_id}.bitfield"));

        let mut bf = if part_path.exists() {
            ChunkBitfield::load_or_new(&bitfield_path, &upload_id, total_chunks)
                .unwrap_or_else(|_| ChunkBitfield::new(&upload_id, total_chunks))
        } else {
            ChunkBitfield::new(&upload_id, total_chunks)
        };

        let f = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(&part_path)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let current_len = f
            .metadata()
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .len();
        if current_len != req.size {
            f.set_len(req.size)
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            bf = ChunkBitfield::new(&upload_id, total_chunks);
        }
        bf.save_atomic(&bitfield_path)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

        let active = Arc::new(ActiveUpload {
            upload_id: upload_id.clone(),
            rel_path: rel_str,
            size: req.size,
            chunk_size,
            total_chunks,
            part_path,
            final_path,
            bitfield_path,
            bitfield: StdMutex::new(bf),
        });
        guard.insert(upload_id.clone(), active.clone());
        active
    };

    let missing_chunks = session
        .bitfield
        .lock()
        .expect("upload bitfield poisoned")
        .missing_chunks();

    Ok(Json(UploadInitResponse {
        upload_id,
        chunk_size: session.chunk_size,
        total_chunks: session.total_chunks,
        missing_chunks,
    }))
}

pub async fn put_upload_chunk(
    State(state): State<AppState>,
    AxumPath((token, upload_id, index)): AxumPath<(String, String, u32)>,
    body: Bytes,
) -> Result<StatusCode, (StatusCode, String)> {
    state
        .verify_token(&token)
        .map_err(|(c, m)| (c, m.to_string()))?;
    let session = {
        let guard = state.uploads.lock().await;
        guard
            .get(&upload_id)
            .cloned()
            .ok_or_else(|| (StatusCode::NOT_FOUND, "unknown upload session".into()))?
    };

    if index >= session.total_chunks {
        return Err((StatusCode::BAD_REQUEST, "chunk index out of range".into()));
    }
    let offset = (index as u64) * (session.chunk_size as u64);
    let expected_len = (session.size - offset).min(session.chunk_size as u64) as usize;
    if body.len() != expected_len {
        return Err((
            StatusCode::BAD_REQUEST,
            format!(
                "chunk {index} length mismatch: expected {expected_len}, got {}",
                body.len()
            ),
        ));
    }

    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let mut f = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&session.part_path)?;
        write_at(&mut f, &body, offset)?;
        let mut bf = session.bitfield.lock().expect("upload bitfield poisoned");
        if bf.mark_done(index) {
            bf.save_atomic(&session.bitfield_path)?;
        }
        Ok(())
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(StatusCode::NO_CONTENT)
}

pub async fn complete_upload(
    State(state): State<AppState>,
    AxumPath((token, upload_id)): AxumPath<(String, String)>,
) -> Result<Json<UploadCompleteResponse>, (StatusCode, String)> {
    state
        .verify_token(&token)
        .map_err(|(c, m)| (c, m.to_string()))?;
    let session = {
        let guard = state.uploads.lock().await;
        guard
            .get(&upload_id)
            .cloned()
            .ok_or_else(|| (StatusCode::NOT_FOUND, "unknown upload session".into()))?
    };

    if !session
        .bitfield
        .lock()
        .expect("upload bitfield poisoned")
        .is_complete()
    {
        return Err((
            StatusCode::CONFLICT,
            "upload still has missing chunks".into(),
        ));
    }

    let session_cl = session.clone();
    let hash = tokio::task::spawn_blocking(move || -> anyhow::Result<String> {
        let digest = hash_file(&session_cl.part_path)?;
        fs::rename(&session_cl.part_path, &session_cl.final_path)?;
        let _ = fs::remove_file(&session_cl.bitfield_path);
        Ok(digest)
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    state.uploads.lock().await.remove(&upload_id);
    Ok(Json(UploadCompleteResponse {
        filename: session.rel_path.clone(),
        size: session.size,
        blake3: hash,
    }))
}

fn hash_file(path: &Path) -> anyhow::Result<String> {
    let mut f = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update_rayon(&buf[..n]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

#[cfg(unix)]
fn write_at(file: &mut File, buf: &[u8], offset: u64) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    file.write_all_at(buf, offset)
}

#[cfg(not(unix))]
fn write_at(file: &mut File, buf: &[u8], offset: u64) -> std::io::Result<()> {
    use std::io::{Seek, SeekFrom, Write};
    file.seek(SeekFrom::Start(offset))?;
    file.write_all(buf)
}

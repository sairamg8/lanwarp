use std::path::{Component, Path, PathBuf};

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

/// Default chunk size (4 MiB) balancing parallel throughput and fine-grained resume.
pub const DEFAULT_CHUNK_SIZE: u32 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileEntry {
    /// Sanitized forward-slash relative path inside the transfer root.
    pub rel_path: String,
    pub size: u64,
    pub file_hash: String,
    pub first_chunk: u32,
    pub chunk_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChunkMeta {
    pub index: u32,
    pub file_index: u32,
    pub offset_in_file: u64,
    pub len: u32,
    pub hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TransferManifest {
    pub transfer_id: String,
    pub root_name: String,
    pub is_dir: bool,
    pub chunk_size: u32,
    pub total_bytes: u64,
    pub files: Vec<FileEntry>,
    pub chunks: Vec<ChunkMeta>,
}

impl TransferManifest {
    pub fn total_chunks(&self) -> u32 {
        self.chunks.len() as u32
    }

    pub fn chunk(&self, index: u32) -> Option<&ChunkMeta> {
        self.chunks.get(index as usize)
    }

    pub fn file_for_chunk(&self, index: u32) -> Option<(&FileEntry, &ChunkMeta)> {
        let meta = self.chunk(index)?;
        let file = self.files.get(meta.file_index as usize)?;
        Some((file, meta))
    }

    /// Validates all file paths and chunk bounds on an untrusted incoming manifest.
    pub fn validate(&self) -> Result<()> {
        if self.chunk_size == 0 {
            bail!("manifest chunk_size must be non-zero");
        }
        if self.files.is_empty() {
            bail!("manifest contains no files");
        }
        let mut expected_total = 0u64;
        for (f_idx, f) in self.files.iter().enumerate() {
            sanitize_rel_path(&f.rel_path)?;
            expected_total = expected_total
                .checked_add(f.size)
                .ok_or_else(|| anyhow::anyhow!("manifest total_bytes overflow"))?;
            if f.size == 0 && f.chunk_count != 0 {
                bail!("empty file '{}' cannot own chunks", f.rel_path);
            }
            for local in 0..f.chunk_count {
                let c_idx = f.first_chunk + local;
                let meta = self
                    .chunk(c_idx)
                    .ok_or_else(|| anyhow::anyhow!("missing chunk {c_idx}"))?;
                if meta.index != c_idx || meta.file_index != f_idx as u32 {
                    bail!("chunk {c_idx} metadata index mismatch");
                }
                let end = meta
                    .offset_in_file
                    .checked_add(meta.len as u64)
                    .ok_or_else(|| anyhow::anyhow!("chunk offset overflow"))?;
                if end > f.size {
                    bail!("chunk {c_idx} exceeds size of '{}'", f.rel_path);
                }
            }
        }
        if expected_total != self.total_bytes {
            bail!("manifest total_bytes mismatch");
        }
        Ok(())
    }
}

/// Converts a manifest relative path into a safe local `PathBuf`, rejecting traversal (`..`),
/// absolute roots, backslashes, and drive prefixes.
pub fn sanitize_rel_path(rel: &str) -> Result<PathBuf> {
    if rel.is_empty() || rel.contains('\\') || rel.contains('\0') {
        bail!("invalid relative path: '{rel}'");
    }
    let mut clean = PathBuf::new();
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg
                    .to_str()
                    .ok_or_else(|| anyhow::anyhow!("non-utf8 path segment"))?;
                if s.is_empty() || s == "." || s == ".." || s.contains(':') {
                    bail!("unsafe path segment '{s}' in '{rel}'");
                }
                clean.push(s);
            }
            _ => bail!("disallowed path component in '{rel}'"),
        }
    }
    if clean.as_os_str().is_empty() {
        bail!("empty sanitized path");
    }
    Ok(clean)
}

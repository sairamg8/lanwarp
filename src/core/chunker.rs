use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use bytes::Bytes;

use crate::core::manifest::{sanitize_rel_path, ChunkMeta, FileEntry, TransferManifest};

/// Indexes a single file or directory tree into a deterministic BLAKE3 `TransferManifest`.
pub fn build_manifest(source: &Path, chunk_size: u32) -> Result<TransferManifest> {
    if chunk_size == 0 {
        bail!("chunk_size must be greater than zero");
    }
    let meta = fs::metadata(source)
        .with_context(|| format!("failed to stat source '{}'", source.display()))?;
    let root_name = source
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow::anyhow!("source path lacks valid UTF-8 filename"))?
        .to_string();

    let is_dir = meta.is_dir();
    let mut raw_files: Vec<(String, PathBuf)> = Vec::new();
    if is_dir {
        collect_dir_files(source, source, &root_name, &mut raw_files)?;
        raw_files.sort_by(|a, b| a.0.cmp(&b.0));
    } else if meta.is_file() {
        sanitize_rel_path(&root_name)?;
        raw_files.push((root_name.clone(), source.to_path_buf()));
    } else {
        bail!(
            "source '{}' is neither a regular file nor directory",
            source.display()
        );
    }

    if raw_files.is_empty() {
        bail!("directory '{}' contains no regular files", source.display());
    }

    let mut files = Vec::with_capacity(raw_files.len());
    let mut chunks = Vec::new();
    let mut total_bytes = 0u64;
    let mut id_hasher = blake3::Hasher::new();
    id_hasher.update(&chunk_size.to_le_bytes());

    let mut buf = vec![0u8; chunk_size as usize];

    for (file_idx, (rel_path, disk_path)) in raw_files.into_iter().enumerate() {
        let mut f = File::open(&disk_path)
            .with_context(|| format!("failed to open '{}'", disk_path.display()))?;
        let size = f.metadata()?.len();
        total_bytes += size;

        let first_chunk = chunks.len() as u32;
        let mut file_hasher = blake3::Hasher::new();
        let mut offset = 0u64;
        let mut count = 0u32;

        while offset < size {
            let to_read = ((size - offset).min(chunk_size as u64)) as usize;
            f.read_exact(&mut buf[..to_read])?;
            let slice = &buf[..to_read];

            file_hasher.update_rayon(slice);
            let mut chunk_hasher = blake3::Hasher::new();
            chunk_hasher.update_rayon(slice);
            let chunk_hash = chunk_hasher.finalize().to_hex().to_string();

            chunks.push(ChunkMeta {
                index: chunks.len() as u32,
                file_index: file_idx as u32,
                offset_in_file: offset,
                len: to_read as u32,
                hash: chunk_hash,
            });
            offset += to_read as u64;
            count += 1;
        }

        let file_hash = file_hasher.finalize().to_hex().to_string();
        id_hasher.update(rel_path.as_bytes());
        id_hasher.update(&[0]);
        id_hasher.update(&size.to_le_bytes());
        id_hasher.update(file_hash.as_bytes());

        files.push(FileEntry {
            rel_path,
            size,
            file_hash,
            first_chunk,
            chunk_count: count,
        });
    }

    let transfer_id = id_hasher.finalize().to_hex()[..32].to_string();

    Ok(TransferManifest {
        transfer_id,
        root_name,
        is_dir,
        chunk_size,
        total_bytes,
        files,
        chunks,
    })
}

fn collect_dir_files(
    root: &Path,
    current: &Path,
    prefix: &str,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<()> {
    for entry in fs::read_dir(current)? {
        let entry = entry?;
        let ft = entry.file_type()?;
        let path = entry.path();
        if ft.is_dir() {
            collect_dir_files(root, &path, prefix, out)?;
        } else if ft.is_file() {
            let sub = path.strip_prefix(root)?;
            let mut parts = vec![prefix.to_string()];
            for c in sub.components() {
                let s = c
                    .as_os_str()
                    .to_str()
                    .ok_or_else(|| anyhow::anyhow!("non-utf8 filename in '{}'", path.display()))?;
                parts.push(s.to_string());
            }
            let rel = parts.join("/");
            sanitize_rel_path(&rel)?;
            out.push((rel, path));
        }
    }
    Ok(())
}

/// Random-access reader serving verified chunks concurrently from a file or directory source.
#[derive(Debug, Clone)]
pub struct SourceReader {
    parent_dir: PathBuf,
    single_file: Option<PathBuf>,
    manifest: TransferManifest,
}

impl SourceReader {
    pub fn new(source: &Path, manifest: TransferManifest) -> Result<Self> {
        let single_file = if manifest.is_dir {
            None
        } else {
            Some(source.to_path_buf())
        };
        let parent_dir = source
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        Ok(Self {
            parent_dir,
            single_file,
            manifest,
        })
    }

    pub fn manifest(&self) -> &TransferManifest {
        &self.manifest
    }

    pub fn read_chunk(&self, chunk_index: u32) -> Result<Bytes> {
        let (file_entry, meta) = self
            .manifest
            .file_for_chunk(chunk_index)
            .ok_or_else(|| anyhow::anyhow!("chunk index {chunk_index} out of range"))?;

        let path = match &self.single_file {
            Some(p) => p.clone(),
            None => self
                .parent_dir
                .join(sanitize_rel_path(&file_entry.rel_path)?),
        };

        let mut file = File::open(&path)
            .with_context(|| format!("failed to open source '{}'", path.display()))?;
        let mut buf = vec![0u8; meta.len as usize];
        read_exact_at(&mut file, &mut buf, meta.offset_in_file)?;
        Ok(Bytes::from(buf))
    }
}

#[cfg(unix)]
fn read_exact_at(file: &mut File, buf: &mut [u8], offset: u64) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    file.read_exact_at(buf, offset)
}

#[cfg(not(unix))]
fn read_exact_at(file: &mut File, buf: &mut [u8], offset: u64) -> std::io::Result<()> {
    use std::io::{Seek, SeekFrom};
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(buf)
}

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use bytes::Bytes;

use crate::core::manifest::{sanitize_rel_path, ChunkMeta, FileEntry, TransferManifest};

/// Indexes a single file or directory tree into a deterministic BLAKE3 `TransferManifest`.
pub fn build_manifest(source: &Path, chunk_size: u32) -> Result<TransferManifest> {
    let (manifest, _) = build_manifest_multi(&[source.to_path_buf()], chunk_size)?;
    Ok(manifest)
}

/// Indexes one or more files and/or directories into a single deterministic `TransferManifest`,
/// returning `(manifest, disk_paths)` where `disk_paths[i]` maps 1-to-1 to `manifest.files[i]`.
pub fn build_manifest_multi(
    sources: &[PathBuf],
    chunk_size: u32,
) -> Result<(TransferManifest, Vec<PathBuf>)> {
    if chunk_size == 0 {
        bail!("chunk_size must be greater than zero");
    }
    if sources.is_empty() {
        bail!("select at least one file or folder");
    }

    let mut used_roots = HashSet::new();
    let mut raw_files: Vec<(String, PathBuf)> = Vec::new();
    let mut single_is_dir = false;
    let mut single_root_name = String::new();

    for source in sources {
        let meta = fs::metadata(source)
            .with_context(|| format!("failed to stat source '{}'", source.display()))?;
        let base_name = source
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| anyhow::anyhow!("source path lacks valid UTF-8 filename"))?
            .to_string();
        let top_name = unique_top_name(&base_name, &mut used_roots);
        sanitize_rel_path(&top_name)?;

        if sources.len() == 1 {
            single_is_dir = meta.is_dir();
            single_root_name = top_name.clone();
        }

        if meta.is_dir() {
            let before = raw_files.len();
            collect_dir_files(source, source, &top_name, &mut raw_files)?;
            if raw_files.len() == before {
                bail!("directory '{}' contains no regular files", source.display());
            }
        } else if meta.is_file() {
            raw_files.push((top_name, source.to_path_buf()));
        } else {
            bail!(
                "source '{}' is neither a regular file nor directory",
                source.display()
            );
        }
    }

    if raw_files.is_empty() {
        bail!("selected items contain no regular files");
    }
    raw_files.sort_by(|a, b| a.0.cmp(&b.0));

    let is_dir = sources.len() > 1 || single_is_dir;
    let root_name = if sources.len() == 1 {
        single_root_name
    } else {
        format!("WarpDrop-{}-items", sources.len())
    };

    let mut files = Vec::with_capacity(raw_files.len());
    let mut disk_paths = Vec::with_capacity(raw_files.len());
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

        disk_paths.push(disk_path);
        files.push(FileEntry {
            rel_path,
            size,
            file_hash,
            first_chunk,
            chunk_count: count,
        });
    }

    let transfer_id = id_hasher.finalize().to_hex()[..32].to_string();
    let manifest = TransferManifest {
        transfer_id,
        root_name,
        is_dir,
        chunk_size,
        total_bytes,
        files,
        chunks,
    };

    Ok((manifest, disk_paths))
}

fn unique_top_name(base: &str, used: &mut HashSet<String>) -> String {
    if used.insert(base.to_string()) {
        return base.to_string();
    }
    let mut i = 2usize;
    loop {
        let candidate = format!("{i}-{base}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        i += 1;
    }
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

/// Random-access reader serving verified chunks concurrently from one or more files/folders.
#[derive(Debug, Clone)]
pub struct SourceReader {
    disk_paths: Vec<PathBuf>,
    manifest: TransferManifest,
}

impl SourceReader {
    pub fn from_paths(disk_paths: Vec<PathBuf>, manifest: TransferManifest) -> Result<Self> {
        if disk_paths.len() != manifest.files.len() {
            bail!(
                "source path count ({}) does not match manifest files ({})",
                disk_paths.len(),
                manifest.files.len()
            );
        }
        Ok(Self {
            disk_paths,
            manifest,
        })
    }

    pub fn new(source: &Path, manifest: TransferManifest) -> Result<Self> {
        let parent_dir = source.parent().unwrap_or_else(|| Path::new("."));
        let mut disk_paths = Vec::with_capacity(manifest.files.len());
        for entry in &manifest.files {
            let path = if manifest.is_dir {
                parent_dir.join(sanitize_rel_path(&entry.rel_path)?)
            } else {
                source.to_path_buf()
            };
            disk_paths.push(path);
        }
        Self::from_paths(disk_paths, manifest)
    }

    pub fn manifest(&self) -> &TransferManifest {
        &self.manifest
    }

    pub fn disk_path(&self, file_index: usize) -> Option<&Path> {
        self.disk_paths.get(file_index).map(PathBuf::as_path)
    }

    pub fn read_chunk(&self, chunk_index: u32) -> Result<Bytes> {
        let (_, meta) = self
            .manifest
            .file_for_chunk(chunk_index)
            .ok_or_else(|| anyhow::anyhow!("chunk index {chunk_index} out of range"))?;
        let path = self
            .disk_path(meta.file_index as usize)
            .ok_or_else(|| anyhow::anyhow!("missing disk path for file {}", meta.file_index))?;

        let mut file = File::open(path)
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

use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{bail, Context, Result};

use crate::core::manifest::{sanitize_rel_path, TransferManifest};
use crate::core::resume::ChunkBitfield;

/// Thread-safe receiver that verifies per-chunk BLAKE3 hashes in memory, performs random-access
/// writes to `.warpdrop.part` files, persists an atomic bitfield, and finalizes verified files.
pub struct TransferReceiver {
    output_dir: PathBuf,
    manifest: TransferManifest,
    bitfield_path: PathBuf,
    bitfield: Mutex<ChunkBitfield>,
}

impl TransferReceiver {
    pub fn open(output_dir: &Path, manifest: TransferManifest) -> Result<Self> {
        manifest.validate()?;
        fs::create_dir_all(output_dir).with_context(|| {
            format!(
                "failed creating output directory '{}'",
                output_dir.display()
            )
        })?;

        let bitfield_path = output_dir.join(format!(".warpdrop-{}.bitfield", manifest.transfer_id));
        let mut bitfield = ChunkBitfield::load_or_new(
            &bitfield_path,
            &manifest.transfer_id,
            manifest.total_chunks(),
        )?;

        for entry in &manifest.files {
            let final_path = Self::final_file_path(output_dir, &entry.rel_path)?;
            let part_path = Self::part_file_path(output_dir, &entry.rel_path)?;
            if let Some(parent) = part_path.parent() {
                fs::create_dir_all(parent)?;
            }

            // If final file already exists and matches hash, mark all its chunks done.
            if final_path.exists() && verify_file_blake3(&final_path, entry.size, &entry.file_hash)?
            {
                for local in 0..entry.chunk_count {
                    bitfield.mark_done(entry.first_chunk + local);
                }
                continue;
            }

            // Ensure preallocated `.warpdrop.part` exists whenever chunks remain missing.
            let any_missing = (0..entry.chunk_count).any(|l| !bitfield.has(entry.first_chunk + l));
            if entry.size == 0 || any_missing || !part_path.exists() {
                // If `.part` was deleted externally, clear stale bits for this file.
                if !part_path.exists() {
                    let mut reset =
                        ChunkBitfield::new(&manifest.transfer_id, manifest.total_chunks());
                    for idx in 0..manifest.total_chunks() {
                        let in_this_file =
                            idx >= entry.first_chunk && idx < entry.first_chunk + entry.chunk_count;
                        if !in_this_file && bitfield.has(idx) {
                            reset.mark_done(idx);
                        }
                    }
                    bitfield = reset;
                }
                let f = OpenOptions::new()
                    .create(true)
                    .write(true)
                    .truncate(false)
                    .open(&part_path)?;
                if f.metadata()?.len() != entry.size {
                    f.set_len(entry.size)?;
                }
            }
        }

        bitfield.save_atomic(&bitfield_path)?;

        Ok(Self {
            output_dir: output_dir.to_path_buf(),
            manifest,
            bitfield_path,
            bitfield: Mutex::new(bitfield),
        })
    }

    pub fn manifest(&self) -> &TransferManifest {
        &self.manifest
    }

    pub fn bitfield_snapshot(&self) -> ChunkBitfield {
        self.bitfield
            .lock()
            .expect("bitfield mutex poisoned")
            .clone()
    }

    pub fn is_complete(&self) -> bool {
        self.bitfield
            .lock()
            .expect("bitfield mutex poisoned")
            .is_complete()
    }

    pub fn missing_chunks(&self) -> Vec<u32> {
        self.bitfield
            .lock()
            .expect("bitfield mutex poisoned")
            .missing_chunks()
    }

    /// Verifies `data` against the chunk's BLAKE3 digest in RAM, writes it at the exact offset
    /// in `.warpdrop.part`, and atomically updates the on-disk bitfield.
    pub fn write_chunk(&self, chunk_index: u32, data: &[u8]) -> Result<bool> {
        let (file_entry, meta) = self
            .manifest
            .file_for_chunk(chunk_index)
            .ok_or_else(|| anyhow::anyhow!("unknown chunk index {chunk_index}"))?;

        if data.len() != meta.len as usize {
            bail!(
                "chunk {chunk_index} size mismatch: expected {}, got {}",
                meta.len,
                data.len()
            );
        }

        let mut hasher = blake3::Hasher::new();
        hasher.update_rayon(data);
        let actual_hash = hasher.finalize().to_hex();
        if actual_hash.as_str() != meta.hash {
            bail!(
                "chunk {chunk_index} BLAKE3 mismatch: expected {}, got {}",
                meta.hash,
                actual_hash.as_str()
            );
        }

        if self
            .bitfield
            .lock()
            .expect("bitfield mutex poisoned")
            .has(chunk_index)
        {
            return Ok(false);
        }

        let part_path = Self::part_file_path(&self.output_dir, &file_entry.rel_path)?;
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&part_path)
            .with_context(|| format!("failed opening '{}'", part_path.display()))?;
        write_all_at(&mut file, data, meta.offset_in_file)?;

        let mut guard = self.bitfield.lock().expect("bitfield mutex poisoned");
        let newly_marked = guard.mark_done(chunk_index);
        if newly_marked {
            guard.save_atomic(&self.bitfield_path)?;
        }
        Ok(newly_marked)
    }

    /// Re-verifies full-file BLAKE3 hashes, atomically renames `.warpdrop.part` to final paths,
    /// and deletes the completed `.bitfield` state file.
    pub fn finalize(&self) -> Result<Vec<PathBuf>> {
        if !self.is_complete() {
            let missing = self.missing_chunks().len();
            bail!("cannot finalize: {missing} chunks still missing");
        }

        let mut finalized = Vec::with_capacity(self.manifest.files.len());
        for entry in &self.manifest.files {
            let final_path = Self::final_file_path(&self.output_dir, &entry.rel_path)?;
            let part_path = Self::part_file_path(&self.output_dir, &entry.rel_path)?;

            if part_path.exists() {
                if !verify_file_blake3(&part_path, entry.size, &entry.file_hash)? {
                    bail!(
                        "full-file BLAKE3 verification failed for '{}'",
                        entry.rel_path
                    );
                }
                fs::rename(&part_path, &final_path)?;
            } else if !final_path.exists()
                || !verify_file_blake3(&final_path, entry.size, &entry.file_hash)?
            {
                bail!("missing verified output for '{}'", entry.rel_path);
            }
            finalized.push(final_path);
        }

        if self.bitfield_path.exists() {
            let _ = fs::remove_file(&self.bitfield_path);
        }
        Ok(finalized)
    }

    fn final_file_path(output_dir: &Path, rel_path: &str) -> Result<PathBuf> {
        Ok(output_dir.join(sanitize_rel_path(rel_path)?))
    }

    fn part_file_path(output_dir: &Path, rel_path: &str) -> Result<PathBuf> {
        let mut p = Self::final_file_path(output_dir, rel_path)?.into_os_string();
        p.push(".warpdrop.part");
        Ok(PathBuf::from(p))
    }
}

fn verify_file_blake3(path: &Path, expected_size: u64, expected_hash: &str) -> Result<bool> {
    let mut f = File::open(path)?;
    if f.metadata()?.len() != expected_size {
        return Ok(false);
    }
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update_rayon(&buf[..n]);
    }
    Ok(hasher.finalize().to_hex().as_str() == expected_hash)
}

#[cfg(unix)]
fn write_all_at(file: &mut File, buf: &[u8], offset: u64) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    file.write_all_at(buf, offset)
}

#[cfg(not(unix))]
fn write_all_at(file: &mut File, buf: &[u8], offset: u64) -> std::io::Result<()> {
    use std::io::{Seek, SeekFrom, Write};
    file.seek(SeekFrom::Start(offset))?;
    file.write_all(buf)
}

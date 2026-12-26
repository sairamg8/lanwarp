use std::fs;
use std::path::Path;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::core::manifest::TransferManifest;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedBitfield {
    transfer_id: String,
    total_chunks: u32,
    bits_hex: String,
}

/// Compact packed-bit tracker recording verified chunks on disk for crash-safe resume.
#[derive(Debug, Clone)]
pub struct ChunkBitfield {
    transfer_id: String,
    total_chunks: u32,
    bits: Vec<u8>,
    completed_count: u32,
}

impl ChunkBitfield {
    pub fn new(transfer_id: impl Into<String>, total_chunks: u32) -> Self {
        let byte_len = (total_chunks as usize).div_ceil(8);
        Self {
            transfer_id: transfer_id.into(),
            total_chunks,
            bits: vec![0u8; byte_len],
            completed_count: 0,
        }
    }

    pub fn load_or_new(path: &Path, transfer_id: &str, total_chunks: u32) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::new(transfer_id, total_chunks));
        }
        let raw = fs::read_to_string(path)
            .with_context(|| format!("failed reading bitfield '{}'", path.display()))?;
        let parsed: PersistedBitfield = serde_json::from_str(&raw)
            .with_context(|| format!("corrupt bitfield JSON in '{}'", path.display()))?;
        if parsed.transfer_id != transfer_id || parsed.total_chunks != total_chunks {
            bail!(
                "bitfield mismatch: expected ({transfer_id}, {total_chunks}), got ({}, {})",
                parsed.transfer_id,
                parsed.total_chunks
            );
        }
        let bytes = hex::decode(&parsed.bits_hex).context("invalid hex in persisted bitfield")?;
        Self::from_raw_bytes(transfer_id, total_chunks, bytes)
    }

    pub fn from_raw_bytes(transfer_id: &str, total_chunks: u32, mut bits: Vec<u8>) -> Result<Self> {
        let expected_len = (total_chunks as usize).div_ceil(8);
        if bits.len() != expected_len {
            bail!(
                "bitfield byte length {} does not match expected {expected_len}",
                bits.len()
            );
        }
        // Clear trailing unused bits in the final byte so count_ones stays exact.
        let rem = total_chunks % 8;
        if rem != 0 {
            if let Some(last) = bits.last_mut() {
                *last &= (1u8 << rem) - 1;
            }
        }
        let completed_count = bits.iter().map(|b| b.count_ones()).sum();
        Ok(Self {
            transfer_id: transfer_id.to_string(),
            total_chunks,
            bits,
            completed_count,
        })
    }

    pub fn as_raw_bytes(&self) -> &[u8] {
        &self.bits
    }

    pub fn has(&self, index: u32) -> bool {
        if index >= self.total_chunks {
            return false;
        }
        let byte = self.bits[(index / 8) as usize];
        (byte & (1u8 << (index % 8))) != 0
    }

    /// Marks `index` verified; returns `true` if newly marked, `false` if already present.
    pub fn mark_done(&mut self, index: u32) -> bool {
        if index >= self.total_chunks || self.has(index) {
            return false;
        }
        self.bits[(index / 8) as usize] |= 1u8 << (index % 8);
        self.completed_count += 1;
        true
    }

    pub fn completed_chunks(&self) -> u32 {
        self.completed_count
    }

    pub fn total_chunks(&self) -> u32 {
        self.total_chunks
    }

    pub fn is_complete(&self) -> bool {
        self.completed_count == self.total_chunks
    }

    pub fn missing_chunks(&self) -> Vec<u32> {
        (0..self.total_chunks).filter(|&i| !self.has(i)).collect()
    }

    pub fn completed_bytes(&self, manifest: &TransferManifest) -> u64 {
        manifest
            .chunks
            .iter()
            .filter(|c| self.has(c.index))
            .map(|c| c.len as u64)
            .sum()
    }

    /// Persists the bitfield atomically via write-temp-then-rename.
    pub fn save_atomic(&self, path: &Path) -> Result<()> {
        let payload = PersistedBitfield {
            transfer_id: self.transfer_id.clone(),
            total_chunks: self.total_chunks,
            bits_hex: hex::encode(&self.bits),
        };
        let json = serde_json::to_vec_pretty(&payload)?;
        let tmp = path.with_extension("bitfield.tmp");
        fs::write(&tmp, json)
            .with_context(|| format!("failed writing temp bitfield '{}'", tmp.display()))?;
        fs::rename(&tmp, path)
            .with_context(|| format!("failed renaming bitfield to '{}'", path.display()))?;
        Ok(())
    }
}

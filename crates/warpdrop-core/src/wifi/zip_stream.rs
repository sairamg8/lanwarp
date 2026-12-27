use std::fs::File;
use std::io::{self, Read};
use std::path::PathBuf;

use axum::body::Body;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use tokio::io::AsyncWriteExt;
use tokio_util::io::ReaderStream;

const LOCAL_FILE_SIG: u32 = 0x0403_4b50;
const DATA_DESC_SIG: u32 = 0x0807_4b50;
const CENTRAL_FILE_SIG: u32 = 0x0201_4b50;
const ZIP64_EOCD_SIG: u32 = 0x0606_4b50;
const ZIP64_LOCATOR_SIG: u32 = 0x0706_4b50;
const EOCD_SIG: u32 = 0x0605_4b50;
const FLAGS_UTF8_DD: u16 = 0x0808;
const STREAM_BUF_LEN: usize = 256 * 1024;
const U32_MAX: u64 = u32::MAX as u64;
const U16_MAX: u64 = u16::MAX as u64;

#[derive(Debug, Clone)]
pub struct ZipInput {
    pub archive_path: String,
    pub disk_path: PathBuf,
}

struct CentralEntry {
    name: Vec<u8>,
    crc32: u32,
    size: u64,
    offset: u64,
}

/// Streams a ZIP/ZIP64 archive (Store method, zero temp files, bounded RAM) over HTTP.
pub fn stream_zip_response(filename: &str, entries: Vec<ZipInput>) -> Response {
    let safe_name = sanitize_zip_filename(filename);
    let disposition = format!("attachment; filename=\"{safe_name}\"");
    let (writer, reader) = tokio::io::duplex(512 * 1024);

    tokio::task::spawn_blocking(move || {
        let handle = tokio::runtime::Handle::current();
        let mut sink = DuplexSink { writer, handle };
        let _ = write_zip_stream(&entries, &mut sink);
    });

    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/zip".to_string()),
            (header::CONTENT_DISPOSITION, disposition),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        Body::from_stream(ReaderStream::new(reader)),
    )
        .into_response()
}

struct DuplexSink {
    writer: tokio::io::DuplexStream,
    handle: tokio::runtime::Handle,
}

impl DuplexSink {
    fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
        self.handle.block_on(self.writer.write_all(data))
    }
}

fn write_zip_stream(entries: &[ZipInput], out: &mut DuplexSink) -> io::Result<()> {
    let mut central = Vec::with_capacity(entries.len());
    let mut offset = 0u64;
    let mut buf = vec![0u8; STREAM_BUF_LEN];

    for entry in entries {
        let mut file = match File::open(&entry.disk_path) {
            Ok(f) => f,
            Err(_) => continue,
        };
        let meta = match file.metadata() {
            Ok(m) if m.is_file() => m,
            _ => continue,
        };
        let expected_size = meta.len();
        let name = entry.archive_path.replace('\\', "/").into_bytes();
        let entry_offset = offset;
        let use_z64_local = expected_size >= U32_MAX;

        // Local file header (version 4.5 for ZIP64 data descriptor safety).
        let mut lfh = Vec::with_capacity(30 + name.len());
        push_u32(&mut lfh, LOCAL_FILE_SIG);
        push_u16(&mut lfh, if use_z64_local { 45 } else { 20 });
        push_u16(&mut lfh, FLAGS_UTF8_DD);
        push_u16(&mut lfh, 0); // method = Store
        push_u16(&mut lfh, 0); // mod time
        push_u16(&mut lfh, 0x5421); // mod date (2022-01-01)
        push_u32(&mut lfh, 0); // crc32 (in data descriptor)
        push_u32(&mut lfh, 0); // compressed size (in data descriptor)
        push_u32(&mut lfh, 0); // uncompressed size (in data descriptor)
        push_u16(&mut lfh, name.len() as u16);
        push_u16(&mut lfh, 0); // extra len
        lfh.extend_from_slice(&name);
        out.write_all(&lfh)?;
        offset += lfh.len() as u64;

        let mut crc = Crc32::new();
        let mut written = 0u64;
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            crc.update(&buf[..n]);
            out.write_all(&buf[..n])?;
            written += n as u64;
        }
        offset += written;

        let final_crc = crc.finalize();
        let mut dd = Vec::with_capacity(24);
        push_u32(&mut dd, DATA_DESC_SIG);
        push_u32(&mut dd, final_crc);
        if use_z64_local || written >= U32_MAX {
            push_u64(&mut dd, written);
            push_u64(&mut dd, written);
        } else {
            push_u32(&mut dd, written as u32);
            push_u32(&mut dd, written as u32);
        }
        out.write_all(&dd)?;
        offset += dd.len() as u64;

        central.push(CentralEntry {
            name,
            crc32: final_crc,
            size: written,
            offset: entry_offset,
        });
    }

    let cd_start = offset;
    let mut cd_size = 0u64;
    for ce in &central {
        let need_size = ce.size >= U32_MAX;
        let need_off = ce.offset >= U32_MAX;
        let mut extra = Vec::new();
        if need_size || need_off {
            push_u16(&mut extra, 0x0001); // ZIP64 extended info ID
            let payload_len = (if need_size { 16 } else { 0 }) + (if need_off { 8 } else { 0 });
            push_u16(&mut extra, payload_len);
            if need_size {
                push_u64(&mut extra, ce.size);
                push_u64(&mut extra, ce.size);
            }
            if need_off {
                push_u64(&mut extra, ce.offset);
            }
        }

        let mut cdh = Vec::with_capacity(46 + ce.name.len() + extra.len());
        push_u32(&mut cdh, CENTRAL_FILE_SIG);
        push_u16(&mut cdh, 45); // version made by
        push_u16(&mut cdh, if need_size || need_off { 45 } else { 20 });
        push_u16(&mut cdh, FLAGS_UTF8_DD);
        push_u16(&mut cdh, 0); // Store
        push_u16(&mut cdh, 0);
        push_u16(&mut cdh, 0x5421);
        push_u32(&mut cdh, ce.crc32);
        push_u32(&mut cdh, if need_size { u32::MAX } else { ce.size as u32 });
        push_u32(&mut cdh, if need_size { u32::MAX } else { ce.size as u32 });
        push_u16(&mut cdh, ce.name.len() as u16);
        push_u16(&mut cdh, extra.len() as u16);
        push_u16(&mut cdh, 0); // comment len
        push_u16(&mut cdh, 0); // disk number
        push_u16(&mut cdh, 0); // internal attrs
        push_u32(&mut cdh, 0); // external attrs
        push_u32(&mut cdh, if need_off { u32::MAX } else { ce.offset as u32 });
        cdh.extend_from_slice(&ce.name);
        cdh.extend_from_slice(&extra);
        out.write_all(&cdh)?;
        cd_size += cdh.len() as u64;
    }

    let count = central.len() as u64;
    let need_z64_eocd = count >= U16_MAX || cd_size >= U32_MAX || cd_start >= U32_MAX;
    if need_z64_eocd {
        let z64_eocd_offset = cd_start + cd_size;
        let mut z64 = Vec::with_capacity(56);
        push_u32(&mut z64, ZIP64_EOCD_SIG);
        push_u64(&mut z64, 44);
        push_u16(&mut z64, 45);
        push_u16(&mut z64, 45);
        push_u32(&mut z64, 0);
        push_u32(&mut z64, 0);
        push_u64(&mut z64, count);
        push_u64(&mut z64, count);
        push_u64(&mut z64, cd_size);
        push_u64(&mut z64, cd_start);
        out.write_all(&z64)?;

        let mut loc = Vec::with_capacity(20);
        push_u32(&mut loc, ZIP64_LOCATOR_SIG);
        push_u32(&mut loc, 0);
        push_u64(&mut loc, z64_eocd_offset);
        push_u32(&mut loc, 1);
        out.write_all(&loc)?;
    }

    let mut eocd = Vec::with_capacity(22);
    push_u32(&mut eocd, EOCD_SIG);
    push_u16(&mut eocd, 0);
    push_u16(&mut eocd, 0);
    push_u16(
        &mut eocd,
        if need_z64_eocd {
            u16::MAX
        } else {
            count as u16
        },
    );
    push_u16(
        &mut eocd,
        if need_z64_eocd {
            u16::MAX
        } else {
            count as u16
        },
    );
    push_u32(
        &mut eocd,
        if need_z64_eocd {
            u32::MAX
        } else {
            cd_size as u32
        },
    );
    push_u32(
        &mut eocd,
        if need_z64_eocd {
            u32::MAX
        } else {
            cd_start as u32
        },
    );
    push_u16(&mut eocd, 0);
    out.write_all(&eocd)?;
    Ok(())
}

fn sanitize_zip_filename(name: &str) -> String {
    let base = name
        .replace(['"', '\\', '/', '\r', '\n'], "_")
        .trim()
        .to_string();
    let trimmed = if base.is_empty() {
        "warpdrop.zip".to_string()
    } else if base.to_ascii_lowercase().ends_with(".zip") {
        base
    } else {
        format!("{base}.zip")
    };
    trimmed
}

fn push_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn push_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

struct Crc32(u32);

impl Crc32 {
    fn new() -> Self {
        Self(0xFFFF_FFFF)
    }

    fn update(&mut self, data: &[u8]) {
        let mut c = self.0;
        for &byte in data {
            c ^= byte as u32;
            for _ in 0..8 {
                let mask = (c & 1).wrapping_neg();
                c = (c >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        self.0 = c;
    }

    fn finalize(self) -> u32 {
        !self.0
    }
}

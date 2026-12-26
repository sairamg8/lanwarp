use std::fs;
use std::sync::Arc;
use std::thread;

use tempfile::tempdir;
use warpdrop_core::core::{build_manifest, sanitize_rel_path, SourceReader, TransferReceiver};

#[test]
fn resumable_out_of_order_directory_transfer_and_corruption_rejection() {
    let src_root = tempdir().unwrap();
    let dst_root = tempdir().unwrap();

    let bundle = src_root.path().join("project-bundle");
    fs::create_dir_all(bundle.join("nested/deep")).unwrap();

    // Multi-MiB payload + nested file + zero-byte file
    let big_payload: Vec<u8> = (0..(5 * 1024 * 1024 + 1337))
        .map(|i| ((i * 31 + 17) % 251) as u8)
        .collect();
    fs::write(bundle.join("archive.bin"), &big_payload).unwrap();
    fs::write(
        bundle.join("nested/deep/readme.txt"),
        b"hello across networks",
    )
    .unwrap();
    fs::write(bundle.join("nested/empty.touch"), b"").unwrap();

    // Use 512 KiB chunks so we exercise ~12 chunks across multiple files
    let chunk_size = 512 * 1024;
    let manifest = build_manifest(&bundle, chunk_size).unwrap();
    assert!(manifest.total_chunks() >= 12);
    let reader = SourceReader::new(&bundle, manifest.clone()).unwrap();

    // Phase 1: Receive only odd-numbered chunks out-of-order, then drop receiver ("crash")
    {
        let rx = TransferReceiver::open(dst_root.path(), manifest.clone()).unwrap();
        let mut odd: Vec<u32> = (0..manifest.total_chunks())
            .filter(|i| i % 2 == 1)
            .rev()
            .collect();

        // Corrupt bytes must be rejected without marking the bitfield
        let target_idx = odd[0];
        let mut bad = reader.read_chunk(target_idx).unwrap().to_vec();
        bad[0] ^= 0xFF;
        assert!(rx.write_chunk(target_idx, &bad).is_err());
        assert!(!rx.bitfield_snapshot().has(target_idx));

        for idx in odd.drain(..) {
            let bytes = reader.read_chunk(idx).unwrap();
            assert!(rx.write_chunk(idx, &bytes).unwrap());
        }
        assert!(!rx.is_complete());
        assert!(rx.finalize().is_err());
    }

    // Phase 2: Re-open from disk bitfield and finish remaining missing chunks in parallel threads
    let rx = Arc::new(TransferReceiver::open(dst_root.path(), manifest.clone()).unwrap());
    let missing = rx.missing_chunks();
    assert!(missing.iter().all(|i| i % 2 == 0));

    let mut handles = Vec::new();
    for idx in missing {
        let rx_cl = Arc::clone(&rx);
        let reader_cl = reader.clone();
        handles.push(thread::spawn(move || {
            let bytes = reader_cl.read_chunk(idx).unwrap();
            rx_cl.write_chunk(idx, &bytes).unwrap();
        }));
    }
    for h in handles {
        h.join().unwrap();
    }

    assert!(rx.is_complete());
    let paths = rx.finalize().unwrap();
    assert_eq!(paths.len(), 3);

    // Verify exact output bytes and bitfield cleanup
    assert_eq!(
        fs::read(dst_root.path().join("project-bundle/archive.bin")).unwrap(),
        big_payload
    );
    assert_eq!(
        fs::read(
            dst_root
                .path()
                .join("project-bundle/nested/deep/readme.txt")
        )
        .unwrap(),
        b"hello across networks"
    );
    assert_eq!(
        fs::read(dst_root.path().join("project-bundle/nested/empty.touch")).unwrap(),
        b""
    );
    let bitfield_file = dst_root
        .path()
        .join(format!(".warpdrop-{}.bitfield", manifest.transfer_id));
    assert!(!bitfield_file.exists());
}

#[test]
fn rejects_path_traversal_segments() {
    assert!(sanitize_rel_path("../etc/passwd").is_err());
    assert!(sanitize_rel_path("foo/../../bar").is_err());
    assert!(sanitize_rel_path("/abs/path").is_err());
    assert!(sanitize_rel_path("back\\slash").is_err());
    assert!(sanitize_rel_path("C:/windows").is_err());
    assert!(sanitize_rel_path("safe/nested/file.bin").is_ok());
}

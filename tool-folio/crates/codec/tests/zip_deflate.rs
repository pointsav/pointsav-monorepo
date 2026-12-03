// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! ZIP writer with compressed entries (task F1.5).

// Test code only: the deny set protects shipped code paths, not assertions.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::type_complexity,
    clippy::manual_repeat_n,
    clippy::too_many_lines,
    clippy::manual_is_multiple_of,
    clippy::panic,
    clippy::doc_markdown,
    clippy::similar_names,
    clippy::many_single_char_names
)]

#[path = "common/gen.rs"]
mod gen;

use tool_folio_codec::{crc32, Level, ZipArchive, ZipWriter};
use tool_folio_core::{FolioError, Limits};

fn sample(level: Level) -> Vec<u8> {
    let mut w = ZipWriter::with_compression(Limits::default(), level);
    w.add("a.txt", &gen::text(1, 20_000)).unwrap();
    w.add("dir/zeros.bin", &vec![0_u8; 70_000]).unwrap();
    w.add("random.bin", &gen::Rng(3).bytes(5000)).unwrap();
    w.add("empty", b"").unwrap();
    w.add("caf\u{e9}.txt", b"hello hello hello hello hello hello")
        .unwrap();
    w.add("tiny", b"x").unwrap();
    w.finish().unwrap()
}

/// The method field of the local header of the entry whose header starts at `at`.
fn method_at(zip: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([zip[at + 8], zip[at + 9]])
}

// REQ: FOLIO-REQ-080
#[test]
fn deflated_entries_read_back_through_the_zip_reader() {
    for level in [Level::Fast, Level::Default] {
        let zip = sample(level);
        let z = ZipArchive::parse(&zip, &Limits::default()).unwrap();
        assert_eq!(z.entries().len(), 6);
        let read = |n: &str| z.read(z.find(n).unwrap()).unwrap();
        assert_eq!(read("a.txt"), gen::text(1, 20_000));
        assert_eq!(read("dir/zeros.bin"), vec![0_u8; 70_000]);
        assert_eq!(read("random.bin"), gen::Rng(3).bytes(5000));
        assert_eq!(read("empty"), b"");
        assert_eq!(read("tiny"), b"x");
        assert_eq!(
            read("caf\u{e9}.txt"),
            b"hello hello hello hello hello hello"
        );
        assert!(zip.len() < 20_000, "{level:?}: {} bytes", zip.len());
    }
}

// REQ: FOLIO-REQ-080
#[test]
fn compression_is_per_entry_and_only_when_it_shrinks() {
    let zip = sample(Level::Default);
    let z = ZipArchive::parse(&zip, &Limits::default()).unwrap();
    // The first local header is at offset 0; walk the headers by their sizes.
    let mut at = 0;
    let mut methods = Vec::new();
    for e in z.entries() {
        assert_eq!(&zip[at..at + 4], b"PK\x03\x04");
        let method = method_at(&zip, at);
        let csize = u32::from_le_bytes(zip[at + 18..at + 22].try_into().unwrap()) as usize;
        let size = u32::from_le_bytes(zip[at + 22..at + 26].try_into().unwrap()) as usize;
        let crc = u32::from_le_bytes(zip[at + 14..at + 18].try_into().unwrap());
        assert_eq!(size, z.read(e).unwrap().len());
        assert_eq!(crc, crc32(&z.read(e).unwrap()));
        assert_eq!(
            u16::from_le_bytes([zip[at + 4], zip[at + 5]]),
            20,
            "version needed"
        );
        let flags = u16::from_le_bytes([zip[at + 6], zip[at + 7]]);
        assert_eq!(flags, if e.name().is_ascii() { 0 } else { 0x0800 });
        if method == 0 {
            assert_eq!(csize, size);
        } else {
            assert!(csize < size);
        }
        methods.push((e.name().to_string(), method));
        at += 30 + e.name().len() + csize;
    }
    let m = |n: &str| methods.iter().find(|(x, _)| x == n).unwrap().1;
    assert_eq!(m("a.txt"), 8);
    assert_eq!(m("dir/zeros.bin"), 8);
    assert_eq!(m("random.bin"), 0, "incompressible stays stored");
    assert_eq!(m("empty"), 0);
    assert_eq!(m("tiny"), 0);
}

// REQ: FOLIO-REQ-080
// REQ: FOLIO-REQ-081
#[test]
fn the_default_writer_still_stores_and_output_is_deterministic() {
    let mut w = ZipWriter::new(Limits::default());
    w.add("a.txt", &gen::text(1, 20_000)).unwrap();
    let plain = w.finish().unwrap();
    let mut w = ZipWriter::with_compression(Limits::default(), Level::Store);
    w.add("a.txt", &gen::text(1, 20_000)).unwrap();
    assert_eq!(plain, w.finish().unwrap());
    assert_eq!(method_at(&plain, 0), 0);
    assert_eq!(plain.len(), 30 + 5 + 20_000 + 46 + 5 + 22);
    for level in [Level::Fast, Level::Default] {
        assert_eq!(sample(level), sample(level));
    }
    assert_ne!(sample(Level::Fast), sample(Level::Default));
}

// REQ: FOLIO-REQ-080
// REQ: FOLIO-REQ-081
#[test]
fn limits_count_uncompressed_sizes_but_the_file_cap_counts_compressed_bytes() {
    let zeros = vec![0_u8; 1 << 20];
    // A 1 MiB entry that deflates to about a kilobyte fits a 4 KiB file cap; stored it cannot.
    let tiny_file = Limits::default().with_max_file_bytes(4096);
    let mut w = ZipWriter::with_compression(tiny_file, Level::Default);
    w.add("z", &zeros).unwrap();
    let zip = w.finish().unwrap();
    assert!(zip.len() < 4096);
    let read = ZipArchive::parse(&zip, &Limits::default()).unwrap();
    assert_eq!(read.read(read.find("z").unwrap()).unwrap(), zeros);
    let mut w = ZipWriter::new(tiny_file);
    assert!(matches!(w.add("z", &zeros), Err(FolioError::Limit(_))));
    // The entry and total caps are about uncompressed size.
    let mut w = ZipWriter::with_compression(
        Limits::default().with_max_entry_bytes((1 << 20) - 1),
        Level::Default,
    );
    assert!(matches!(w.add("z", &zeros), Err(FolioError::Limit(_))));
    let mut w = ZipWriter::with_compression(
        Limits::default().with_max_total_bytes(1 << 20),
        Level::Default,
    );
    w.add("z", &zeros).unwrap();
    assert!(matches!(w.add("y", b"x"), Err(FolioError::Limit(_))));
    // The reader's own entry cap still stops a deflated entry that declares too much.
    let zip = sample(Level::Default);
    let r = ZipArchive::parse(&zip, &Limits::default().with_max_entry_bytes(69_999));
    assert!(matches!(r, Err(FolioError::Limit(_))));
}

// REQ: FOLIO-REQ-080
// REQ: FOLIO-REQ-004
#[test]
fn a_corrupted_deflated_archive_never_panics() {
    let mut w = ZipWriter::with_compression(Limits::default(), Level::Default);
    w.add("a.txt", &gen::text(2, 3000)).unwrap();
    w.add("b.bin", &vec![7_u8; 3000]).unwrap();
    let zip = w.finish().unwrap();
    for i in 0..zip.len() {
        for mask in [0xFF_u8, 0x01, 0x80] {
            let mut c = zip.clone();
            c[i] ^= mask;
            if let Ok(a) = ZipArchive::parse(&c, &Limits::default()) {
                for e in a.entries() {
                    let _ = a.read(e);
                }
            }
        }
    }
}

// REQ: FOLIO-REQ-080
// REQ: FOLIO-REQ-081
#[test]
fn an_entry_whose_deflated_form_would_break_the_cap_is_stored_when_that_fits() {
    // Incompressible data of 9996 bytes: its deflated form (stored blocks plus a 5-byte header) is
    // 10001 bytes, one over this file cap, while the stored entry itself fits.
    let data = gen::Rng(5).bytes(9_996);
    let cap = Limits::default().with_max_file_bytes(10_000);
    for level in [Level::Fast, Level::Default] {
        let mut w = ZipWriter::with_compression(cap, level);
        w.add("r.bin", &data).unwrap();
    }
    // An entry too big to store is still refused.
    let mut w = ZipWriter::with_compression(cap, Level::Default);
    assert!(matches!(
        w.add("r.bin", &gen::Rng(5).bytes(10_001)),
        Err(FolioError::Limit(_))
    ));
    // Roomier cap: the finished archive stores the entry (method 0) and reads back.
    let roomy = Limits::default().with_max_file_bytes(10_200);
    let mut w = ZipWriter::with_compression(roomy, Level::Default);
    w.add("r.bin", &data).unwrap();
    let zip = w.finish().unwrap();
    assert_eq!(method_at(&zip, 0), 0);
    let z = ZipArchive::parse(&zip, &Limits::default()).unwrap();
    assert_eq!(z.read(z.find("r.bin").unwrap()).unwrap(), data);
}

/// Writes archives for the manual oracle (Python `zipfile.testzip`, `unzip -t`) when
/// `FOLIO_ZIP_DUMP` names a directory. Ignored by default.
#[test]
#[ignore = "manual oracle: set FOLIO_ZIP_DUMP to an empty directory"]
fn dump_archives_for_python_zipfile() {
    let dir = std::path::PathBuf::from(std::env::var("FOLIO_ZIP_DUMP").unwrap());
    for (tag, level) in [
        ("store", Level::Store),
        ("fast", Level::Fast),
        ("default", Level::Default),
    ] {
        std::fs::write(dir.join(format!("sample-{tag}.zip")), sample(level)).unwrap();
    }
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! JPEG header parser tests (task F1.7).

// Test code only: the deny set protects shipped code paths, not assertions.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]

use tool_folio_codec::parse_jpeg_header;
use tool_folio_core::{FolioError, Limits};

/// A marker segment: `FF marker`, big-endian length, payload.
fn seg(marker: u8, payload: &[u8]) -> Vec<u8> {
    let mut v = vec![0xFF, marker];
    v.extend_from_slice(&u16::try_from(payload.len() + 2).unwrap().to_be_bytes());
    v.extend_from_slice(payload);
    v
}

/// A frame header payload.
fn frame(precision: u8, h: u16, w: u16, comps: u8) -> Vec<u8> {
    let mut p = vec![precision];
    p.extend_from_slice(&h.to_be_bytes());
    p.extend_from_slice(&w.to_be_bytes());
    p.push(comps);
    for i in 0..comps {
        p.extend_from_slice(&[i + 1, 0x11, 0]);
    }
    p
}

/// SOI, JFIF, the given frame segment, then a scan header.
fn file(marker: u8, payload: &[u8]) -> Vec<u8> {
    let mut v = vec![0xFF, 0xD8];
    v.extend(seg(0xE0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0"));
    v.extend(seg(marker, payload));
    v.extend(seg(0xDA, &[1, 1, 0, 0, 0x3F, 0]));
    v
}

// REQ: FOLIO-REQ-020
#[test]
fn reads_baseline_and_progressive_frames() {
    let info = parse_jpeg_header(&file(0xC0, &frame(8, 480, 640, 3)), &Limits::default()).unwrap();
    assert_eq!(
        (
            info.width(),
            info.height(),
            info.components(),
            info.precision()
        ),
        (640, 480, 3, 8)
    );
    assert!(!info.progressive());
    let info = parse_jpeg_header(&file(0xC2, &frame(8, 10, 20, 1)), &Limits::default()).unwrap();
    assert!(info.progressive());
    assert_eq!(
        (info.width(), info.height(), info.components()),
        (20, 10, 1)
    );
    assert_eq!(info.adobe_transform(), None);
    let info = parse_jpeg_header(&file(0xC1, &frame(8, 5, 5, 4)), &Limits::default()).unwrap();
    assert_eq!(info.components(), 4);
}

// REQ: FOLIO-REQ-020
#[test]
fn reads_the_adobe_transform_flag() {
    let mut v = vec![0xFF, 0xD8];
    v.extend(seg(0xEE, b"Adobe\0\x64\0\0\0\0\x02"));
    v.extend(seg(0xC0, &frame(8, 4, 4, 4)));
    v.extend(seg(0xDA, &[1, 1, 0, 0, 0x3F, 0]));
    let info = parse_jpeg_header(&v, &Limits::default()).unwrap();
    assert_eq!(info.adobe_transform(), Some(2));
}

// REQ: FOLIO-REQ-020
#[test]
fn tolerates_fill_bytes_before_markers() {
    let mut v = vec![0xFF, 0xD8, 0xFF, 0xFF];
    v.extend(seg(0xC0, &frame(8, 3, 3, 3))[1..].iter());
    v.extend(seg(0xDA, &[1, 1, 0, 0, 0x3F, 0]));
    assert!(parse_jpeg_header(&v, &Limits::default()).is_ok());
}

// REQ: FOLIO-REQ-020
#[test]
fn rejects_unsupported_and_invalid_frames() {
    for m in [0xC3_u8, 0xC5, 0xC9, 0xCF] {
        let r = parse_jpeg_header(&file(m, &frame(8, 4, 4, 3)), &Limits::default());
        assert!(
            matches!(r, Err(FolioError::Unsupported(_))),
            "marker {m:#x}"
        );
    }
    for bad in [frame(8, 0, 4, 3), frame(8, 4, 0, 3)] {
        assert!(matches!(
            parse_jpeg_header(&file(0xC0, &bad), &Limits::default()),
            Err(FolioError::Malformed(_))
        ));
    }
    assert!(matches!(
        parse_jpeg_header(&file(0xC0, &frame(8, 4, 4, 2)), &Limits::default()),
        Err(FolioError::Unsupported(_))
    ));
    assert!(matches!(
        parse_jpeg_header(&file(0xC0, &frame(16, 4, 4, 3)), &Limits::default()),
        Err(FolioError::Unsupported(_))
    ));
    assert!(
        parse_jpeg_header(&[0xFF, 0xD8, 0xFF, 0xD9], &Limits::default()).is_err(),
        "no frame"
    );
    assert!(
        parse_jpeg_header(&[0x89, 0x50], &Limits::default()).is_err(),
        "no SOI"
    );
    assert!(parse_jpeg_header(&[], &Limits::default()).is_err());
}

// REQ: FOLIO-REQ-006
// REQ: FOLIO-REQ-020
#[test]
fn pixel_and_file_limits_hold_at_limit_and_fail_at_limit_plus_one() {
    let v = file(0xC0, &frame(8, 100, 200, 3));
    assert!(parse_jpeg_header(&v, &Limits::default().with_max_image_pixels(20_000)).is_ok());
    let r = parse_jpeg_header(&v, &Limits::default().with_max_image_pixels(19_999));
    assert_eq!(r.unwrap_err(), FolioError::Limit("image pixels"));
    assert!(parse_jpeg_header(&v, &Limits::default().with_max_file_bytes(v.len())).is_ok());
    assert!(matches!(
        parse_jpeg_header(&v, &Limits::default().with_max_file_bytes(v.len() - 1)),
        Err(FolioError::Limit(_))
    ));
}

// REQ: FOLIO-REQ-020
// REQ: FOLIO-REQ-004
#[test]
fn every_truncation_and_corruption_is_handled_without_panic() {
    let v = file(0xC0, &frame(8, 480, 640, 3));
    for cut in 0..v.len() - 8 {
        assert!(
            parse_jpeg_header(&v[..cut], &Limits::default()).is_err(),
            "cut {cut}"
        );
    }
    assert!(
        parse_jpeg_header(&v[..v.len() - 8], &Limits::default()).is_ok(),
        "stops at the scan marker"
    );
    for i in 0..v.len() {
        for mask in [0xFF_u8, 0x01, 0x80] {
            let mut c = v.clone();
            c[i] ^= mask;
            let _ = parse_jpeg_header(&c, &Limits::default());
        }
    }
    let mut bad_len = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x01];
    bad_len.extend_from_slice(&[0; 8]);
    assert!(
        parse_jpeg_header(&bad_len, &Limits::default()).is_err(),
        "segment length below 2"
    );
}

// REQ: FOLIO-REQ-020
#[test]
fn rejects_duplicate_frames_bad_lengths_and_bad_sampling() {
    let mut dup = vec![0xFF, 0xD8];
    dup.extend(seg(0xC0, &frame(8, 10, 10, 3)));
    dup.extend(seg(0xC0, &frame(8, 200, 100, 3)));
    dup.extend(seg(0xDA, &[1, 1, 0, 0, 0x3F, 0]));
    assert_eq!(
        parse_jpeg_header(&dup, &Limits::default()).unwrap_err(),
        FolioError::Malformed("duplicate frame header")
    );
    let mut long = frame(8, 4, 4, 3);
    long.push(0);
    assert!(
        parse_jpeg_header(&file(0xC0, &long), &Limits::default()).is_err(),
        "extra payload"
    );
    let mut short = frame(8, 4, 4, 3);
    short.pop();
    assert!(
        parse_jpeg_header(&file(0xC0, &short), &Limits::default()).is_err(),
        "short payload"
    );
    for hv in [0x00_u8, 0x01, 0x10, 0x51, 0xFF] {
        let mut f = frame(8, 4, 4, 3);
        f[7] = hv;
        assert!(
            parse_jpeg_header(&file(0xC0, &f), &Limits::default()).is_err(),
            "sampling {hv:#x}"
        );
    }
    let mut q = frame(8, 4, 4, 3);
    q[8] = 4;
    assert!(
        parse_jpeg_header(&file(0xC0, &q), &Limits::default()).is_err(),
        "quantisation selector 4"
    );
}

// REQ: FOLIO-REQ-020
#[test]
fn accepts_twelve_bit_extended_and_progressive_frames() {
    for m in [0xC1_u8, 0xC2] {
        let info = parse_jpeg_header(&file(m, &frame(12, 8, 8, 1)), &Limits::default()).unwrap();
        assert_eq!(info.precision(), 12);
    }
    assert!(
        parse_jpeg_header(&file(0xC0, &frame(12, 8, 8, 1)), &Limits::default()).is_err(),
        "12-bit baseline"
    );
}

const RGB_FILE: &[u8] = include_bytes!("../../pdf/tests/data/rgb-baseline.jpg");
const PROGRESSIVE_FILE: &[u8] = include_bytes!("../../pdf/tests/data/progressive.jpg");
const TRAILER_FILE: &[u8] = include_bytes!("../../pdf/tests/data/rgb-baseline-trailer.jpg");

/// A minimal JPEG whose scan data is `entropy`, ending with the end-of-image marker.
fn with_scan(entropy: &[u8]) -> Vec<u8> {
    let mut v = vec![0xFF, 0xD8];
    v.extend(seg(0xC0, &frame(8, 4, 4, 1)));
    v.extend(seg(0xDA, &[1, 1, 0, 0, 0x3F, 0]));
    v.extend_from_slice(entropy);
    v.extend_from_slice(&[0xFF, 0xD9]);
    v
}

// REQ: FOLIO-REQ-070
#[test]
fn the_end_of_a_jpeg_is_found_by_walking_its_markers_whatever_follows() {
    use tool_folio_codec::jpeg_end;
    assert_eq!(jpeg_end(RGB_FILE).unwrap(), RGB_FILE.len());
    assert_eq!(jpeg_end(PROGRESSIVE_FILE).unwrap(), PROGRESSIVE_FILE.len());
    // Any trailer is allowed, 31, 33 or 200 bytes, with or without an `FF D9` inside it; the image
    // ends at the first end-of-image marker after the scan.
    for n in [0_usize, 1, 31, 32, 33, 200, 5000] {
        let mut f = RGB_FILE.to_vec();
        f.extend(std::iter::repeat_n(0x5A_u8, n));
        assert_eq!(jpeg_end(&f).unwrap(), RGB_FILE.len(), "trailer of {n}");
        let mut g = RGB_FILE.to_vec();
        g.extend([0xFF, 0xD9]);
        g.extend(std::iter::repeat_n(0xFF_u8, n));
        assert_eq!(jpeg_end(&g).unwrap(), RGB_FILE.len(), "FF trailer of {n}");
    }
    // The Pillow-made motion-photo style file: a second JPEG and padding after the first.
    assert_eq!(jpeg_end(TRAILER_FILE).unwrap(), RGB_FILE.len());
}

// REQ: FOLIO-REQ-070
#[test]
fn a_jpeg_without_a_scan_or_cut_short_has_no_end() {
    use tool_folio_codec::jpeg_end;
    // Frame header and end-of-image but no scan.
    let mut v = vec![0xFF, 0xD8];
    v.extend(seg(0xC0, &frame(8, 4, 4, 1)));
    v.extend_from_slice(&[0xFF, 0xD9]);
    assert!(parse_jpeg_header(&v, &Limits::default()).is_ok());
    assert!(matches!(jpeg_end(&v), Err(FolioError::Malformed(_))));
    // Every truncation of a real file is refused, including one that leaves the last scan bytes.
    for n in 0..RGB_FILE.len() {
        assert!(jpeg_end(&RGB_FILE[..n]).is_err(), "cut at {n}");
    }
    for n in 0..PROGRESSIVE_FILE.len() {
        assert!(jpeg_end(&PROGRESSIVE_FILE[..n]).is_err(), "cut at {n}");
    }
    // A scan header that ends the file, entropy data that never meets a marker, a lone 0xFF.
    let scan_only = &with_scan(&[1, 2, 3])[..with_scan(&[1, 2, 3]).len() - 2];
    assert!(jpeg_end(scan_only).is_err());
    assert!(jpeg_end(&[scan_only, &[0xFF]].concat()).is_err());
    // An end-of-image marker inside a segment payload is not the end.
    let mut app = vec![0xFF, 0xD8];
    app.extend(seg(0xE1, &[b'x', 0xFF, 0xD9, b'y']));
    app.extend(seg(0xC0, &frame(8, 4, 4, 1)));
    app.extend(seg(0xDA, &[1, 1, 0, 0, 0x3F, 0]));
    app.extend_from_slice(&[1, 2, 3]);
    assert!(jpeg_end(&app).is_err());
    app.extend_from_slice(&[0xFF, 0xD9]);
    assert_eq!(jpeg_end(&app).unwrap(), app.len());
    // Not a JPEG at all.
    assert!(jpeg_end(b"").is_err() && jpeg_end(b"GIF89a").is_err());
}

// REQ: FOLIO-REQ-070
#[test]
fn restart_markers_stuffed_bytes_fill_and_extra_scans_belong_to_the_image() {
    use tool_folio_codec::jpeg_end;
    let mut entropy = vec![
        0x12, 0xFF, 0x00, 0x34, 0xFF, 0xD0, 0x56, 0xFF, 0xD1, 0xFF, 0x00,
    ];
    entropy.extend_from_slice(&[0xFF, 0xD7, 0x99]);
    let f = with_scan(&entropy);
    assert_eq!(jpeg_end(&f).unwrap(), f.len());
    // Fill bytes before the end-of-image marker.
    let f = with_scan(&[0x12, 0xFF, 0xFF, 0xFF]);
    assert_eq!(jpeg_end(&f).unwrap(), f.len());
    // A restart marker or stuffed byte right before the cut is not an end.
    let mut open = with_scan(&[0x12, 0xFF, 0xD3]);
    open.truncate(open.len() - 2);
    assert!(jpeg_end(&open).is_err());
    // Two scans with tables between them, then the end; a stray end-of-image marker cannot be
    // inside entropy data, so the trailer after the last one is free.
    let mut two = vec![0xFF, 0xD8];
    two.extend(seg(0xC2, &frame(8, 4, 4, 1)));
    two.extend(seg(0xDA, &[1, 1, 0, 0, 0x3F, 0]));
    two.extend_from_slice(&[0xAA, 0xFF, 0x00, 0xBB]);
    two.extend(seg(0xC4, &[0; 17]));
    two.extend(seg(0xDA, &[1, 1, 0, 1, 0x3F, 0]));
    two.extend_from_slice(&[0xCC, 0xFF, 0xFF, 0xFF, 0xD9]);
    let end = two.len();
    two.extend_from_slice(&[0xFF, 0xD9, 1, 2, 3]);
    assert_eq!(jpeg_end(&two).unwrap(), end);
    // Fill bytes between segments are skipped by the walk.
    let mut fill = vec![0xFF, 0xD8, 0xFF, 0xFF];
    fill.extend(seg(0xC0, &frame(8, 4, 4, 1))[..].iter());
    fill.extend_from_slice(&[0xFF, 0xFF]);
    fill.extend(seg(0xDA, &[1, 1, 0, 0, 0x3F, 0]));
    fill.extend_from_slice(&[7, 0xFF, 0xD9]);
    assert_eq!(jpeg_end(&fill).unwrap(), fill.len());
}

// REQ: FOLIO-REQ-070
#[test]
fn the_end_walk_is_linear_on_large_inputs() {
    use tool_folio_codec::jpeg_end;
    let started = std::time::Instant::now();
    let mut entropy = Vec::new();
    for _ in 0..2_000_000 {
        entropy.extend_from_slice(&[0xFF, 0x00]);
    }
    let f = with_scan(&entropy);
    assert_eq!(jpeg_end(&f).unwrap(), f.len());
    let mut fills = with_scan(&vec![0xFF_u8; 4_000_000]);
    assert!(jpeg_end(&fills).is_ok());
    fills.truncate(fills.len() - 2);
    assert!(jpeg_end(&fills).is_err());
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
}

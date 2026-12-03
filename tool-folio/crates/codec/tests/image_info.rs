// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Header facts the layout and PDF writer need from PNG and JPEG files (task F5.8): pixel density,
//! header-only parsing, the stored IDAT stream and transparency.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::too_many_lines,
    clippy::trivially_copy_pass_by_ref
)]

use tool_folio_codec::{
    adler32, crc32, decode_png, parse_jpeg_header, parse_png_info, zlib_decompress_prefix, PngColor,
};
use tool_folio_core::{FolioError, Limits};

fn chunk(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut covered = kind.to_vec();
    covered.extend_from_slice(body);
    let mut out = (body.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(&covered);
    out.extend_from_slice(&crc32(&covered).to_be_bytes());
    out
}

fn stored(raw: &[u8]) -> Vec<u8> {
    let mut z = vec![0x78, 0x01, 1];
    z.extend_from_slice(&(raw.len() as u16).to_le_bytes());
    z.extend_from_slice(&(!(raw.len() as u16)).to_le_bytes());
    z.extend_from_slice(raw);
    z.extend_from_slice(&adler32(raw).to_be_bytes());
    z
}

/// A 2 by 1 gray PNG with `before` chunks between IHDR and IDAT and `after` chunks after IDAT.
fn png(before: &[Vec<u8>], after: &[Vec<u8>]) -> Vec<u8> {
    let mut ihdr = 2_u32.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&1_u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 0, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    out.extend(chunk(b"IHDR", &ihdr));
    for c in before {
        out.extend(c);
    }
    let idat = stored(&[0, 10, 20]);
    out.extend(chunk(b"IDAT", &idat));
    for c in after {
        out.extend(c);
    }
    out.extend(chunk(b"IEND", &[]));
    out
}

fn phys(x: u32, y: u32, unit: u8) -> Vec<u8> {
    let mut b = x.to_be_bytes().to_vec();
    b.extend_from_slice(&y.to_be_bytes());
    b.push(unit);
    chunk(b"pHYs", &b)
}

// REQ: FOLIO-REQ-070
#[test]
fn png_density_comes_from_a_metre_phys_chunk_only() {
    let l = Limits::default();
    for (chunks, want) in [
        (vec![phys(11811, 11811, 1)], Some((11811, 11811))),
        (vec![phys(3780, 7560, 1)], Some((3780, 7560))),
        (vec![phys(1, 1, 0)], None),
        (vec![phys(0, 5, 1)], None),
        (vec![], None),
    ] {
        let data = png(&chunks, &[]);
        assert_eq!(decode_png(&data, &l).unwrap().phys(), want);
        let info = parse_png_info(&data, &l).unwrap();
        assert_eq!(
            (info.width, info.height, info.color, info.bit_depth),
            (2, 1, PngColor::Gray, 8)
        );
        assert_eq!(info.phys, want);
    }
    // Misplaced (after IDAT) or malformed pHYs is an error, not a guess.
    let late = png(&[], &[phys(1, 1, 1)]);
    assert!(matches!(
        decode_png(&late, &l),
        Err(FolioError::Malformed(_))
    ));
    let short = png(&[chunk(b"pHYs", &[0, 0, 0, 1])], &[]);
    assert!(matches!(
        decode_png(&short, &l),
        Err(FolioError::Malformed(_))
    ));
    assert!(parse_png_info(&short, &l).is_err());
}

// REQ: FOLIO-REQ-070
#[test]
fn png_header_parsing_reads_no_pixels_and_checks_what_it_reads() {
    let l = Limits::default();
    let good = png(&[], &[]);
    assert!(parse_png_info(&good, &l).is_ok());
    // Pixel data may be garbage (with a valid chunk CRC) without the header parse noticing;
    // the decode does.
    let mut ihdr = 2_u32.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&1_u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 0, 0, 0, 0]);
    let mut junk = b"\x89PNG\r\n\x1a\n".to_vec();
    junk.extend(chunk(b"IHDR", &ihdr));
    junk.extend(chunk(b"IDAT", &[1, 2, 3, 4, 5, 6]));
    junk.extend(chunk(b"IEND", &[]));
    assert_eq!(parse_png_info(&junk, &l).unwrap().width, 2);
    assert!(decode_png(&junk, &l).is_err());
    // Interlaced, truncated and oversize files are refused.
    let mut inter = good.clone();
    inter[28] = 1;
    let crc = crc32(&inter[12..29]).to_be_bytes();
    inter[29..33].copy_from_slice(&crc);
    assert!(matches!(
        parse_png_info(&inter, &l),
        Err(FolioError::Unsupported(_))
    ));
    assert!(parse_png_info(&good[..20], &l).is_err());
    let tiny = Limits::default().with_max_image_pixels(1);
    assert!(matches!(
        parse_png_info(&good, &tiny),
        Err(FolioError::Limit(_))
    ));
}

// REQ: FOLIO-REQ-070
#[test]
fn the_stored_idat_stream_and_transparency_are_exposed() {
    let l = Limits::default();
    let data = png(&[], &[]);
    let img = decode_png(&data, &l).unwrap();
    assert_eq!(img.idat(), stored(&[0, 10, 20]).as_slice());
    assert_eq!(img.trns_key(), None);
    assert!(img.trns_alpha().is_empty());
    let keyed = png(&[chunk(b"tRNS", &[0, 10])], &[]);
    let img = decode_png(&keyed, &l).unwrap();
    assert_eq!(img.trns_key(), Some([10, 0, 0]));
    // A palette image with per-entry alpha.
    let mut ihdr = 2_u32.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&1_u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 3, 0, 0, 0]);
    let mut p = b"\x89PNG\r\n\x1a\n".to_vec();
    p.extend(chunk(b"IHDR", &ihdr));
    p.extend(chunk(b"PLTE", &[1, 2, 3, 4, 5, 6]));
    p.extend(chunk(b"tRNS", &[128]));
    p.extend(chunk(b"IDAT", &stored(&[0, 0, 1])));
    p.extend(chunk(b"IEND", &[]));
    let img = decode_png(&p, &l).unwrap();
    assert_eq!(img.trns_alpha(), [128]);
    assert_eq!(img.palette().len(), 2);
}

const RGB: &[u8] = include_bytes!("../../pdf/tests/data/rgb-baseline.jpg");
const DPI300: &[u8] = include_bytes!("../../pdf/tests/data/dpi300.jpg");
const CMYK: &[u8] = include_bytes!("../../pdf/tests/data/cmyk-adobe.jpg");
const PROGRESSIVE: &[u8] = include_bytes!("../../pdf/tests/data/progressive.jpg");

// REQ: FOLIO-REQ-070
#[test]
fn jpeg_density_and_frame_facts_come_from_the_headers() {
    let l = Limits::default();
    let j = parse_jpeg_header(DPI300, &l).unwrap();
    assert_eq!((j.width(), j.height(), j.components()), (32, 16, 3));
    assert_eq!(j.jfif_density(), Some((1, 300, 300)));
    let plain = parse_jpeg_header(RGB, &l).unwrap();
    assert!(matches!(plain.jfif_density(), Some((0, _, _)) | None));
    assert!(!plain.progressive() && plain.adobe_transform().is_none());
    let cmyk = parse_jpeg_header(CMYK, &l).unwrap();
    assert_eq!(cmyk.components(), 4);
    assert!(cmyk.adobe_transform().is_some() && cmyk.jfif_density().is_none());
    assert!(parse_jpeg_header(PROGRESSIVE, &l).unwrap().progressive());
}

fn ihdr(w: u32, h: u32, depth: u8, ctype: u8) -> Vec<u8> {
    let mut b = w.to_be_bytes().to_vec();
    b.extend_from_slice(&h.to_be_bytes());
    b.extend_from_slice(&[depth, ctype, 0, 0, 0]);
    chunk(b"IHDR", &b)
}

/// A file from the signature and the given chunks, in order.
fn file(chunks: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for c in chunks {
        out.extend_from_slice(c);
    }
    out
}

/// The structural messages `decode_png` gives for chunk order, placement and content (as
/// opposed to the pixel data).
const STRUCTURAL: [&str; 9] = [
    "misplaced or malformed pHYs",
    "non-consecutive IDAT chunks",
    "misplaced or repeated PLTE",
    "misplaced or repeated tRNS",
    "IEND must be empty and follow IDAT",
    "palette image without PLTE",
    "tRNS colour key exceeds the bit depth",
    "tRNS length or colour type is invalid",
    "duplicate IHDR",
];

fn is_structural(e: &FolioError) -> bool {
    match e {
        FolioError::Malformed(m) => {
            STRUCTURAL.contains(m)
                || m.contains("crc")
                || *m == "data after IEND"
                || m.contains("chunk")
                || m.contains("PLTE")
        }
        FolioError::Unsupported(m) => m.contains("critical"),
        _ => false,
    }
}

// REQ: FOLIO-REQ-070
#[test]
fn the_header_parse_and_the_decode_agree_on_chunk_structure() {
    let l = Limits::default();
    let idat = chunk(b"IDAT", &stored(&[0, 10, 20]));
    let end = chunk(b"IEND", &[]);
    let head = ihdr(2, 1, 8, 0);
    let ph = phys(3780, 3780, 1);
    let tr = chunk(b"tRNS", &[0, 10]);
    let cases: Vec<(&str, Vec<Vec<u8>>)> = vec![
        (
            "valid",
            vec![head.clone(), ph.clone(), idat.clone(), end.clone()],
        ),
        // The reviewer's case: pHYs after IDAT.
        (
            "phys_after_idat",
            vec![head.clone(), idat.clone(), ph.clone(), end.clone()],
        ),
        (
            "phys_twice_ok_then_late",
            vec![
                head.clone(),
                ph.clone(),
                idat.clone(),
                ph.clone(),
                end.clone(),
            ],
        ),
        (
            "trns_after_idat",
            vec![head.clone(), idat.clone(), tr.clone(), end.clone()],
        ),
        (
            "plte_after_idat",
            vec![
                head.clone(),
                idat.clone(),
                chunk(b"PLTE", &[1, 2, 3]),
                end.clone(),
            ],
        ),
        (
            "plte_for_gray_ok",
            vec![
                head.clone(),
                chunk(b"PLTE", &[1, 2, 3]),
                idat.clone(),
                end.clone(),
            ],
        ),
        (
            "split_idat",
            vec![
                head.clone(),
                idat.clone(),
                chunk(b"tEXt", b"a\0b"),
                idat.clone(),
                end.clone(),
            ],
        ),
        ("no_iend", vec![head.clone(), idat.clone()]),
        (
            "data_after_iend",
            vec![
                head.clone(),
                idat.clone(),
                end.clone(),
                chunk(b"tEXt", b"a\0b"),
            ],
        ),
        (
            "iend_not_empty",
            vec![head.clone(), idat.clone(), chunk(b"IEND", &[1])],
        ),
        ("iend_before_idat", vec![head.clone(), end.clone()]),
        (
            "unknown_critical",
            vec![head.clone(), chunk(b"ABCD", &[]), idat.clone(), end.clone()],
        ),
        (
            "unknown_ancillary",
            vec![
                head.clone(),
                chunk(b"abCD", &[1]),
                idat.clone(),
                end.clone(),
            ],
        ),
        (
            "duplicate_ihdr",
            vec![head.clone(), head.clone(), idat.clone(), end.clone()],
        ),
        (
            "trns_twice",
            vec![
                head.clone(),
                tr.clone(),
                tr.clone(),
                idat.clone(),
                end.clone(),
            ],
        ),
        (
            "palette_without_plte",
            vec![ihdr(2, 1, 8, 3), idat.clone(), end.clone()],
        ),
        (
            "key_beyond_depth",
            vec![
                ihdr(2, 1, 4, 0),
                chunk(b"tRNS", &[0, 16]),
                idat.clone(),
                end.clone(),
            ],
        ),
    ];
    let mut agreed_on_failure = 0;
    for (name, chunks) in cases {
        let data = file(&chunks);
        let info = parse_png_info(&data, &l);
        let full = decode_png(&data, &l);
        match (&info, &full) {
            (Ok(i), Ok(d)) => {
                assert_eq!(
                    (i.width, i.height, i.phys),
                    (d.width(), d.height(), d.phys()),
                    "{name}"
                );
            }
            (Err(a), Err(b)) => {
                agreed_on_failure += 1;
                assert_eq!(a, b, "{name}: the same refusal");
            }
            (Ok(_), Err(e)) => {
                assert!(!is_structural(e), "{name}: info accepts, decode says {e:?}");
            }
            (Err(e), Ok(_)) => panic!("{name}: info refuses ({e:?}) a file decode accepts"),
        }
    }
    assert!(agreed_on_failure >= 10, "{agreed_on_failure}");
}

// REQ: FOLIO-REQ-070
#[test]
fn no_flipped_png_passes_the_header_parse_and_fails_the_decode_on_structure() {
    let l = Limits::default();
    let mut base = ihdr(3, 2, 8, 3);
    base.extend(chunk(b"PLTE", &[1, 2, 3, 4, 5, 6, 7, 8, 9]));
    base.extend(chunk(b"tRNS", &[200, 100]));
    base.extend(chunk(b"pHYs", &[0, 0, 0x2E, 0x23, 0, 0, 0x2E, 0x23, 1]));
    base.extend(chunk(b"IDAT", &stored(&[0, 0, 1, 2, 0, 2, 1, 0])));
    base.extend(chunk(b"IEND", &[]));
    let base = file(&[base]);
    assert!(decode_png(&base, &l).is_ok());
    let (mut both_ok, mut both_err, mut pixel_only) = (0, 0, 0);
    for at in 8..base.len() {
        for flip in [0x01_u8, 0x80, 0xFF] {
            let mut m = base.clone();
            m[at] ^= flip;
            repair_crcs(&mut m);
            match (parse_png_info(&m, &l), decode_png(&m, &l)) {
                (Ok(_), Ok(_)) => both_ok += 1,
                (Err(_), Err(_)) => both_err += 1,
                (Ok(_), Err(e)) => {
                    assert!(!is_structural(&e), "byte {at} ^ {flip:#x}: {e:?}");
                    pixel_only += 1;
                }
                (Err(e), Ok(_)) => panic!("byte {at} ^ {flip:#x}: header parse refuses ({e:?})"),
            }
        }
    }
    assert!(
        both_ok > 20 && both_err > 100 && pixel_only > 5,
        "{both_ok} {both_err} {pixel_only}"
    );
}

/// Recompute every chunk CRC so a mutant reaches the chunk logic and the decoder.
fn repair_crcs(v: &mut [u8]) {
    let mut pos = 8_usize;
    while pos + 8 <= v.len() {
        let len = u32::from_be_bytes([v[pos], v[pos + 1], v[pos + 2], v[pos + 3]]) as usize;
        let body_end = pos + 8 + len;
        if body_end + 4 > v.len() {
            break;
        }
        let crc = crc32(&v[pos + 4..body_end]).to_be_bytes();
        v[body_end..body_end + 4].copy_from_slice(&crc);
        pos = body_end + 4;
    }
}

// REQ: FOLIO-REQ-070
#[test]
fn a_palette_index_beyond_the_palette_is_refused_at_decode() {
    let l = Limits::default();
    let plte = chunk(b"PLTE", &[1, 2, 3, 4, 5, 6]);
    let build = |depth: u8, row: &[u8]| {
        let mut raw = vec![0];
        raw.extend_from_slice(row);
        file(&[
            ihdr(4, 1, depth, 3),
            plte.clone(),
            chunk(b"IDAT", &stored(&raw)),
            chunk(b"IEND", &[]),
        ])
    };
    // Two entries: indices 0 and 1 are fine, 2 and above are not (8-bit and packed depths).
    assert!(decode_png(&build(8, &[0, 1, 1, 0]), &l).is_ok());
    for row in [[0, 1, 2, 0], [0, 0, 0, 255]] {
        assert_eq!(
            decode_png(&build(8, &row), &l).unwrap_err(),
            FolioError::Malformed("palette index out of range")
        );
    }
    assert!(decode_png(&build(2, &[0b0001_0100]), &l).is_ok());
    assert!(
        decode_png(&build(2, &[0b0001_1000]), &l).is_err(),
        "index 2 at depth 2"
    );
    assert!(decode_png(&build(1, &[0b0101_0000]), &l).is_ok());
}

// REQ: FOLIO-REQ-070
#[test]
fn a_colour_key_larger_than_the_bit_depth_allows_is_refused() {
    let l = Limits::default();
    let gray = |depth: u8, key: u16| {
        let raw = vec![0_u8; 1 + (2 * usize::from(depth)).div_ceil(8)];
        file(&[
            ihdr(2, 1, depth, 0),
            chunk(b"tRNS", &key.to_be_bytes()),
            chunk(b"IDAT", &stored(&raw)),
            chunk(b"IEND", &[]),
        ])
    };
    for (depth, top) in [(1_u8, 1_u16), (2, 3), (4, 15), (8, 255)] {
        assert!(
            decode_png(&gray(depth, top), &l).is_ok(),
            "depth {depth} key {top}"
        );
        let over = gray(depth, top + 1);
        assert_eq!(
            decode_png(&over, &l).unwrap_err(),
            FolioError::Malformed("tRNS colour key exceeds the bit depth"),
            "depth {depth}"
        );
        assert!(
            parse_png_info(&over, &l).is_err(),
            "the header parse agrees"
        );
    }
    assert!(decode_png(&gray(16, 65535), &l).is_ok());
    // RGB: every component is checked.
    let rgb = |key: [u16; 3]| {
        let body: Vec<u8> = key.iter().flat_map(|k| k.to_be_bytes()).collect();
        file(&[
            ihdr(1, 1, 8, 2),
            chunk(b"tRNS", &body),
            chunk(b"IDAT", &stored(&[0, 1, 2, 3])),
            chunk(b"IEND", &[]),
        ])
    };
    assert!(decode_png(&rgb([255, 0, 7]), &l).is_ok());
    assert!(decode_png(&rgb([0, 256, 0]), &l).is_err());
    assert!(decode_png(&rgb([0, 0, 0x0100]), &l).is_err());
}

// REQ: FOLIO-REQ-070
#[test]
fn only_the_zlib_stream_of_the_idat_data_is_kept() {
    let l = Limits::default();
    let one = stored(&[0, 10, 20]);
    let with = |idat: &[u8], split: usize| {
        let (a, b) = idat.split_at(split.min(idat.len()));
        let mut chunks = vec![ihdr(2, 1, 8, 0), chunk(b"IDAT", a)];
        if !b.is_empty() {
            chunks.push(chunk(b"IDAT", b));
        }
        chunks.push(chunk(b"IEND", &[]));
        file(&chunks)
    };
    // Trailing zeros, a second stream and garbage after the stream are dropped.
    for tail in [
        vec![0_u8; 5000],
        stored(&[0, 10, 20]),
        vec![0xFF; 3],
        vec![0],
    ] {
        let idat = [one.clone(), tail].concat();
        for split in [idat.len(), 7, one.len()] {
            let img = decode_png(&with(&idat, split), &l).unwrap();
            assert_eq!(img.idat(), one.as_slice(), "split at {split}");
            assert_eq!(img.pixels(), [10, 20]);
        }
    }
    // The prefix function reports the stream length and decodes nothing past it.
    let (out, used) = zlib_decompress_prefix(&[one.clone(), vec![9; 40]].concat(), 100).unwrap();
    assert_eq!(
        (out.as_slice(), used),
        ([0_u8, 10, 20].as_slice(), one.len())
    );
    // A stream that is too short for the image is still an error, whatever follows it.
    let short = [stored(&[0, 10]), stored(&[20])].concat();
    assert!(decode_png(&with(&short, short.len()), &l).is_err());
}

// REQ: FOLIO-REQ-070
#[test]
fn the_header_parse_reports_whether_a_transparency_chunk_makes_pixels_transparent() {
    let l = Limits::default();
    let idat = chunk(b"IDAT", &stored(&[0, 10, 20]));
    let end = chunk(b"IEND", &[]);
    let t = |chunks: &[Vec<u8>]| parse_png_info(&file(chunks), &l).unwrap().transparency;
    assert!(!t(&[ihdr(2, 1, 8, 0), idat.clone(), end.clone()]));
    assert!(t(&[
        ihdr(2, 1, 8, 0),
        chunk(b"tRNS", &[0, 10]),
        idat.clone(),
        end.clone()
    ]));
    let pal = |trns: Vec<u8>| {
        t(&[
            ihdr(2, 1, 8, 3),
            chunk(b"PLTE", &[1, 2, 3, 4, 5, 6]),
            chunk(b"tRNS", &trns),
            idat.clone(),
            end.clone(),
        ])
    };
    assert!(pal(vec![0]));
    assert!(!pal(vec![]), "an empty tRNS makes nothing transparent");
}

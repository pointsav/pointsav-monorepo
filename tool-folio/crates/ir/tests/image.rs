// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The image model: validation, natural size from density, display-size rules (task F5.8).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]

mod common;

use tool_folio_core::{Emu, FolioError, Limits, EMU_PER_INCH};
use tool_folio_ir::{
    display_size, image_info, validate, Block, Body, Document, Image, ImageFormat, Meta, PageSetup,
    Section,
};

const RGB: &[u8] = include_bytes!("../../pdf/tests/data/rgb-baseline.jpg");
const DPI300: &[u8] = include_bytes!("../../pdf/tests/data/dpi300.jpg");
const CMYK: &[u8] = include_bytes!("../../pdf/tests/data/cmyk-adobe.jpg");

fn img(format: ImageFormat, data: Vec<u8>) -> Image {
    Image {
        alt_text: "alt".into(),
        decorative: false,
        format,
        data,
        width: None,
        height: None,
    }
}

fn png_of(w: u32, h: u32, extra: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut raw = Vec::new();
    for _ in 0..h {
        raw.push(0);
        raw.extend(std::iter::repeat_n(100_u8, w as usize));
    }
    common::png(w, h, 0, 8, &raw, extra)
}

fn doc(i: Image) -> Document {
    Document {
        meta: Meta {
            title: "T".into(),
            author: "A".into(),
            date: "2026-01-01".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: Emu::from_inches(8).unwrap(),
                height: Emu::from_inches(11).unwrap(),
                margin: Emu::from_inches(1).unwrap(),
            },
            vec![Block::Image(i)],
        )]),
    }
}

fn check(i: Image) -> Result<(), FolioError> {
    validate(&doc(i), &Limits::default())
}

fn phys(ppm: u32) -> (&'static [u8; 4], Vec<u8>) {
    let mut b = ppm.to_be_bytes().to_vec();
    b.extend_from_slice(&ppm.to_be_bytes());
    b.push(1);
    (b"pHYs", b)
}

// REQ: FOLIO-REQ-069
#[test]
fn natural_size_follows_the_files_density_and_defaults_to_96_per_inch() {
    let l = Limits::default();
    // No density: 96 per inch, 9525 EMU a pixel.
    let plain = image_info(&img(ImageFormat::Png, png_of(10, 20, &[])), &l).unwrap();
    assert_eq!((plain.width_px, plain.height_px), (10, 20));
    assert_eq!(
        (plain.natural_width.raw(), plain.natural_height.raw()),
        (95_250, 190_500)
    );
    // PNG pHYs: 11811 pixels per metre is 300 per inch (rounded half away from zero).
    let p300 = image_info(&img(ImageFormat::Png, png_of(30, 15, &[phys(11811)])), &l).unwrap();
    assert_eq!(p300.natural_width.raw(), 91_440);
    assert_eq!(p300.natural_height.raw(), 45_720);
    // JPEG JFIF dots per inch: 32 by 16 pixels at 300 per inch.
    let j = image_info(&img(ImageFormat::Jpeg, DPI300.to_vec()), &l).unwrap();
    assert_eq!((j.width_px, j.height_px), (32, 16));
    assert_eq!(j.natural_width.raw(), EMU_PER_INCH * 32 / 300);
    assert_eq!(j.natural_height.raw(), EMU_PER_INCH * 16 / 300);
    // A JPEG without a density (or an Adobe CMYK one) is 96 per inch.
    let d = image_info(&img(ImageFormat::Jpeg, RGB.to_vec()), &l).unwrap();
    assert_eq!(d.natural_width.raw(), 32 * 9525);
    let c = image_info(&img(ImageFormat::Jpeg, CMYK.to_vec()), &l).unwrap();
    assert_eq!(c.natural_width.raw(), 32 * 9525);
    // The hash identifies the file.
    assert_eq!(plain.hash, tool_folio_codec::sha256(&png_of(10, 20, &[])));
    assert_ne!(plain.hash, p300.hash);
}

// REQ: FOLIO-REQ-069
#[test]
fn display_size_uses_both_sides_one_side_with_the_aspect_or_the_natural_size() {
    let l = Limits::default();
    let mut i = img(ImageFormat::Png, png_of(40, 20, &[]));
    let info = image_info(&i, &l).unwrap();
    let pt = |n: i64| Emu::from_points(n).unwrap();
    assert_eq!(
        display_size(&i, &info).unwrap(),
        (info.natural_width, info.natural_height)
    );
    i.width = Some(pt(100));
    assert_eq!(
        display_size(&i, &info).unwrap(),
        (pt(100), pt(50)),
        "aspect 2:1 kept"
    );
    i.width = None;
    i.height = Some(pt(30));
    assert_eq!(display_size(&i, &info).unwrap(), (pt(60), pt(30)));
    i.width = Some(pt(10));
    assert_eq!(
        display_size(&i, &info).unwrap(),
        (pt(10), pt(30)),
        "both given: exactly those"
    );
}

// REQ: FOLIO-REQ-069
#[test]
fn validation_checks_alt_text_sizes_and_that_the_bytes_are_the_declared_format() {
    let png = png_of(4, 4, &[]);
    assert!(check(img(ImageFormat::Png, png.clone())).is_ok());
    assert!(check(img(ImageFormat::Jpeg, RGB.to_vec())).is_ok());
    // Alternative text: required unless decorative.
    let mut i = img(ImageFormat::Png, png.clone());
    i.alt_text = "  ".into();
    assert_eq!(
        check(i.clone()).unwrap_err(),
        FolioError::Invalid("image needs alt text (or must be marked decorative)")
    );
    i.decorative = true;
    assert!(check(i).is_ok());
    // Format mismatch and unknown bytes.
    assert_eq!(
        check(img(ImageFormat::Png, RGB.to_vec())).unwrap_err(),
        FolioError::Invalid("image data does not match its declared format")
    );
    assert_eq!(
        check(img(ImageFormat::Jpeg, png.clone())).unwrap_err(),
        FolioError::Invalid("image data does not match its declared format")
    );
    assert_eq!(
        check(img(ImageFormat::Png, b"GIF89a....".to_vec())).unwrap_err(),
        FolioError::Invalid("image data is not a PNG or a JPEG file")
    );
    assert!(check(img(ImageFormat::Png, vec![])).is_err());
    // Sizes: positive and at most 200 inches.
    for (w, h) in [
        (Some(0), None),
        (None, Some(-1)),
        (Some(EMU_PER_INCH * 201), None),
    ] {
        let mut i = img(ImageFormat::Png, png.clone());
        i.width = w.map(Emu::from_raw);
        i.height = h.map(Emu::from_raw);
        assert_eq!(
            check(i).unwrap_err(),
            FolioError::Invalid("image size out of range")
        );
    }
}

// REQ: FOLIO-REQ-069
#[test]
fn corrupt_unsupported_and_oversize_files_are_errors_never_panics() {
    let png = png_of(4, 4, &[]);
    // Interlaced PNG: unsupported (the codec has no Adam7 decoder).
    let mut inter = png.clone();
    inter[28] = 1;
    let crc = tool_folio_codec::crc32(&inter[12..29]).to_be_bytes();
    inter[29..33].copy_from_slice(&crc);
    assert!(matches!(
        check(img(ImageFormat::Png, inter)),
        Err(FolioError::Unsupported(_))
    ));
    // 12-bit JPEG (a baseline frame cannot be 12-bit; the SOF precision byte is patched).
    let mut twelve = RGB.to_vec();
    let at = twelve.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap() + 4;
    twelve[at] = 12;
    assert!(matches!(
        check(img(ImageFormat::Jpeg, twelve)),
        Err(FolioError::Unsupported(_))
    ));
    // Pixel limit.
    let big = Limits::default().with_max_image_pixels(8);
    assert!(matches!(
        validate(&doc(img(ImageFormat::Png, png.clone())), &big),
        Err(FolioError::Limit(_))
    ));
    // Every truncation of a PNG and a JPEG, and a flipped byte in each header, errs or passes but
    // never panics.
    for data in [png.clone(), RGB.to_vec(), CMYK.to_vec()] {
        let format = if data.starts_with(&[0x89]) {
            ImageFormat::Png
        } else {
            ImageFormat::Jpeg
        };
        for n in 0..data.len().min(120) {
            let _ = check(img(format, data[..n].to_vec()));
        }
        for at in 0..data.len().min(80) {
            let mut m = data.clone();
            m[at] ^= 0x5A;
            let _ = check(img(format, m));
        }
    }
}

// REQ: FOLIO-REQ-069
#[test]
fn a_density_so_high_that_the_size_rounds_to_nothing_means_96_per_inch() {
    let l = Limits::default();
    let pt = |n: i64| Emu::from_points(n).unwrap();
    // 4294967295 pixels per metre: every pixel rounds to zero EMU, so the file's own density is
    // ignored (documented fallback) for the natural size and for the one-side-given case.
    for extreme in [u32::MAX, 1_000_000_000, 720_000_001] {
        let mut i = img(ImageFormat::Png, png_of(10, 20, &[phys(extreme)]));
        let info = image_info(&i, &l).unwrap();
        assert_eq!(
            (info.natural_width.raw(), info.natural_height.raw()),
            (95_250, 190_500),
            "ppm {extreme}"
        );
        assert_eq!(
            display_size(&i, &info).unwrap(),
            (info.natural_width, info.natural_height)
        );
        i.width = Some(pt(100));
        assert_eq!(display_size(&i, &info).unwrap(), (pt(100), pt(200)));
        i.width = None;
        i.height = Some(pt(40));
        assert_eq!(display_size(&i, &info).unwrap(), (pt(20), pt(40)));
        assert!(check(i).is_ok());
    }
    // A density that leaves every side at least one EMU is kept (1 EMU a pixel here).
    let kept = image_info(
        &img(ImageFormat::Png, png_of(10, 20, &[phys(36_000_000)])),
        &l,
    )
    .unwrap();
    assert_eq!(kept.natural_width.raw(), 10);
}

// REQ: FOLIO-REQ-069
#[test]
fn both_explicit_sides_are_the_display_size_even_when_the_natural_size_is_zero() {
    let l = Limits::default();
    let mut i = img(ImageFormat::Png, png_of(4, 4, &[]));
    let mut info = image_info(&i, &l).unwrap();
    info.natural_width = Emu::ZERO;
    info.natural_height = Emu::ZERO;
    i.width = Some(Emu::from_points(7).unwrap());
    i.height = Some(Emu::from_points(9).unwrap());
    assert_eq!(
        display_size(&i, &info).unwrap(),
        (Emu::from_points(7).unwrap(), Emu::from_points(9).unwrap())
    );
    i.height = None;
    assert_eq!(
        display_size(&i, &info).unwrap_err(),
        FolioError::Invalid("image has no natural size")
    );
}

// REQ: FOLIO-REQ-069
#[test]
fn alt_text_is_bounded_like_a_bookmark_title() {
    let l = Limits::default();
    let max = l.max_name_bytes() * 8;
    let mut i = img(ImageFormat::Png, png_of(4, 4, &[]));
    i.alt_text = "a".repeat(max);
    assert!(check(i.clone()).is_ok());
    i.alt_text = "a".repeat(max + 1);
    assert_eq!(
        check(i.clone()).unwrap_err(),
        FolioError::Invalid("alt text too long")
    );
    // Multi-byte text counts bytes, and a decorative image's text is bounded too.
    i.alt_text = "\u{e9}".repeat(max / 2 + 1);
    assert!(check(i.clone()).is_err());
    i.decorative = true;
    assert!(check(i).is_err());
    let tight = Limits::default().with_max_name_bytes(4);
    let mut j = img(ImageFormat::Png, png_of(4, 4, &[]));
    j.alt_text = "x".repeat(33);
    assert!(validate(&doc(j), &tight).is_err());
}

// REQ: FOLIO-REQ-069
#[test]
fn a_jpeg_must_have_a_scan_and_an_end_but_may_carry_a_trailer() {
    let trailer = include_bytes!("../../pdf/tests/data/rgb-baseline-trailer.jpg");
    assert!(check(img(ImageFormat::Jpeg, trailer.to_vec())).is_ok());
    for n in [31_usize, 33, 200] {
        let mut f = RGB.to_vec();
        f.extend(std::iter::repeat_n(7_u8, n));
        assert!(check(img(ImageFormat::Jpeg, f)).is_ok(), "trailer {n}");
    }
    // Cut short: the end-of-image marker is missing.
    assert_eq!(
        check(img(ImageFormat::Jpeg, RGB[..RGB.len() - 2].to_vec())).unwrap_err(),
        FolioError::Invalid("image data is malformed")
    );
    // Frame header and end marker, no scan.
    let sos = RGB.windows(2).position(|w| w == [0xFF, 0xDA]).unwrap();
    let mut no_scan = RGB[..sos].to_vec();
    no_scan.extend_from_slice(&[0xFF, 0xD9]);
    assert!(check(img(ImageFormat::Jpeg, no_scan)).is_err());
}

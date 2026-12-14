// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Images as `data:` URIs (task F7.1).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

mod common;

use common::{check_structure, doc, render};
use tool_folio_core::{Emu, FolioError, Limits};
use tool_folio_html::{render_html, RenderOptions};
use tool_folio_ir::{Block, Image, ImageFormat};
use tool_folio_layout::Theme;

const JPEG: &[u8] = include_bytes!("../../pdf/tests/data/rgb-baseline.jpg");
const PNG: &[u8] = include_bytes!("../../pdf/tests/data/gray16-trns.png");

fn image(format: ImageFormat, data: &[u8]) -> Image {
    Image {
        alt_text: "A \"chart\" <1>".into(),
        decorative: false,
        format,
        data: data.to_vec(),
        width: None,
        height: None,
    }
}

/// Independent base64 decoder (the oracle for the encoder under test).
fn unb64(s: &str) -> Vec<u8> {
    let val = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => 0,
    };
    let b = s.trim_end_matches('=').as_bytes();
    let mut out = Vec::new();
    for ch in b.chunks(4) {
        let mut n = 0_u32;
        for (i, c) in ch.iter().enumerate() {
            n |= u32::from(val(*c)) << (18 - 6 * i);
        }
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&bytes[..ch.len() - 1]);
    }
    out
}

fn data_of(html: &str) -> (&str, &str) {
    let start = html.find("src=\"data:").unwrap() + "src=\"data:".len();
    let end = start + html[start..].find('"').unwrap();
    html[start..end].split_once(";base64,").unwrap()
}

// REQ: FOLIO-REQ-100
#[test]
fn a_jpeg_and_a_png_are_embedded_byte_for_byte() {
    for (format, bytes, mime) in [
        (ImageFormat::Jpeg, JPEG, "image/jpeg"),
        (ImageFormat::Png, PNG, "image/png"),
    ] {
        let html = render(&doc(vec![Block::Image(image(format, bytes))]));
        check_structure(&html).unwrap();
        let (got_mime, coded) = data_of(&html);
        assert_eq!(got_mime, mime);
        assert_eq!(unb64(coded), bytes, "{mime}");
        assert!(html.contains("<figure class=\"img\"><img src=\"data:"));
        assert!(html.contains("alt=\"A &quot;chart&quot; &lt;1&gt;\" width=\""));
        assert!(!html.contains("src=\"http"), "no external image");
    }
}

// REQ: FOLIO-REQ-100
#[test]
fn display_size_is_written_in_pixels() {
    let mut i = image(ImageFormat::Jpeg, JPEG);
    i.width = Some(Emu::from_inches(2).unwrap());
    i.height = Some(Emu::from_inches(1).unwrap());
    let html = render(&doc(vec![Block::Image(i)]));
    assert!(
        html.contains("width=\"192\" height=\"96\"></figure>\n"),
        "{}",
        &html[html.find("alt=").unwrap()..][..80]
    );
    // One side given: the other follows the aspect ratio of the file.
    let mut j = image(ImageFormat::Jpeg, JPEG);
    j.width = Some(Emu::from_inches(1).unwrap());
    let html = render(&doc(vec![Block::Image(j)]));
    assert!(html.contains("width=\"96\" height=\""));
}

// REQ: FOLIO-REQ-100
#[test]
fn a_decorative_image_has_empty_alt_and_is_presentation() {
    let mut i = image(ImageFormat::Png, PNG);
    i.decorative = true;
    i.alt_text = "ignored".into();
    let html = render(&doc(vec![Block::Image(i)]));
    check_structure(&html).unwrap();
    assert!(html.contains("alt=\"\" role=\"presentation\" width="));
    assert!(!html.contains("ignored"));
}

// REQ: FOLIO-REQ-100
#[test]
fn a_mislabelled_or_non_image_is_refused_before_any_data_uri() {
    let e = |i: Image| {
        render_html(
            &doc(vec![Block::Image(i)]),
            &Theme::standard(),
            &RenderOptions::default(),
        )
    };
    assert_eq!(
        e(image(ImageFormat::Png, JPEG)),
        Err(FolioError::Invalid(
            "image data does not match its declared format"
        ))
    );
    assert_eq!(
        e(image(ImageFormat::Jpeg, b"<svg onload=alert(1)>")),
        Err(FolioError::Invalid(
            "image data is not a PNG or a JPEG file"
        ))
    );
    let mut no_alt = image(ImageFormat::Png, PNG);
    no_alt.alt_text = " ".into();
    assert!(e(no_alt).is_err());
}

// REQ: FOLIO-REQ-102
#[test]
fn an_image_over_the_output_cap_is_a_limit_error_not_an_allocation() {
    let d = doc(vec![Block::Image(image(ImageFormat::Jpeg, JPEG))]);
    // The JPEG is 663 bytes, 884 as base64: a cap of 700 (the file itself passes the input limit) refuses it from the room check, before
    // the data is encoded (the final-assembly error would say "html output bytes").
    let tight = RenderOptions {
        limits: Limits::default().with_max_file_bytes(700),
    };
    assert_eq!(
        render_html(&d, &Theme::standard(), &tight),
        Err(FolioError::Limit("html image does not fit the output cap"))
    );
    // A cap that fits the image in the body buffer but not the whole file fails later, in
    // assembly, with the general message.
    let without = render(&doc(vec![Block::Image(image(ImageFormat::Png, PNG))])).len();
    let mid = RenderOptions {
        limits: Limits::default().with_max_file_bytes(without + 100),
    };
    assert_eq!(
        render_html(&d, &Theme::standard(), &mid),
        Err(FolioError::Limit("html output bytes"))
    );
    let roomy = RenderOptions {
        limits: Limits::default().with_max_file_bytes(without + 2000),
    };
    assert!(render_html(&d, &Theme::standard(), &roomy).is_ok());
}

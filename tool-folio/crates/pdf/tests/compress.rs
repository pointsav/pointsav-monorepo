// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Stream compression in the PDF writer (task F1.5): image planes (`RenderOptions::compress`) and
//! page content, font programs and `ToUnicode` maps (`RenderOptions::compress_content`).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::too_many_lines,
    clippy::panic
)]

mod common;

use common::{png, stored, Pdf, V};
use tool_folio_codec::zlib_decompress;
use tool_folio_core::{Emu, Limits};
use tool_folio_font::Font;
use tool_folio_ir::{
    Block, Body, Document, Image, ImageFormat, Inline, Meta, PageSetup, Pagination, Para, Section,
};
use tool_folio_layout::{Face, Fonts, Theme};
use tool_folio_pdf::{render_pdf, RenderOptions};

fn pts(n: i64) -> Emu {
    Emu::from_points(n).unwrap()
}

/// An RGBA test picture: a diagonal ramp with a transparent corner (filter 0 on every row).
fn rgba_png(w: usize, h: usize) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let mut raw = Vec::new();
    let (mut color, mut alpha) = (Vec::new(), Vec::new());
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            let px = [
                (x * 4) as u8,
                (y * 4) as u8,
                ((x + y) * 2) as u8,
                if x < w / 4 && y < h / 4 { 0 } else { 255 },
            ];
            raw.extend_from_slice(&px);
            color.extend_from_slice(&px[..3]);
            alpha.push(px[3]);
        }
    }
    (png(w as u32, h as u32, 6, 8, &raw, &[]), color, alpha)
}

fn doc(image: Option<Vec<u8>>) -> Document {
    let words = [
        "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel",
    ];
    let mut blocks: Vec<Block> = (0..14)
        .map(|i| {
            let t: Vec<&str> = (0..30).map(|k| words[(i * 3 + k * 5) % 8]).collect();
            Block::Para(Para {
                role: String::new(),
                inlines: vec![Inline::Text(t.join(" "))],
                pagination: Pagination::default(),
                align: None,
            })
        })
        .collect();
    if let Some(data) = image {
        blocks.insert(
            3,
            Block::Image(Image {
                alt_text: "A synthetic picture".into(),
                decorative: false,
                format: ImageFormat::Png,
                data,
                width: None,
                height: None,
            }),
        );
    }
    Document {
        meta: Meta {
            title: "Compression".into(),
            author: "Synthetic".into(),
            date: "2026-01-01".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: pts(300),
                height: pts(400),
                margin: pts(30),
            },
            blocks,
        )]),
    }
}

fn render(d: &Document, fonts: &Fonts<'_>, opts: &RenderOptions) -> Vec<u8> {
    render_pdf(d, fonts, &Theme::standard(), opts).unwrap()
}

fn is_stream(pdf: &Pdf, id: usize) -> bool {
    pdf.body(id).windows(8).any(|w| w == b"\nstream\n")
}

fn length_matches(pdf: &Pdf) {
    for id in 1..pdf.objs.len() {
        if is_stream(pdf, id) {
            let len = pdf.obj(id).get("Length").unwrap().int();
            assert_eq!(len as usize, pdf.stream(id).len(), "object {id}");
        }
    }
}

fn filtered(pdf: &Pdf, id: usize) -> bool {
    is_stream(pdf, id) && pdf.obj(id).get("Filter") == Some(&V::Name("FlateDecode".into()))
}

/// The decoded data of a stream object (inflated when it has a Flate filter).
fn decoded(pdf: &Pdf, id: usize) -> Vec<u8> {
    if filtered(pdf, id) {
        zlib_decompress(pdf.stream(id), 1 << 24).unwrap()
    } else {
        pdf.stream(id).to_vec()
    }
}

/// `a` (stored) and `b` (compressed) are the same file apart from streams that differ in their
/// encoding but decode to the same bytes, `b`'s being smaller. Returns how many such streams there
/// are.
fn same_after_decoding(a: &Pdf, b: &Pdf) -> usize {
    assert_eq!(a.objs.len(), b.objs.len());
    let mut n = 0;
    for id in 1..a.objs.len() {
        let streams = is_stream(a, id) && is_stream(b, id);
        if streams && a.stream(id) != b.stream(id) {
            assert!(
                decoded(a, id) == decoded(b, id),
                "object {id} decodes differently"
            );
            assert!(
                b.stream(id).len() < a.stream(id).len(),
                "object {id} must shrink"
            );
            n += 1;
        } else {
            assert!(a.body(id) == b.body(id), "object {id}");
        }
    }
    n
}

// REQ: FOLIO-REQ-082
#[test]
fn image_planes_are_deflated_by_default_and_decode_to_the_same_planes() {
    let (data, color, alpha) = rgba_png(64, 64);
    let d = doc(Some(data));
    let fonts = Fonts::std14();
    let on = Pdf::parse(render(&d, &fonts, &RenderOptions::default()));
    let off = Pdf::parse(render(
        &d,
        &fonts,
        &RenderOptions {
            compress: false,
            ..RenderOptions::default()
        },
    ));
    for (pdf, is_off) in [(&on, false), (&off, true)] {
        length_matches(pdf);
        let img = (1..pdf.objs.len())
            .find(|&i| pdf.obj(i).get("SMask").is_some())
            .unwrap();
        let mask = pdf.obj(img).get("SMask").unwrap().rf();
        assert_eq!(
            pdf.obj(img).get("Filter"),
            Some(&V::Name("FlateDecode".into()))
        );
        assert!(zlib_decompress(pdf.stream(img), 1 << 20).unwrap() == color);
        assert!(zlib_decompress(pdf.stream(mask), 1 << 20).unwrap() == alpha);
        if is_off {
            assert!(
                pdf.stream(img) == stored(&color),
                "off keeps the old stored bytes"
            );
            assert!(pdf.stream(mask) == stored(&alpha));
        } else {
            assert!(pdf.stream(img).len() < color.len());
            assert!(pdf.stream(mask).len() < alpha.len() / 8);
        }
    }
    assert!(on.bytes.len() < off.bytes.len());
    // Content is untouched by `compress`.
    assert_eq!(same_after_decoding(&off, &on), 2);
}

// REQ: FOLIO-REQ-082
#[test]
fn content_streams_are_stored_by_default_and_deflated_on_request() {
    let (data, _, _) = rgba_png(32, 32);
    let d = doc(Some(data));
    let fonts = Fonts::std14();
    let plain = render(&d, &fonts, &RenderOptions::default());
    let packed_opts = RenderOptions {
        compress_content: true,
        ..RenderOptions::default()
    };
    let packed = render(&d, &fonts, &packed_opts);
    let (a, b) = (Pdf::parse(plain), Pdf::parse(packed.clone()));
    length_matches(&a);
    length_matches(&b);
    assert!(!(1..a.objs.len()).any(|i| filtered(&a, i) && a.obj(i).get("Subtype").is_none()));
    let n = same_after_decoding(&a, &b);
    assert!(n >= 1, "the page content stream is deflated");
    assert!(b.bytes.len() < a.bytes.len());
    assert!(packed == render(&d, &fonts, &packed_opts), "deterministic");
    // The page text still reads back through the plain reader once decoded.
    let page = b.pages()[0];
    let content = b.obj(page).get("Contents").unwrap().rf();
    let text = zlib_decompress(b.stream(content), 1 << 22).unwrap();
    assert!(String::from_utf8_lossy(&text).contains("(alpha"));
}

// REQ: FOLIO-REQ-082
#[test]
fn embedded_font_programs_and_unicode_maps_are_deflated_with_the_content() {
    let path = "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf";
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(_) if std::env::var("FOLIO_ALLOW_MISSING_FONT").is_ok_and(|v| v == "1") => return,
        Err(e) => panic!("{path}: {e}; install the font or set FOLIO_ALLOW_MISSING_FONT=1"),
    };
    let font = Font::parse(&data, &Limits::default()).unwrap();
    let fonts = Fonts::new(Face::TrueType(font.clone()), Face::TrueType(font));
    let d = doc(None);
    let a = Pdf::parse(render(&d, &fonts, &RenderOptions::default()));
    let b = Pdf::parse(render(
        &d,
        &fonts,
        &RenderOptions {
            compress_content: true,
            ..RenderOptions::default()
        },
    ));
    length_matches(&a);
    length_matches(&b);
    let n = same_after_decoding(&a, &b);
    assert!(n >= 3, "content, font file and ToUnicode: {n}");
    let font_files: Vec<usize> = (1..b.objs.len())
        .filter(|&i| b.obj(i).get("Length1").is_some())
        .collect();
    assert_eq!(font_files.len(), 1);
    let id = font_files[0];
    assert!(filtered(&b, id));
    // /Length1 is the decoded length of the font program.
    let decoded = zlib_decompress(b.stream(id), 1 << 24).unwrap();
    assert_eq!(
        b.obj(id).get("Length1").unwrap().int() as usize,
        decoded.len()
    );
    assert!(Font::parse(&decoded, &Limits::default()).is_ok());
    assert!(
        b.bytes.len() * 2 < a.bytes.len(),
        "{} vs {}",
        b.bytes.len(),
        a.bytes.len()
    );
}

/// A random-looking RGBA picture (so neither plane deflates).
fn noise_rgba(w: usize, h: usize) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let mut x = 0x2545_F491_4F6C_DD1D_u64;
    let mut raw = Vec::new();
    let (mut color, mut alpha) = (Vec::new(), Vec::new());
    for _ in 0..h {
        raw.extend_from_slice(&[0]);
        for _ in 0..w {
            let mut px = [0_u8; 4];
            for b in &mut px {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                *b = (x >> 24) as u8;
            }
            raw.extend_from_slice(&px);
            color.extend_from_slice(&px[..3]);
            alpha.push(px[3]);
        }
    }
    (png(w as u32, h as u32, 6, 8, &raw, &[]), color, alpha)
}

// REQ: FOLIO-REQ-082
#[test]
fn an_image_plane_that_does_not_deflate_is_written_as_stored_blocks() {
    let (data, color, alpha) = noise_rgba(48, 48);
    let d = doc(Some(data));
    let pdf = Pdf::parse(render(&d, &Fonts::std14(), &RenderOptions::default()));
    let img = (1..pdf.objs.len())
        .find(|&i| pdf.obj(i).get("SMask").is_some())
        .unwrap();
    let mask = pdf.obj(img).get("SMask").unwrap().rf();
    // Exactly the stored-block bytes (what `compress: false` writes), not a deflated stream.
    assert!(pdf.stream(img) == stored(&color));
    assert!(pdf.stream(mask) == stored(&alpha));
    assert!(zlib_decompress(pdf.stream(img), 1 << 20).unwrap() == color);
    length_matches(&pdf);
}

// REQ: FOLIO-REQ-082
#[test]
fn a_stream_the_compressor_refuses_is_stored_not_an_error() {
    let path = "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf";
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(_) if std::env::var("FOLIO_ALLOW_MISSING_FONT").is_ok_and(|v| v == "1") => return,
        Err(e) => panic!("{path}: {e}; install the font or set FOLIO_ALLOW_MISSING_FONT=1"),
    };
    let font = Font::parse(&data, &Limits::default()).unwrap();
    let fonts = Fonts::new(Face::TrueType(font.clone()), Face::TrueType(font));
    let d = doc(None);
    // The font subset (about 28 KB) is over this entry cap, the page streams (at most 6 KB) are not.
    // Deflating the subset would break the cap; it is written as it is instead.
    let tight = Limits::default().with_max_entry_bytes(10_000);
    let opts = RenderOptions {
        limits: tight,
        compress_content: true,
        ..RenderOptions::default()
    };
    let packed = Pdf::parse(render(&d, &fonts, &opts));
    length_matches(&packed);
    let font_file = (1..packed.objs.len())
        .find(|&i| packed.obj(i).get("Length1").is_some())
        .unwrap();
    assert!(!filtered(&packed, font_file), "over the entry cap: stored");
    assert!(Font::parse(packed.stream(font_file), &Limits::default()).is_ok());
    let pages = packed.pages();
    for p in pages {
        let c = packed.obj(p).get("Contents").unwrap().rf();
        assert!(filtered(&packed, c), "page content is still deflated");
    }
}

/// Writes the three variants for the manual oracle (pdfinfo, gs, pdftotext) when `FOLIO_PDF_DUMP`
/// names a directory. Ignored by default.
#[test]
#[ignore = "manual oracle: set FOLIO_PDF_DUMP to an empty directory"]
fn dump_pdfs_for_external_readers() {
    let dir = std::path::PathBuf::from(std::env::var("FOLIO_PDF_DUMP").unwrap());
    let (data, _, _) = rgba_png(96, 96);
    let d = doc(Some(data));
    let path = "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf";
    let bytes = std::fs::read(path).unwrap();
    let font = Font::parse(&bytes, &Limits::default()).unwrap();
    let fonts = Fonts::new(Face::TrueType(font.clone()), Face::TrueType(font));
    for (tag, c, cc) in [
        ("stored", false, false),
        ("images", true, false),
        ("all", true, true),
    ] {
        let o = RenderOptions {
            compress: c,
            compress_content: cc,
            ..RenderOptions::default()
        };
        std::fs::write(dir.join(format!("{tag}.pdf")), render(&d, &fonts, &o)).unwrap();
    }
}

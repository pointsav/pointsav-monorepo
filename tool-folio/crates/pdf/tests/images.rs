// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Image XObject tests (task F5.8), by parsing the PDF bytes: filters, colour spaces, soft masks,
//! deduplication, resources, drawing, tagging and robustness.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::doc_markdown,
    clippy::naive_bytecount,
    clippy::panic
)]

mod common;

use common::{chunk, idat_of, png, stored, Pdf, V};
use tool_folio_codec::{crc32, decode_png, zlib_decompress};
use tool_folio_core::{Emu, FolioError, Limits};
use tool_folio_ir::{
    Block, Body, Document, Heading, Image, ImageFormat, Meta, PageSetup, Pagination, Para, Section,
};
use tool_folio_layout::{layout, Fonts, Options, Theme};
use tool_folio_pdf::{render_pdf, Content, PdfDoc, RenderOptions};

const RGB_JPEG: &[u8] = include_bytes!("data/rgb-baseline.jpg");
const GRAY_JPEG: &[u8] = include_bytes!("data/gray.jpg");
const PROGRESSIVE: &[u8] = include_bytes!("data/progressive.jpg");
const CMYK_JPEG: &[u8] = include_bytes!("data/cmyk-adobe.jpg");

fn pts(n: i64) -> Emu {
    Emu::from_points(n).unwrap()
}

fn doc(blocks: Vec<Block>) -> Document {
    Document {
        meta: Meta {
            title: "Images".into(),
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

fn png_image(data: Vec<u8>) -> Image {
    Image {
        alt_text: "A synthetic image".into(),
        decorative: false,
        format: ImageFormat::Png,
        data,
        width: None,
        height: None,
    }
}

fn jpeg_image(data: &[u8]) -> Image {
    Image {
        format: ImageFormat::Jpeg,
        data: data.to_vec(),
        ..png_image(vec![])
    }
}

fn render(blocks: Vec<Block>) -> Pdf {
    render_with(blocks, &RenderOptions::default())
}

fn render_with(blocks: Vec<Block>, opts: &RenderOptions) -> Pdf {
    let bytes = render_pdf(&doc(blocks), &Fonts::std14(), &Theme::standard(), opts).unwrap();
    Pdf::parse(bytes)
}

/// Image XObjects of the file: object number and dictionary.
fn xobjects(pdf: &Pdf) -> Vec<(usize, V)> {
    (1..pdf.objs.len())
        .map(|i| (i, pdf.obj(i)))
        .filter(|(_, d)| d.get("Subtype") == Some(&V::Name("Image".into())))
        .collect()
}

fn name(d: &V, k: &str) -> String {
    d.get(k).unwrap().name().to_string()
}

fn parms(d: &V) -> Vec<(String, i64)> {
    d.get("DecodeParms")
        .map(|p| p.dict().iter().map(|(k, v)| (k.clone(), v.int())).collect())
        .unwrap_or_default()
}

fn only(pdf: &Pdf) -> (usize, V) {
    let x = xobjects(pdf);
    assert_eq!(x.len(), 1);
    x.into_iter().next().unwrap()
}

// REQ: FOLIO-REQ-072
#[test]
fn a_png_without_alpha_keeps_its_zlib_stream_with_png_predictors() {
    for (color, depth, channels, space) in [
        (0_u8, 8_u8, 1_i64, "DeviceGray"),
        (0, 1, 1, "DeviceGray"),
        (0, 4, 1, "DeviceGray"),
        (0, 16, 1, "DeviceGray"),
        (2, 8, 3, "DeviceRGB"),
        (2, 16, 3, "DeviceRGB"),
    ] {
        let (w, h) = (6_u32, 3_u32);
        let stride = (w as usize * channels as usize * depth as usize).div_ceil(8);
        let mut raw = Vec::new();
        for y in 0..h {
            raw.push(0);
            raw.extend((0..stride).map(|x| (x as u32 * 7 + y * 13) as u8));
        }
        let data = png(w, h, color, depth, &raw, &[]);
        let pdf = render(vec![Block::Image(png_image(data.clone()))]);
        let (id, d) = only(&pdf);
        assert_eq!(name(&d, "ColorSpace"), space, "color {color} depth {depth}");
        assert_eq!(d.get("BitsPerComponent").unwrap().int(), i64::from(depth));
        assert_eq!(
            (
                d.get("Width").unwrap().int(),
                d.get("Height").unwrap().int()
            ),
            (6, 3)
        );
        assert_eq!(name(&d, "Filter"), "FlateDecode");
        let p: std::collections::BTreeMap<String, i64> = parms(&d).into_iter().collect();
        assert_eq!(p["Predictor"], 15);
        assert_eq!(p["Colors"], channels);
        assert_eq!(p["BitsPerComponent"], i64::from(depth));
        assert_eq!(p["Columns"], 6);
        assert_eq!(
            pdf.stream(id),
            idat_of(&data).as_slice(),
            "the original stream, untouched"
        );
        assert!(d.get("SMask").is_none() && d.get("Mask").is_none());
        // The stream inflates to the filtered scanlines the predictor expects.
        assert_eq!(zlib_decompress(pdf.stream(id), 1 << 20).unwrap(), raw);
    }
}

// REQ: FOLIO-REQ-072
#[test]
fn a_palette_png_is_indexed_and_a_colour_key_is_a_mask() {
    let plte: Vec<u8> = vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255];
    let raw = [0, 0, 1, 2, 3, 0, 0, 3, 2, 1, 0, 3];
    let data = png(5, 2, 3, 8, &raw, &[(b"PLTE", plte.clone())]);
    let pdf = render(vec![Block::Image(png_image(data))]);
    let (_, d) = only(&pdf);
    let cs = d.get("ColorSpace").unwrap().arr();
    assert_eq!(cs[0], V::Name("Indexed".into()));
    assert_eq!(cs[1], V::Name("DeviceRGB".into()));
    assert_eq!(cs[2], V::Int(3), "hival is the last entry");
    assert_eq!(cs[3], V::Str(plte), "the palette, as a string");
    assert_eq!(d.get("BitsPerComponent").unwrap().int(), 8);
    // 4-bit palette keeps its depth.
    let data = png(4, 1, 3, 4, &[0, 0x01, 0x23], &[(b"PLTE", vec![0; 12])]);
    let (_, d) = only(&render(vec![Block::Image(png_image(data))]));
    assert_eq!(d.get("BitsPerComponent").unwrap().int(), 4);
    // A gray and an RGB colour key become /Mask ranges of the raw sample values.
    let gray = png(2, 1, 0, 8, &[0, 10, 200], &[(b"tRNS", vec![0, 200])]);
    let (_, d) = only(&render(vec![Block::Image(png_image(gray))]));
    assert_eq!(
        d.get("Mask").unwrap(),
        &V::Arr(vec![V::Int(200), V::Int(200)])
    );
    let rgb = png(
        1,
        1,
        2,
        8,
        &[0, 1, 2, 3],
        &[(b"tRNS", vec![0, 1, 0, 2, 0, 3])],
    );
    let (_, d) = only(&render(vec![Block::Image(png_image(rgb))]));
    assert_eq!(
        d.get("Mask").unwrap(),
        &V::Arr(vec![
            V::Int(1),
            V::Int(1),
            V::Int(2),
            V::Int(2),
            V::Int(3),
            V::Int(3)
        ])
    );
}

/// The soft-masked image of the file: its dictionary, decoded colour samples, the mask's
/// dictionary and decoded alpha samples.
fn planes(pdf: &Pdf) -> (V, Vec<u8>, V, Vec<u8>) {
    let masked: Vec<(usize, V)> = xobjects(pdf)
        .into_iter()
        .filter(|(_, d)| d.get("SMask").is_some())
        .collect();
    assert_eq!(masked.len(), 1);
    let (id, d) = masked.into_iter().next().unwrap();
    let color = zlib_decompress(pdf.stream(id), 1 << 20).unwrap();
    let mid = d.get("SMask").unwrap().rf();
    let m = pdf.obj(mid);
    let alpha = zlib_decompress(pdf.stream(mid), 1 << 20).unwrap();
    (d, color, m, alpha)
}

// REQ: FOLIO-REQ-072
#[test]
fn alpha_becomes_a_soft_mask_with_the_decoded_planes() {
    // RGBA 2 by 2: red, half-transparent green, blue, fully transparent white.
    let raw = [
        0, 255, 0, 0, 255, 0, 255, 0, 128, //
        0, 0, 0, 255, 255, 255, 255, 255, 0,
    ];
    let data = png(2, 2, 6, 8, &raw, &[]);
    let pdf = render(vec![Block::Image(png_image(data))]);
    let (d, color, m, alpha) = planes(&pdf);
    assert_eq!(name(&d, "ColorSpace"), "DeviceRGB");
    assert_eq!(d.get("BitsPerComponent").unwrap().int(), 8);
    assert_eq!(name(&d, "Filter"), "FlateDecode");
    assert!(
        d.get("DecodeParms").is_none(),
        "the planes carry no predictor"
    );
    assert_eq!(color, [255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255]);
    assert_eq!(name(&m, "ColorSpace"), "DeviceGray");
    assert_eq!(m.get("BitsPerComponent").unwrap().int(), 8);
    assert_eq!(
        (
            m.get("Width").unwrap().int(),
            m.get("Height").unwrap().int()
        ),
        (2, 2)
    );
    assert_eq!(alpha, [255, 128, 255, 0]);
    // Gray + alpha: a gray plane and the mask.
    let ga = png(2, 1, 4, 8, &[0, 10, 255, 200, 64], &[]);
    let (d, color, _, alpha) = planes(&render(vec![Block::Image(png_image(ga))]));
    assert_eq!(name(&d, "ColorSpace"), "DeviceGray");
    assert_eq!((color, alpha), (vec![10, 200], vec![255, 64]));
    // A palette with tRNS alpha: expanded to RGB plus the mask.
    let plte = vec![10, 20, 30, 40, 50, 60, 70, 80, 90];
    let pa = png(
        3,
        1,
        3,
        8,
        &[0, 0, 1, 2],
        &[(b"PLTE", plte), (b"tRNS", vec![255, 128])],
    );
    let (d, color, _, alpha) = planes(&render(vec![Block::Image(png_image(pa))]));
    assert_eq!(name(&d, "ColorSpace"), "DeviceRGB");
    assert_eq!(color, [10, 20, 30, 40, 50, 60, 70, 80, 90]);
    assert_eq!(alpha, [255, 128, 255], "entries beyond tRNS are opaque");
    // 16-bit RGBA keeps the high byte of every sample (the codec's rule).
    let wide = png(
        1,
        1,
        6,
        16,
        &[0, 0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0xFF, 0x80],
        &[],
    );
    let (_, color, _, alpha) = planes(&render(vec![Block::Image(png_image(wide))]));
    assert_eq!((color, alpha), (vec![0x12, 0x56, 0x9A], vec![0xFF]));
}

/// Remove the first segment with marker `m` from a JPEG.
fn without_segment(jpeg: &[u8], m: u8) -> Vec<u8> {
    let at = jpeg.windows(2).position(|w| w == [0xFF, m]).unwrap();
    let len = usize::from(u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]));
    [&jpeg[..at], &jpeg[at + 2 + len..]].concat()
}

// REQ: FOLIO-REQ-072
#[test]
fn a_jpeg_is_embedded_unchanged_with_the_right_colour_space_and_decode_array() {
    for (bytes, space, decode) in [
        (RGB_JPEG.to_vec(), "DeviceRGB", false),
        (GRAY_JPEG.to_vec(), "DeviceGray", false),
        (PROGRESSIVE.to_vec(), "DeviceRGB", false),
        (CMYK_JPEG.to_vec(), "DeviceCMYK", true),
        // The same CMYK file without its Adobe marker is not inverted.
        (without_segment(CMYK_JPEG, 0xEE), "DeviceCMYK", false),
    ] {
        let pdf = render(vec![Block::Image(jpeg_image(&bytes))]);
        let (id, d) = only(&pdf);
        assert_eq!(name(&d, "Filter"), "DCTDecode");
        assert_eq!(name(&d, "ColorSpace"), space);
        assert_eq!(d.get("BitsPerComponent").unwrap().int(), 8);
        assert_eq!(pdf.stream(id), bytes.as_slice(), "the file, byte for byte");
        let inverted = V::Arr([1, 0, 1, 0, 1, 0, 1, 0].map(V::Int).to_vec());
        assert_eq!(d.get("Decode"), decode.then_some(&inverted));
        assert!(d.get("DecodeParms").is_none() && d.get("SMask").is_none());
    }
}

fn content_lines(pdf: &Pdf, page: usize) -> Vec<String> {
    pdf.content(pdf.pages()[page])
}

// REQ: FOLIO-REQ-072
#[test]
fn equal_files_are_one_object_named_in_order_of_first_use() {
    let gray = |fill: u8| png(2, 2, 0, 8, &[0, fill, fill, 0, fill, fill], &[]);
    let (a, b) = (gray(10), gray(20));
    let mut blocks = Vec::new();
    for data in [&a, &b, &a, &a, &b] {
        blocks.push(Block::Image(png_image(data.clone())));
    }
    let pdf = render(blocks);
    assert_eq!(xobjects(&pdf).len(), 2, "two distinct files, two objects");
    let page = pdf.obj(pdf.pages()[0]);
    let res = page
        .get("Resources")
        .unwrap()
        .get("XObject")
        .unwrap()
        .dict();
    assert_eq!(res.keys().cloned().collect::<Vec<_>>(), ["Im1", "Im2"]);
    let draws: Vec<String> = content_lines(&pdf, 0)
        .into_iter()
        .filter(|l| l.ends_with(" Do"))
        .collect();
    assert_eq!(
        draws,
        ["/Im1 Do", "/Im2 Do", "/Im1 Do", "/Im1 Do", "/Im2 Do"]
    );
    // Im1 is the first file used, Im2 the second.
    assert_eq!(pdf.stream(res["Im1"].rf()), idat_of(&a).as_slice());
    assert_eq!(pdf.stream(res["Im2"].rf()), idat_of(&b).as_slice());
}

fn para(s: &str) -> Block {
    Block::Para(Para {
        role: String::new(),
        inlines: vec![tool_folio_ir::Inline::Text(s.into())],
        pagination: Pagination::default(),
        align: None,
    })
}

// REQ: FOLIO-REQ-072
#[test]
fn pages_list_only_the_images_they_draw_and_the_draw_operator_has_the_layout_position() {
    // 40 by 20 pixels at 96 per inch: 30 by 15 points at the top-left of the 300 by 400 page
    // with a 30 point margin: lower-left corner (30, 355).
    let data = png(40, 20, 0, 8, &[0; 20 * 41], &[]);
    let d = doc(vec![Block::Image(png_image(data.clone())), para("text")]);
    let plain = RenderOptions {
        tagged: false,
        ..RenderOptions::default()
    };
    let bytes = render_pdf(&d, &Fonts::std14(), &Theme::standard(), &plain).unwrap();
    let pdf = Pdf::parse(bytes);
    let lines = content_lines(&pdf, 0);
    let at = lines.iter().position(|l| l == "/Im1 Do").unwrap();
    assert_eq!(lines[at - 2], "q");
    assert_eq!(lines[at - 1], "30 0 0 15 30 355 cm");
    assert_eq!(lines[at + 1], "Q");
    // The tree agrees: the same size in points.
    let tree = layout(&d, &Fonts::std14(), &Theme::standard(), &Options::default()).unwrap();
    let tool_folio_layout::ItemKind::Image(im) = &tree.pages[0].items[0].kind else {
        panic!()
    };
    assert_eq!((im.w, im.h), (pts(30), pts(15)));
    // A page without images has no XObject resource at all.
    let two = render(vec![
        Block::Image(png_image(data)),
        Block::Break(tool_folio_ir::BreakKind::Page),
        para("only text"),
    ]);
    assert!(two
        .obj(two.pages()[0])
        .get("Resources")
        .unwrap()
        .get("XObject")
        .is_some());
    assert!(two
        .obj(two.pages()[1])
        .get("Resources")
        .unwrap()
        .get("XObject")
        .is_none());
}

fn text_of(v: &V) -> String {
    let V::Str(b) = v else {
        panic!("not a string: {v:?}")
    };
    if b.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = b[2..]
            .chunks(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16(&units).unwrap()
    } else {
        String::from_utf8(b.clone()).unwrap()
    }
}

/// Figure elements of the structure tree: `(alt, mcr list)`.
fn figures(pdf: &Pdf) -> Vec<(String, Vec<(usize, i64)>)> {
    let root = pdf.obj(pdf.catalog().get("StructTreeRoot").unwrap().rf());
    let mut out = Vec::new();
    let mut stack = vec![root.get("K").unwrap().rf()];
    while let Some(id) = stack.pop() {
        let d = pdf.obj(id);
        let mut mcrs = Vec::new();
        for k in d.get("K").map_or(&[][..], V::arr) {
            match k {
                V::Ref(c) => stack.push(*c),
                V::Dict(m) if m.get("Type") == Some(&V::Name("MCR".into())) => {
                    mcrs.push((m["Pg"].rf(), m["MCID"].int()));
                }
                _ => {}
            }
        }
        if d.get("S") == Some(&V::Name("Figure".into())) {
            out.push((text_of(d.get("Alt").unwrap()), mcrs));
        }
    }
    out.sort();
    out
}

// REQ: FOLIO-REQ-073
#[test]
fn a_figure_has_alt_text_and_marked_content_around_the_draw_and_a_decorative_image_is_an_artifact()
{
    let data = png(8, 8, 0, 8, &[0; 8 * 9], &[]);
    let mut informative = png_image(data);
    informative.alt_text = "Caf\u{e9} chart".into();
    let mut flourish = png_image(png(4, 4, 0, 8, &[0; 20], &[]));
    flourish.decorative = true;
    flourish.alt_text = String::new();
    let pdf = render(vec![
        Block::Heading(Heading {
            level: 1,
            inlines: vec![tool_folio_ir::Inline::Text("Title".into())],
            pagination: Pagination::default(),
        }),
        Block::Image(informative),
        Block::Image(flourish),
    ]);
    let figs = figures(&pdf);
    assert_eq!(figs.len(), 1, "the decorative image is not a figure");
    assert_eq!(
        figs[0].0, "Caf\u{e9} chart",
        "the alt text, UTF-16 when it needs to be"
    );
    assert_eq!(figs[0].1.len(), 1);
    // The marked content around the draw: `/Figure << /MCID n >> BDC`, q, cm, Do, Q, EMC.
    let lines = content_lines(&pdf, 0);
    let dos: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.ends_with(" Do"))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(dos.len(), 2);
    let (first, second) = (dos[0], dos[1]);
    assert!(
        lines[first - 3].starts_with("/Figure << /MCID "),
        "{:?}",
        &lines[first - 3..=first]
    );
    assert!(lines[first - 3].ends_with(" >> BDC"));
    assert_eq!(lines[first + 2], "EMC");
    let mcid: i64 = lines[first - 3]
        .split("/MCID ")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(figs[0].1[0], (pdf.pages()[0], mcid));
    // The decorative one sits in an artifact sequence.
    assert_eq!(lines[second - 3], "/Artifact BMC");
    assert_eq!(lines[second + 2], "EMC");
    assert_eq!(xobjects(&pdf).len(), 2, "both are drawn");
}

// REQ: FOLIO-REQ-073
#[test]
fn the_parent_tree_maps_a_figures_marked_content_back_to_it() {
    let pdf = render(vec![Block::Image(png_image(png(
        4,
        4,
        0,
        8,
        &[0; 20],
        &[],
    )))]);
    let root = pdf.obj(pdf.catalog().get("StructTreeRoot").unwrap().rf());
    let pt = pdf.obj(root.get("ParentTree").unwrap().rf());
    let nums = pt.get("Nums").unwrap().arr();
    let page = pdf.obj(pdf.pages()[0]);
    let key = page.get("StructParents").unwrap().int();
    let at = nums.chunks(2).find(|p| p[0].int() == key).unwrap();
    let el = pdf.obj(at[1].arr()[0].rf());
    assert_eq!(el.get("S"), Some(&V::Name("Figure".into())));
    assert!(el.get("Alt").is_some());
}

// REQ: FOLIO-REQ-073
#[test]
fn untagged_output_draws_images_without_any_tags() {
    let opts = RenderOptions {
        tagged: false,
        ..RenderOptions::default()
    };
    let pdf = render_with(
        vec![Block::Image(png_image(png(4, 4, 0, 8, &[0; 20], &[])))],
        &opts,
    );
    let lines = content_lines(&pdf, 0);
    assert!(lines.iter().any(|l| l == "/Im1 Do"));
    assert!(!lines
        .iter()
        .any(|l| l.contains("BDC") || l.contains("BMC") || l == "EMC"));
    assert!(pdf.catalog().get("StructTreeRoot").is_none());
}

fn render_err(d: Vec<u8>, format: ImageFormat) -> Result<Vec<u8>, FolioError> {
    let mut i = png_image(d);
    i.format = format;
    render_pdf(
        &doc(vec![Block::Image(i)]),
        &Fonts::std14(),
        &Theme::standard(),
        &RenderOptions::default(),
    )
}

// REQ: FOLIO-REQ-074
#[test]
fn corrupt_and_hostile_images_are_errors_never_panics() {
    // A valid header with garbage pixel data passes layout (header only) and fails in the writer.
    let mut good = png(4, 4, 0, 8, &[0; 20], &[]);
    let at = good.windows(4).position(|w| w == b"IDAT").unwrap();
    let len = u32::from_be_bytes([good[at - 4], good[at - 3], good[at - 2], good[at - 1]]) as usize;
    good.splice(at + 4..at + 4 + len, vec![9_u8; len]);
    let crc = tool_folio_codec::crc32(&good[at..at + 4 + len]).to_be_bytes();
    good.splice(at + 4 + len..at + 8 + len, crc);
    assert!(render_err(good, ImageFormat::Png).is_err());
    // Mutation sweeps over several image kinds: every single-byte flip renders or errs.
    let rgba = png(2, 2, 6, 8, &[0; 18], &[]);
    let pal = png(
        2,
        1,
        3,
        8,
        &[0, 0, 1],
        &[(b"PLTE", vec![1, 2, 3, 4, 5, 6]), (b"tRNS", vec![9])],
    );
    let cases: Vec<(Vec<u8>, ImageFormat)> = vec![
        (rgba, ImageFormat::Png),
        (pal, ImageFormat::Png),
        (RGB_JPEG.to_vec(), ImageFormat::Jpeg),
        (CMYK_JPEG.to_vec(), ImageFormat::Jpeg),
    ];
    let mut errors = 0;
    for (data, format) in cases {
        for at in 0..data.len() {
            let mut m = data.clone();
            m[at] ^= 0xA5;
            if render_err(m, format).is_err() {
                errors += 1;
            }
        }
        for n in (0..data.len()).step_by(7) {
            assert!(render_err(data[..n].to_vec(), format).is_err());
        }
    }
    assert!(
        errors > 100,
        "mutants of the structure are refused ({errors})"
    );
}

// REQ: FOLIO-REQ-074
#[test]
fn the_writer_api_dedupes_bounds_and_checks_images() {
    let a = png(2, 2, 0, 8, &[0, 1, 2, 0, 3, 4], &[]);
    let b = png(2, 2, 0, 8, &[0, 5, 6, 0, 7, 8], &[]);
    let mut pdf = PdfDoc::new(Limits::default());
    let ia = pdf.add_image(&a).unwrap();
    assert_eq!(
        pdf.add_image(&a).unwrap(),
        ia,
        "the same bytes are the same image"
    );
    assert_ne!(pdf.add_image(&b).unwrap(), ia);
    assert!(matches!(
        pdf.add_image(b"GIF89a"),
        Err(FolioError::Invalid(_))
    ));
    // Limits.
    let mut few = PdfDoc::new(Limits::default().with_max_zip_entries(1));
    few.add_image(&a).unwrap();
    assert_eq!(few.add_image(&b), Err(FolioError::Limit("image count")));
    assert!(few.add_image(&a).is_ok(), "a known image costs nothing");
    let mut small = PdfDoc::new(Limits::default().with_max_total_bytes(10));
    assert_eq!(small.add_image(&a), Err(FolioError::Limit("image bytes")));
    let mut px = PdfDoc::new(Limits::default().with_max_image_pixels(3));
    assert!(matches!(px.add_image(&a), Err(FolioError::Limit(_))));
    // Drawing: sizes, text objects, unregistered images.
    let mut c = Content::new();
    assert!(c
        .draw_image(ia, (pts(0), pts(0)), (pts(0), pts(5)))
        .is_err());
    assert!(c
        .draw_image(ia, (pts(0), pts(0)), (pts(5), pts(-1)))
        .is_err());
    c.draw_image(ia, (pts(1), pts(2)), (pts(3), pts(4)))
        .unwrap();
    let mut other = PdfDoc::new(Limits::default());
    assert!(
        other.add_page(pts(10), pts(10), &c, vec![]).is_err(),
        "image not registered here"
    );
    pdf.add_page(pts(10), pts(10), &c, vec![]).unwrap();
    assert!(pdf.build().is_ok());
    let mut t = Content::new();
    t.begin_text().unwrap();
    assert!(t
        .draw_image(ia, (pts(0), pts(0)), (pts(1), pts(1)))
        .is_err());
    assert_eq!(stored(&[]).len(), 11);
}

// REQ: FOLIO-REQ-072
#[test]
fn a_document_with_images_between_text_renders_with_every_image_where_layout_put_it() {
    let img = |fill: u8| png_image(png(30, 30, 0, 8, &[fill; 30 * 31], &[]));
    let mut blocks = Vec::new();
    for i in 0..6 {
        blocks.push(para(&"alpha bravo charlie ".repeat(10 + i)));
        blocks.push(Block::Image(img((i % 2) as u8)));
    }
    let d = doc(blocks);
    let tree = layout(&d, &Fonts::std14(), &Theme::standard(), &Options::default()).unwrap();
    let bytes = render_pdf(
        &d,
        &Fonts::std14(),
        &Theme::standard(),
        &RenderOptions::default(),
    )
    .unwrap();
    let pdf = Pdf::parse(bytes);
    assert_eq!(pdf.pages().len(), tree.pages.len());
    for (pi, page) in tree.pages.iter().enumerate() {
        let want = page
            .items
            .iter()
            .filter(|i| matches!(i.kind, tool_folio_layout::ItemKind::Image(_)))
            .count();
        let got = content_lines(&pdf, pi)
            .iter()
            .filter(|l| l.ends_with(" Do"))
            .count();
        assert_eq!(got, want, "page {pi}");
    }
    assert_eq!(xobjects(&pdf).len(), 2, "two distinct images");
}

// ---------------------------------------------------------------------------------------------
// Review fixes for F5.8 (S1 to S5, N1 to N8) and tests that do not check the writer against itself.

const MULTI_RGB: &[u8] = include_bytes!("data/multichunk-rgb.png");
const MULTI_RGB_RGBA: &[u8] = include_bytes!("data/multichunk-rgb.rgba");
const MULTI_PAL: &[u8] = include_bytes!("data/multichunk-palette.png");
const MULTI_PAL_RGBA: &[u8] = include_bytes!("data/multichunk-palette.rgba");
const GRAY16_KEY: &[u8] = include_bytes!("data/gray16-trns.png");
const TRAILER_JPEG: &[u8] = include_bytes!("data/rgb-baseline-trailer.jpg");

/// Undo the PNG filters of `raw` (rows of one filter byte and `stride` bytes), independently of
/// the codec: the reference algorithm from the PNG specification.
fn unfilter(raw: &[u8], stride: usize, bpp: usize) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    for (y, row) in raw.chunks(stride + 1).enumerate() {
        let (ft, data) = (row[0], &row[1..]);
        for (x, v) in data.iter().enumerate() {
            let a = if x >= bpp {
                out[y * stride + x - bpp]
            } else {
                0
            };
            let b = if y > 0 { out[(y - 1) * stride + x] } else { 0 };
            let c = if y > 0 && x >= bpp {
                out[(y - 1) * stride + x - bpp]
            } else {
                0
            };
            let add = match ft {
                0 => 0,
                1 => a,
                2 => b,
                3 => u16::midpoint(u16::from(a), u16::from(b)) as u8,
                4 => {
                    let p = i32::from(a) + i32::from(b) - i32::from(c);
                    let (pa, pb, pc) = (
                        (p - i32::from(a)).abs(),
                        (p - i32::from(b)).abs(),
                        (p - i32::from(c)).abs(),
                    );
                    if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    }
                }
                n => panic!("filter {n}"),
            };
            out.push(v.wrapping_add(add));
        }
    }
    out
}

/// Recompute every PNG chunk CRC so a mutant gets past the checksum.
fn repair_crcs(v: &mut [u8]) {
    let mut pos = 8_usize;
    while pos + 8 <= v.len() {
        let len = u32::from_be_bytes([v[pos], v[pos + 1], v[pos + 2], v[pos + 3]]) as usize;
        let end = pos + 8 + len;
        if end + 4 > v.len() {
            break;
        }
        let crc = crc32(&v[pos + 4..end]).to_be_bytes();
        v[end..end + 4].copy_from_slice(&crc);
        pos = end + 4;
    }
}

/// The soft-masked image with its decoded planes, as [`planes`], from any PNG.
fn alpha_planes(data: Vec<u8>) -> (V, Vec<u8>, Vec<u8>) {
    let (d, color, _, alpha) = planes(&render(vec![Block::Image(png_image(data))]));
    (d, color, alpha)
}

// REQ: FOLIO-REQ-072
#[test]
fn a_sixteen_bit_colour_key_goes_through_a_soft_mask_so_readers_see_the_whole_key() {
    // Poppler and Ghostscript compare a /Mask key at 16 bits against the high byte only, so a key
    // of 0x1234 would leave that pixel opaque and mask every pixel with high byte 0x12.
    // Gray: key 0x1234; the other two pixels share its high byte.
    let raw = [0, 0x12, 0x34, 0x12, 0xFF, 0x12, 0x00];
    let gray = png(3, 1, 0, 16, &raw, &[(b"tRNS", vec![0x12, 0x34])]);
    let pdf = render(vec![Block::Image(png_image(gray))]);
    let (_, d) = xobjects(&pdf)
        .into_iter()
        .find(|(_, d)| d.get("SMask").is_some())
        .expect("an SMask, not a /Mask");
    assert!(d.get("Mask").is_none(), "no colour-key mask at 16 bits");
    assert_eq!(name(&d, "ColorSpace"), "DeviceGray");
    assert_eq!(d.get("BitsPerComponent").unwrap().int(), 8);
    let (_, color, _, alpha) = planes(&pdf);
    assert_eq!(color, [0x12, 0x12, 0x12], "high bytes");
    assert_eq!(alpha, [0, 255, 255], "only the exact key is transparent");
    // RGB: key (0x1111, 0x2222, 0x3333); a neighbour differing in the low byte only stays opaque.
    let raw = [
        0, 0x11, 0x11, 0x22, 0x22, 0x33, 0x33, 0x11, 0x11, 0x22, 0x22, 0x33, 0x34,
    ];
    let key = vec![0x11, 0x11, 0x22, 0x22, 0x33, 0x33];
    let rgb = png(2, 1, 2, 16, &raw, &[(b"tRNS", key)]);
    let (d, color, alpha) = alpha_planes(rgb);
    assert!(d.get("Mask").is_none());
    assert_eq!(name(&d, "ColorSpace"), "DeviceRGB");
    assert_eq!(color, [0x11, 0x22, 0x33, 0x11, 0x22, 0x33]);
    assert_eq!(alpha, [0, 255]);
    // 16-bit without a key stays a pass-through with its depth; an 8-bit key stays a /Mask.
    let plain = png(1, 1, 0, 16, &[0, 1, 2], &[]);
    let (_, d) = only(&render(vec![Block::Image(png_image(plain))]));
    assert_eq!(d.get("BitsPerComponent").unwrap().int(), 16);
    assert!(d.get("SMask").is_none());
}

// REQ: FOLIO-REQ-072
#[test]
fn a_pillow_gray16_png_with_a_colour_key_has_exactly_one_transparent_pixel() {
    let (d, color, alpha) = alpha_planes(GRAY16_KEY.to_vec());
    assert!(d.get("Mask").is_none());
    let (mut want_color, mut want_alpha) = (Vec::new(), Vec::new());
    for y in 0..4_u32 {
        for x in 0..8_u32 {
            let v = (x * 8000 + y * 100) % 65536;
            want_color.push((v >> 8) as u8);
            want_alpha.push(if v == 24100 { 0 } else { 255 });
        }
    }
    assert_eq!(color, want_color, "high bytes of the 16-bit samples");
    assert_eq!(alpha, want_alpha);
    assert_eq!(
        want_alpha.iter().filter(|a| **a == 0).count(),
        1,
        "(3,2) and (3,3) share the key's high byte and stay opaque"
    );
}

/// A PNG that claims `w` by `h` pixels of `color` and `depth` and carries `body` as its IDAT.
fn claimed(w: u32, h: u32, depth: u8, color: u8, extra: &[Vec<u8>], body: &[u8]) -> Vec<u8> {
    let mut ihdr = w.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[depth, color, 0, 0, 0]);
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    out.extend(chunk(b"IHDR", &ihdr));
    for c in extra {
        out.extend_from_slice(c);
    }
    out.extend(chunk(b"IDAT", body));
    out.extend(chunk(b"IEND", &[]));
    out
}

// REQ: FOLIO-REQ-074
#[test]
fn a_small_file_that_claims_a_huge_alpha_image_is_refused_from_its_header_alone() {
    let expanded = FolioError::Limit("image expanded size");
    // 8000 by 8000 RGBA with 20 bytes of IDAT: the reviewer's 256 MB amplification case.
    let bomb = claimed(8000, 8000, 8, 6, &[], &[0x78, 1, 1, 2, 3, 4, 5, 6, 7, 8]);
    assert!(bomb.len() < 100);
    let started = std::time::Instant::now();
    let mut pdf = PdfDoc::new(Limits::default());
    assert_eq!(pdf.add_image(&bomb), Err(expanded));
    // Through the whole pipeline: the layout accepts the header, the writer refuses it.
    assert_eq!(render_err(bomb, ImageFormat::Png), Err(expanded));
    // Other alpha routes: gray + alpha, 16-bit RGBA, a palette with tRNS, a 16-bit key.
    let plte = chunk(b"PLTE", &[1, 2, 3]);
    let trns = chunk(b"tRNS", &[7]);
    for data in [
        claimed(8000, 8000, 16, 4, &[], &[0]),
        claimed(4000, 4000, 16, 6, &[], &[0]),
        claimed(6000, 6000, 8, 3, &[plte, trns], &[0]),
        claimed(6000, 6000, 16, 2, &[chunk(b"tRNS", &[0; 6])], &[0]),
    ] {
        assert_eq!(
            PdfDoc::new(Limits::default()).add_image(&data),
            Err(expanded)
        );
    }
    let took = started.elapsed();
    assert!(took < std::time::Duration::from_millis(500), "{took:?}");
    // A pass-through image is not capped by the expansion rule: its garbage fails the decode.
    let rgb = claimed(8000, 8000, 8, 2, &[], &[0x78, 1, 1, 2, 3, 4]);
    let e = PdfDoc::new(Limits::default()).add_image(&rgb).unwrap_err();
    assert!(matches!(e, FolioError::Malformed(_)), "{e:?}");
}

// REQ: FOLIO-REQ-074
#[test]
fn the_expansion_bound_is_a_sixteenth_of_the_entry_limit_and_ordinary_images_pass() {
    // RGBA 2 by 2 expands to 16 bytes of planes: allowed at entry limit 256, refused at 255.
    let data = png(2, 2, 6, 8, &[0; 18], &[]);
    let at =
        |entry: usize| PdfDoc::new(Limits::default().with_max_entry_bytes(entry)).add_image(&data);
    assert!(at(256).is_ok());
    assert_eq!(at(255), Err(FolioError::Limit("image expanded size")));
    // A gray image with alpha counts two planes, a palette three plus one.
    let ga = png(4, 2, 4, 8, &[0; 2 * 9], &[]);
    assert!(PdfDoc::new(Limits::default().with_max_entry_bytes(16 * 16))
        .add_image(&ga)
        .is_ok());
    assert!(
        PdfDoc::new(Limits::default().with_max_entry_bytes(16 * 15 + 15))
            .add_image(&ga)
            .is_err()
    );
    // Under the default limits a 1000 by 1000 RGBA image (4 MB of planes) is fine.
    let big = png(1000, 1000, 6, 8, &vec![0; 1000 * 4001], &[]);
    assert!(PdfDoc::new(Limits::default()).add_image(&big).is_ok());
}

/// The stream of the one image of a PDF rendered from a JPEG file, and its `/Length`.
fn jpeg_stream(bytes: &[u8]) -> (Vec<u8>, i64) {
    let pdf = render(vec![Block::Image(jpeg_image(bytes))]);
    let (id, d) = only(&pdf);
    (pdf.stream(id).to_vec(), d.get("Length").unwrap().int())
}

// REQ: FOLIO-REQ-072
#[test]
fn a_jpeg_with_a_trailer_is_embedded_cut_at_its_end_of_image_marker() {
    for n in [0_usize, 1, 31, 32, 33, 200, 4000] {
        let mut f = RGB_JPEG.to_vec();
        f.extend(std::iter::repeat_n(0x42_u8, n));
        let (stream, len) = jpeg_stream(&f);
        assert_eq!(stream, RGB_JPEG, "trailer of {n} bytes cut off");
        assert_eq!(len as usize, RGB_JPEG.len());
    }
    // A trailer that holds a whole second JPEG, as phones that save a motion photo write.
    let (stream, _) = jpeg_stream(TRAILER_JPEG);
    assert_eq!(stream, RGB_JPEG);
    assert!(TRAILER_JPEG.len() > RGB_JPEG.len() + 150);
    // Progressive files with many scans, restart markers and fill bytes before the end.
    assert_eq!(jpeg_stream(PROGRESSIVE).0, PROGRESSIVE);
    let mut fill = RGB_JPEG.to_vec();
    fill.splice(fill.len() - 2..fill.len() - 2, [0xFF, 0xFF, 0xFF]);
    assert_eq!(jpeg_stream(&fill).0, fill);
}

// REQ: FOLIO-REQ-074
#[test]
fn a_jpeg_without_a_scan_or_cut_short_is_refused_by_both_validation_and_the_writer() {
    let sos = RGB_JPEG.windows(2).position(|w| w == [0xFF, 0xDA]).unwrap();
    let mut no_scan = RGB_JPEG[..sos].to_vec();
    no_scan.extend_from_slice(&[0xFF, 0xD9]);
    let mut cut = RGB_JPEG[..RGB_JPEG.len() - 2].to_vec();
    // Even 40 trailing bytes after a cut do not hide it (no end-of-image marker in them).
    cut.extend(std::iter::repeat_n(0x11_u8, 40));
    for data in [no_scan, cut, RGB_JPEG[..sos + 5].to_vec()] {
        assert!(render_err(data.clone(), ImageFormat::Jpeg).is_err());
        assert!(PdfDoc::new(Limits::default()).add_image(&data).is_err());
        let d = doc(vec![Block::Image(jpeg_image(&data))]);
        assert!(tool_folio_ir::validate(&d, &Limits::default()).is_err());
    }
}

// REQ: FOLIO-REQ-074
#[test]
fn whatever_validation_accepts_the_writer_accepts_for_jpeg_and_for_png_up_to_pixel_data() {
    let structural = |e: &FolioError| match e {
        FolioError::Malformed(m) => {
            m.contains("chunk")
                || m.contains("PLTE")
                || m.contains("tRNS")
                || m.contains("pHYs")
                || m.contains("IEND")
                || m.contains("IDAT")
                || m.contains("crc")
                || m.contains("IHDR")
                || m.contains("signature")
        }
        _ => false,
    };
    let limits = Limits::default();
    let mut checked = 0_usize;
    // JPEG: validation reads the same structure the writer does, so it is all or nothing.
    for data in [RGB_JPEG, PROGRESSIVE, CMYK_JPEG, TRAILER_JPEG, GRAY_JPEG] {
        for at in 0..data.len() {
            let mut m = data.to_vec();
            m[at] ^= 0xC3;
            let valid =
                tool_folio_ir::validate(&doc(vec![Block::Image(jpeg_image(&m))]), &limits).is_ok();
            let wrote = render_err(m, ImageFormat::Jpeg).is_ok();
            assert_eq!(valid, wrote, "jpeg flip at {at}");
            checked += 1;
        }
        for n in (0..data.len()).step_by(3) {
            let valid =
                tool_folio_ir::validate(&doc(vec![Block::Image(jpeg_image(&data[..n]))]), &limits)
                    .is_ok();
            assert_eq!(
                valid,
                render_err(data[..n].to_vec(), ImageFormat::Jpeg).is_ok(),
                "cut {n}"
            );
        }
    }
    // PNG: a file validation accepts may still fail in the writer, but only for its pixel data.
    let mut sources: Vec<Vec<u8>> = vec![
        png(3, 2, 6, 8, &[0; 26], &[]),
        png(
            3,
            1,
            0,
            16,
            &[0, 1, 2, 3, 4, 5, 6],
            &[(b"tRNS", vec![0, 1])],
        ),
        png(
            2,
            1,
            3,
            8,
            &[0, 0, 1],
            &[
                (b"PLTE", vec![1, 2, 3, 4, 5, 6]),
                (b"tRNS", vec![9]),
                (b"pHYs", vec![0, 0, 0x2E, 0x23, 0, 0, 0x2E, 0x23, 1]),
            ],
        ),
        MULTI_RGB.to_vec(),
        MULTI_PAL.to_vec(),
        GRAY16_KEY.to_vec(),
    ];
    // The reviewer's file: pHYs after IDAT passes a header-only scan but not the decode.
    let mut late = png(2, 1, 0, 8, &[0, 10, 20], &[]);
    let iend = late.len() - 12;
    late.splice(
        iend..iend,
        chunk(b"pHYs", &[0, 0, 0x2E, 0x23, 0, 0, 0x2E, 0x23, 1]),
    );
    assert!(decode_png(&late, &limits).is_err());
    assert!(
        tool_folio_ir::validate(&doc(vec![Block::Image(png_image(late.clone()))]), &limits)
            .is_err(),
        "validation refuses what the writer refuses"
    );
    assert!(render_err(late.clone(), ImageFormat::Png).is_err());
    sources.push(late);
    let (mut pixel_errors, mut oks) = (0_usize, 0_usize);
    for data in &sources {
        for at in 8..data.len() {
            for flip in [0x01_u8, 0x40, 0xFF] {
                let mut m = data.clone();
                m[at] ^= flip;
                repair_crcs(&mut m);
                let valid = tool_folio_ir::validate(
                    &doc(vec![Block::Image(png_image(m.clone()))]),
                    &limits,
                )
                .is_ok();
                match render_err(m, ImageFormat::Png) {
                    Ok(_) => oks += 1,
                    Err(e) if valid => {
                        assert!(
                            !structural(&e),
                            "validation passed, writer says {e:?} (byte {at} ^ {flip:#x})"
                        );
                        pixel_errors += 1;
                    }
                    Err(_) => {}
                }
                checked += 1;
            }
        }
    }
    assert!(
        checked > 5000 && oks > 100 && pixel_errors > 20,
        "{checked} {oks} {pixel_errors}"
    );
}

// REQ: FOLIO-REQ-074
#[test]
fn a_png_sweep_with_repaired_checksums_reaches_the_decoder_and_the_writer() {
    // Without CRC repair almost every flip dies at the checksum; with it, mutants reach inflate,
    // unfiltering, palette lookup and the plane writer. Count the distinct refusals.
    let mut kinds = std::collections::BTreeSet::new();
    let mut written = 0_usize;
    for data in [MULTI_RGB, MULTI_PAL, GRAY16_KEY] {
        for at in 8..data.len() {
            let mut m = data.to_vec();
            m[at] ^= 0x5A;
            repair_crcs(&mut m);
            match render_err(m, ImageFormat::Png) {
                Ok(_) => written += 1,
                Err(e) => {
                    kinds.insert(format!("{e:?}"));
                }
            }
        }
        for n in (1..data.len()).step_by(5) {
            assert!(render_err(data[..n].to_vec(), ImageFormat::Png).is_err());
        }
    }
    assert!(written > 30, "{written} mutants still render");
    assert!(
        kinds.len() >= 8
            && kinds.iter().any(|k| k.contains("adler")
                || k.contains("deflate")
                || k.contains("shorter")
                || k.contains("inflate")),
        "{kinds:#?}"
    );
}

// REQ: FOLIO-REQ-072
#[test]
fn a_palette_index_beyond_the_palette_is_refused_on_both_routes() {
    let plte = (b"PLTE", vec![1, 2, 3, 4, 5, 6]);
    let bad = [0, 0, 1, 2, 0];
    let msg = FolioError::Malformed("palette index out of range");
    let plain = png(4, 1, 3, 8, &bad, &[(b"PLTE", plte.1.clone())]);
    assert_eq!(render_err(plain, ImageFormat::Png), Err(msg));
    let with_alpha = png(
        4,
        1,
        3,
        8,
        &bad,
        &[(b"PLTE", plte.1.clone()), (b"tRNS", vec![5])],
    );
    assert_eq!(render_err(with_alpha, ImageFormat::Png), Err(msg));
    let packed = png(4, 1, 3, 2, &[0, 0b0001_1000], &[(b"PLTE", plte.1.clone())]);
    assert_eq!(render_err(packed, ImageFormat::Png), Err(msg));
    let fine = png(4, 1, 3, 8, &[0, 0, 1, 1, 0], &[(b"PLTE", plte.1)]);
    assert!(render_err(fine, ImageFormat::Png).is_ok());
}

// REQ: FOLIO-REQ-072
#[test]
fn only_the_zlib_stream_is_embedded_not_padding_or_a_second_stream() {
    let raw = [0, 10, 20, 30, 0, 40, 50, 60];
    let base = png(3, 2, 0, 8, &raw, &[]);
    let one = idat_of(&base);
    for tail in [vec![0_u8; 5000], stored(&raw), vec![0xDE, 0xAD], vec![0]] {
        let body = [one.clone(), tail].concat();
        let data = claimed(3, 2, 8, 0, &[], &body);
        let pdf = render(vec![Block::Image(png_image(data))]);
        let (id, d) = only(&pdf);
        assert_eq!(pdf.stream(id), one.as_slice());
        assert_eq!(d.get("Length").unwrap().int() as usize, one.len());
        assert_eq!(zlib_decompress(pdf.stream(id), 1 << 10).unwrap(), raw);
    }
    // The same through several IDAT chunks: the chunks are joined, then cut at the stream end.
    let mut split = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let body = [one.clone(), vec![0_u8; 300]].concat();
    split.extend(chunk(b"IHDR", &[0, 0, 0, 3, 0, 0, 0, 2, 8, 0, 0, 0, 0]));
    for part in body.chunks(9) {
        split.extend(chunk(b"IDAT", part));
    }
    split.extend(chunk(b"IEND", &[]));
    let pdf = render(vec![Block::Image(png_image(split))]);
    let (id, _) = only(&pdf);
    assert_eq!(pdf.stream(id), one.as_slice());
}

// REQ: FOLIO-REQ-072
#[test]
fn the_embedded_pixels_are_the_pillow_pixels_not_just_the_codecs() {
    // Passthrough of a multi-chunk file with real filters: undo the predictor ourselves and
    // compare with what Pillow decoded (RGBA bytes kept next to the fixture).
    let pdf = render(vec![Block::Image(png_image(MULTI_RGB.to_vec()))]);
    let (id, d) = only(&pdf);
    assert_eq!(name(&d, "ColorSpace"), "DeviceRGB");
    let p: std::collections::BTreeMap<String, i64> = parms(&d).into_iter().collect();
    assert_eq!((p["Predictor"], p["Colors"], p["Columns"]), (15, 3, 16));
    let raw = zlib_decompress(pdf.stream(id), 1 << 20).unwrap();
    let rgb = unfilter(&raw, 16 * 3, 3);
    let want: Vec<u8> = MULTI_RGB_RGBA
        .chunks(4)
        .flat_map(|px| px[..3].to_vec())
        .collect();
    assert_eq!(rgb, want, "decoded predictor rows equal Pillow's pixels");
    assert!(
        raw.chunks(16 * 3 + 1).any(|r| r[0] != 0),
        "the file really uses filters"
    );
    // The stream is the three IDAT chunks joined.
    let joined: Vec<u8> = {
        let mut out = Vec::new();
        let mut pos = 8;
        while pos < MULTI_RGB.len() {
            let len = u32::from_be_bytes(MULTI_RGB[pos..pos + 4].try_into().unwrap()) as usize;
            if &MULTI_RGB[pos + 4..pos + 8] == b"IDAT" {
                out.extend_from_slice(&MULTI_RGB[pos + 8..pos + 8 + len]);
            }
            pos += 12 + len;
        }
        out
    };
    assert_eq!(pdf.stream(id), joined.as_slice());
    // The codec agrees with Pillow too, so the planes below are checked against ground truth.
    let img = decode_png(MULTI_RGB, &Limits::default()).unwrap();
    assert_eq!(img.to_rgba8(&Limits::default()).unwrap(), MULTI_RGB_RGBA);
    // A palette with tRNS: colour plane and soft mask equal Pillow's RGBA.
    let (d, color, alpha) = alpha_planes(MULTI_PAL.to_vec());
    assert_eq!(name(&d, "ColorSpace"), "DeviceRGB");
    let want_color: Vec<u8> = MULTI_PAL_RGBA
        .chunks(4)
        .flat_map(|px| px[..3].to_vec())
        .collect();
    let want_alpha: Vec<u8> = MULTI_PAL_RGBA.chunks(4).map(|px| px[3]).collect();
    assert_eq!(color, want_color);
    assert_eq!(alpha, want_alpha);
    assert!(want_alpha.contains(&0) && want_alpha.contains(&128) && want_alpha.contains(&255));
}

// REQ: FOLIO-REQ-072
#[test]
fn every_passthrough_depth_decodes_back_to_the_source_pixels() {
    for (color, depth, channels) in [
        (0_u8, 1_u8, 1_usize),
        (0, 2, 1),
        (0, 4, 1),
        (0, 8, 1),
        (0, 16, 1),
        (2, 8, 3),
        (2, 16, 3),
    ] {
        let (w, h) = (7_usize, 5_usize);
        let stride = (w * channels * usize::from(depth)).div_ceil(8);
        let mut raw = Vec::new();
        for y in 0..h {
            raw.push((y % 5) as u8);
            raw.extend((0..stride).map(|x| ((x * 37 + y * 11 + usize::from(depth)) % 251) as u8));
        }
        let data = png(w as u32, h as u32, color, depth, &raw, &[]);
        let pdf = render(vec![Block::Image(png_image(data.clone()))]);
        let (id, _) = only(&pdf);
        let bpp = (channels * usize::from(depth)).div_ceil(8).max(1);
        let ours = unfilter(
            &zlib_decompress(pdf.stream(id), 1 << 16).unwrap(),
            stride,
            bpp,
        );
        let source = decode_png(&data, &Limits::default()).unwrap();
        assert_eq!(ours, source.pixels(), "colour {color} depth {depth}");
    }
}

// REQ: FOLIO-REQ-074
#[test]
fn an_image_handle_belongs_to_the_document_that_issued_it() {
    let a = png(2, 2, 0, 8, &[0, 1, 2, 0, 3, 4], &[]);
    let b = png(2, 2, 0, 8, &[0, 5, 6, 0, 7, 8], &[]);
    let (mut one, mut two) = (
        PdfDoc::new(Limits::default()),
        PdfDoc::new(Limits::default()),
    );
    let ia = one.add_image(&a).unwrap();
    let ib = two.add_image(&b).unwrap();
    assert_ne!(ia, ib, "same index, different image");
    let draw = |id| {
        let mut c = Content::new();
        c.draw_image(id, (pts(0), pts(0)), (pts(5), pts(5)))
            .unwrap();
        c
    };
    // Each document takes its own handle and refuses the other's.
    assert!(one.add_page(pts(10), pts(10), &draw(ia), vec![]).is_ok());
    assert_eq!(
        one.add_page(pts(10), pts(10), &draw(ib), vec![]),
        Err(FolioError::Invalid(
            "content uses an image from another document"
        ))
    );
    assert!(two.add_page(pts(10), pts(10), &draw(ib), vec![]).is_ok());
    assert!(two.add_page(pts(10), pts(10), &draw(ia), vec![]).is_err());
    // A handle past the end is unregistered, as before.
    let mut empty = PdfDoc::new(Limits::default());
    assert_eq!(
        empty.add_page(pts(10), pts(10), &draw(ia), vec![]),
        Err(FolioError::Invalid("content uses an unregistered image"))
    );
    // Two documents holding the same image at the same index issue interchangeable handles.
    let mut twin = PdfDoc::new(Limits::default());
    assert_eq!(twin.add_image(&a).unwrap(), ia);
    assert!(twin.add_page(pts(10), pts(10), &draw(ia), vec![]).is_ok());
    // One content stream cannot mix handles of different documents.
    let mut mixed = Content::new();
    mixed
        .draw_image(ia, (pts(0), pts(0)), (pts(1), pts(1)))
        .unwrap();
    assert_eq!(
        mixed.draw_image(ib, (pts(0), pts(0)), (pts(1), pts(1))),
        Err(FolioError::Invalid(
            "images from different documents in one content stream"
        ))
    );
}

// REQ: FOLIO-REQ-074
#[test]
fn an_image_drawn_at_a_size_that_rounds_to_zero_is_refused() {
    let mut pdf = PdfDoc::new(Limits::default());
    let id = pdf.add_image(&png(2, 2, 0, 8, &[0; 6], &[])).unwrap();
    let mut c = Content::new();
    // 1 EMU, 6 EMU: 0.000 in the matrix; 7 EMU rounds to a thousandth, 13 EMU is one exactly.
    for tiny in [1_i64, 6] {
        let e = c.draw_image(id, (pts(0), pts(0)), (Emu::from_raw(tiny), pts(5)));
        assert!(matches!(e, Err(FolioError::Invalid(_))), "{tiny}");
        let e = c.draw_image(id, (pts(0), pts(0)), (pts(5), Emu::from_raw(tiny)));
        assert!(matches!(e, Err(FolioError::Invalid(_))), "{tiny}");
    }
    assert!(c
        .draw_image(id, (pts(0), pts(0)), (Emu::from_raw(13), Emu::from_raw(13)))
        .is_ok());
    // And end to end: an explicit 1 EMU image is an error from layout, never a singular matrix.
    let mut i = png_image(png(4, 4, 0, 8, &[0; 20], &[]));
    i.width = Some(Emu::from_raw(1));
    i.height = Some(Emu::from_raw(1));
    let r = render_pdf(
        &doc(vec![Block::Image(i)]),
        &Fonts::std14(),
        &Theme::standard(),
        &RenderOptions::default(),
    );
    assert!(matches!(r, Err(FolioError::Invalid(_))), "{r:?}");
}

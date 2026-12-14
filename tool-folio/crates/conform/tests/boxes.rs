// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The binder document of F5.12 (paragraph boxes in three roles, a long box that is cut by a page, a
//! table, a binding margin that differs from the other three, a second section with the uniform margin)
//! rendered by every writer and checked across them: the text area of layout is the text area the DOCX
//! page margins give, the table is as wide as that text area in every writer, a box has the weight and
//! the clear space the DOCX border has, and HTML has as many boxes as layout has groups.

#![allow(
    clippy::cast_possible_wrap,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::similar_names,
    clippy::many_single_char_names,
    clippy::unreadable_literal,
    clippy::panic,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines
)]

mod fixtures;

use fixtures::binder::{binder_doc, binder_theme};
use fixtures::{accountant_theme, paragraph_doc, pts, statement_doc, PT};
use tool_folio_codec::{sha256_hex, Level, ZipArchive};
use tool_folio_core::{Ink, Limits};
use tool_folio_docx::{render_docx, render_docx_themed};
use tool_folio_html::{render_html, render_html_with_notes, RenderOptions as HtmlOptions};
use tool_folio_ir::{check_target, dump, Body, Document, Feature, Margins, Target};
use tool_folio_layout::{
    check_target_themed, dump as layout_dump, layout, Fonts, ItemKind, Options, PageTree, Theme,
    BOX_PADDING_POINTS,
};
use tool_folio_pdf::{render_pdf, RenderOptions};

const TWIP: i64 = 635;

fn tree() -> PageTree {
    let fonts = Fonts::tinos(&Limits::default()).unwrap();
    layout(&binder_doc(), &fonts, &binder_theme(), &Options::default()).unwrap()
}

fn docx_xml() -> String {
    let bytes = render_docx_themed(
        &binder_doc(),
        &binder_theme(),
        &Limits::default(),
        Level::Store,
    )
    .unwrap();
    let z = ZipArchive::parse(&bytes, &Limits::default()).unwrap();
    String::from_utf8(z.read(z.find("word/document.xml").unwrap()).unwrap()).unwrap()
}

fn attr(tag: &str, name: &str) -> i64 {
    let key = format!("{name}=\"");
    let rest = tag.split(&key).nth(1).unwrap();
    rest.split('"').next().unwrap().parse().unwrap()
}

/// `(page width, page height, top, right, bottom, left)` in twips of every `w:sectPr`.
fn sections() -> Vec<[i64; 6]> {
    docx_xml()
        .split("<w:sectPr>")
        .skip(1)
        .map(|s| {
            let sz = s
                .split("<w:pgSz ")
                .nth(1)
                .unwrap()
                .split("/>")
                .next()
                .unwrap();
            let mar = s
                .split("<w:pgMar ")
                .nth(1)
                .unwrap()
                .split("/>")
                .next()
                .unwrap();
            [
                attr(sz, "w:w"),
                attr(sz, "w:h"),
                attr(mar, "w:top"),
                attr(mar, "w:right"),
                attr(mar, "w:bottom"),
                attr(mar, "w:left"),
            ]
        })
        .collect()
}

// REQ: FOLIO-REQ-144
#[test]
fn the_text_area_of_layout_is_the_text_area_of_the_docx_page_margins() {
    let t = tree();
    let secs = sections();
    assert_eq!(secs.len(), 3);
    let mut seen = [false; 3];
    for p in &t.pages {
        let b = p.content_box().unwrap();
        let [w, h, top, right, bottom, left] = secs[p.section];
        assert_eq!(b.w.raw() / TWIP, w - left - right, "text width, page {p:?}");
        assert_eq!(b.h.raw() / TWIP, h - top - bottom, "text height");
        assert_eq!(b.x.raw() / TWIP, left, "left margin");
        assert_eq!(b.y.raw() / TWIP, bottom, "bottom margin (page coordinates)");
        assert_eq!((p.width.raw() / TWIP, p.height.raw() / TWIP), (w, h));
        seen[p.section] = true;
    }
    assert_eq!(seen, [true; 3]);
    // The sides themselves, in points.
    assert_eq!(secs[0][2..], [30 * 20, 24 * 20, 40 * 20, 60 * 20]);
    assert_eq!(secs[1][2..], [40 * 20, 50 * 20, 60 * 20, 70 * 20]);
    assert_eq!(
        secs[2][2..],
        [36 * 20; 4],
        "the uniform margin is on all four sides"
    );
    // Header and footer sit half a margin from their own edge.
    let xml = docx_xml();
    let first = xml
        .split("<w:pgMar ")
        .nth(1)
        .unwrap()
        .split("/>")
        .next()
        .unwrap();
    assert_eq!(attr(first, "w:header"), 30 * 20 / 2);
    assert_eq!(attr(first, "w:footer"), 40 * 20 / 2);
}

// REQ: FOLIO-REQ-144
#[test]
fn the_table_is_as_wide_as_the_text_area_in_every_writer() {
    let t = tree();
    let text_w = t.pages[0].content_box().unwrap().w.raw();
    assert_eq!(text_w, pts(400 - 24 - 60).raw());
    let table_block = t
        .blocks
        .iter()
        .find(|b| matches!(b.kind, tool_folio_layout::BlockKind::Table(_)))
        .unwrap();
    let tool_folio_layout::BlockKind::Table(info) = &table_block.kind else {
        panic!()
    };
    let total: i64 = info.widths.iter().map(|w| w.raw()).sum();
    assert_eq!(total, text_w, "layout resolves 100 % against the text area");
    // The DOCX grid adds up to the text width in twips.
    let xml = docx_xml();
    let grid: i64 = xml
        .split("<w:gridCol ")
        .skip(1)
        .take(3)
        .map(|g| attr(g, "w:w"))
        .sum();
    assert_eq!(grid, text_w / TWIP);
    // HTML writes the section container as wide as the text area and the page margins per side.
    let html = render_html(&binder_doc(), &binder_theme(), &HtmlOptions::default()).unwrap();
    assert!(html.contains("max-width:316pt"), "{html}");
    assert!(html.contains("@page{size:400pt 300pt;margin:30pt 24pt 40pt 60pt}"));
    assert!(html.contains("@page s1{size:500pt 280pt;margin:40pt 50pt 60pt 70pt}"));
    assert!(html.contains("@page s2{size:400pt 300pt;margin:36pt}"));
    assert!(html.contains("section.s1{page:s1;max-width:380pt}"));
}

// REQ: FOLIO-REQ-145
#[test]
fn a_box_has_the_weight_and_the_clear_space_of_the_docx_border_and_html_has_one_box_per_group() {
    let t = tree();
    let secs_boxes: Vec<usize> = t
        .pages
        .iter()
        .map(|p| {
            p.items
                .iter()
                .filter(|i| matches!(i.kind, ItemKind::Rect(_)))
                .count()
        })
        .collect();
    // Section 0: the pair, the indented, the hanging, then the long one cut across pages; one per
    // page for the pieces of the last.
    let pieces: usize = secs_boxes.iter().sum();
    let sec0_pages = t.pages.iter().filter(|p| p.section == 0).count();
    assert!(sec0_pages >= 3);
    // Table cells have no rectangles under the formal theme (no grid), so every rectangle is a box.
    let sec0: usize = t
        .pages
        .iter()
        .filter(|p| p.section == 0)
        .map(|p| {
            p.items
                .iter()
                .filter(|i| matches!(i.kind, ItemKind::Rect(_)))
                .count()
        })
        .sum();
    assert!(sec0 > 4, "four groups, the last in pieces: {sec0}");
    assert_eq!(pieces, sec0 + 2, "one box on each of the other two pages");
    // Weight: the DOCX border is `w:sz` eighths of a point, the layout stroke is that in EMU.
    let docx = {
        let bytes = render_docx_themed(
            &binder_doc(),
            &binder_theme(),
            &Limits::default(),
            Level::Store,
        )
        .unwrap();
        let z = ZipArchive::parse(&bytes, &Limits::default()).unwrap();
        String::from_utf8(z.read(z.find("word/styles.xml").unwrap()).unwrap()).unwrap()
    };
    let border = docx
        .split("<w:pBdr>")
        .nth(1)
        .unwrap()
        .split("</w:pBdr>")
        .next()
        .unwrap();
    let eighths = attr(border, "w:sz");
    let space = attr(border, "w:space");
    let rect = t.pages[0]
        .items
        .iter()
        .find_map(|i| match &i.kind {
            ItemKind::Rect(r) => Some(r),
            _ => None,
        })
        .unwrap();
    let (ink, weight) = rect.stroke.unwrap();
    assert_eq!(weight.raw(), eighths * PT / 8, "weight");
    assert_eq!(ink, Ink::Gray(0));
    assert_eq!(space, BOX_PADDING_POINTS, "clear space in points");
    assert_eq!(rect.fill, None);
    // The first line of text in the first box starts weight + clear space from the box edge.
    let rect_item = t.pages[0]
        .items
        .iter()
        .find(|i| matches!(i.kind, ItemKind::Rect(_)))
        .unwrap();
    let first_text = t.pages[0]
        .items
        .iter()
        .find(|i| matches!(&i.kind, ItemKind::Text(x) if x.text.starts_with("This")))
        .unwrap();
    assert_eq!(
        first_text.x.raw() - (rect_item.x.raw() - weight.raw() / 2),
        weight.raw() + space * PT
    );
    // HTML: a wrapper per group (four in section 0, one in each of the other sections) with the border and
    // the padding of the same weight and clear space.
    let html = render_html(&binder_doc(), &binder_theme(), &HtmlOptions::default()).unwrap();
    assert_eq!(html.matches("<div class=\"bx").count(), 6);
    assert!(html.contains(".bx{border:0.5pt solid #000000;padding:4pt;margin:0 0 6pt}"));
    assert!(
        html.split("<div class=\"bx").skip(1).all(|d| !d
            .split('>')
            .next()
            .unwrap()
            .contains("style")),
        "a box is a class, never an inline style"
    );
}

fn pdf_streams(d: &Document, th: &Theme, tagged: bool) -> Vec<String> {
    let opts = RenderOptions {
        tagged,
        ..RenderOptions::default()
    };
    let bytes = render_pdf(d, &Fonts::std14(), th, &opts).unwrap();
    String::from_utf8_lossy(&bytes)
        .lines()
        .map(str::to_string)
        .collect()
}

// REQ: FOLIO-REQ-145
#[test]
fn the_formal_pdf_strokes_each_box_with_black_only_and_fills_nothing() {
    let lines = pdf_streams(&binder_doc(), &binder_theme(), false);
    let res = lines.iter().filter(|l| l.ends_with(" re")).count();
    assert!(res >= 6, "six boxes at least: {res}");
    // Every rectangle is closed by a stroke, never a fill: no f, f*, B operator, no non-black colour.
    let ops: Vec<&str> = lines.iter().map(|l| l.trim()).collect();
    assert!(
        ops.iter().all(|l| *l != "f" && *l != "B" && *l != "f*"),
        "no fill operator"
    );
    assert!(ops.contains(&"S"));
    for l in &ops {
        let colour =
            l.ends_with(" rg") || l.ends_with(" RG") || l.ends_with(" k") || l.ends_with(" K");
        assert!(!colour, "colour operator {l}");
    }
    assert!(ops.contains(&"0 G"));
    // Each rectangle is inside an artifact sequence in the tagged file.
    let tagged = pdf_streams(&binder_doc(), &binder_theme(), true);
    for (i, l) in tagged.iter().enumerate() {
        if l.ends_with(" re") {
            let before = tagged[..i]
                .iter()
                .rev()
                .find(|x| x.contains("BMC") || x.contains("BDC"));
            assert!(
                before.is_some_and(|b| b.contains("/Artifact")),
                "rectangle outside an artifact: {before:?}"
            );
        }
    }
}

// REQ: FOLIO-REQ-146
#[test]
fn documents_with_neither_boxes_nor_side_margins_render_to_the_same_bytes_as_before() {
    // An explicit override equal to the uniform margin is the uniform margin in every writer.
    let th = accountant_theme();
    let lim = Limits::default();
    let fonts = Fonts::tinos(&lim).unwrap();
    for plain in [paragraph_doc(), statement_doc()] {
        let mut same = plain.clone();
        let Body::Flow(sections) = &mut same.body else {
            panic!()
        };
        for s in sections.iter_mut() {
            s.margins = Some(Margins::uniform(s.page.margin));
        }
        let tree_a = layout(&plain, &fonts, &th, &Options::default()).unwrap();
        let tree_b = layout(&same, &fonts, &th, &Options::default()).unwrap();
        assert_eq!(layout_dump(&tree_a), layout_dump(&tree_b));
        let (a, b) = (
            render_pdf(&plain, &fonts, &th, &RenderOptions::default()).unwrap(),
            render_pdf(&same, &fonts, &th, &RenderOptions::default()).unwrap(),
        );
        assert_eq!(a, b, "pdf");
        assert_eq!(
            render_docx(&plain, &lim).unwrap(),
            render_docx(&same, &lim).unwrap(),
            "docx"
        );
        assert_eq!(
            render_html(&plain, &th, &HtmlOptions::default()).unwrap(),
            render_html(&same, &th, &HtmlOptions::default()).unwrap(),
            "html"
        );
        // Only the IR dump names them.
        assert!(!dump(&plain).contains("margins"));
        assert!(dump(&same).contains("margins top="));
    }
    // A theme with boxed roles renders a document that does not use them as the theme without them.
    let (a, b) = (binder_theme(), accountant_theme());
    let d = paragraph_doc();
    assert_eq!(
        render_html(&d, &a, &HtmlOptions::default()).unwrap().len(),
        render_html(&d, &b, &HtmlOptions::default()).unwrap().len()
    );
}

// REQ: FOLIO-REQ-139
#[test]
fn the_capability_matrix_says_boxes_and_side_margins_are_native_in_pdf_docx_and_html() {
    let d = binder_doc();
    let th = binder_theme();
    // Neither a box nor a side margin is a degradation in any of the three writers.
    let about = |n: &&str| n.contains("box") || n.contains("margin");
    for t in [Target::Pdf, Target::Docx, Target::Html] {
        let notes = check_target_themed(&d, &th, t).unwrap();
        assert!(!notes.iter().any(about), "{t:?}: {notes:?}");
        assert!(!check_target(&d, t).unwrap().iter().any(about));
    }
    let (_, notes) = render_html_with_notes(&d, &th, &HtmlOptions::default()).unwrap();
    assert!(!notes.iter().any(|n| about(&&n[..])), "{notes:?}");
    assert!(tool_folio_ir::features(&d).contains(&Feature::SideMargins));
    assert!(tool_folio_layout::theme_features(&d, &th).contains(&Feature::ParaBox));
}

// REQ: FOLIO-REQ-147
#[test]
fn the_binder_document_has_its_own_pinned_digests() {
    let d = binder_doc();
    let th = binder_theme();
    let lim = Limits::default();
    let std = Fonts::std14();
    let tinos = Fonts::tinos(&lim).unwrap();
    let opts = RenderOptions::default();
    let plain = RenderOptions {
        tagged: false,
        ..RenderOptions::default()
    };
    let tree = layout(&d, &std, &th, &Options::default()).unwrap();
    let digest = |b: &[u8]| sha256_hex(b);
    let got = [
        ("ir dump", digest(dump(&d).as_bytes())),
        ("layout dump std14", digest(layout_dump(&tree).as_bytes())),
        (
            "pdf std14 tagged",
            digest(&render_pdf(&d, &std, &th, &opts).unwrap()),
        ),
        (
            "pdf std14 plain",
            digest(&render_pdf(&d, &std, &th, &plain).unwrap()),
        ),
        (
            "pdf tinos tagged",
            digest(&render_pdf(&d, &tinos, &th, &opts).unwrap()),
        ),
        (
            "docx",
            digest(&render_docx_themed(&d, &th, &lim, Level::Store).unwrap()),
        ),
        (
            "html",
            digest(
                render_html(&d, &th, &HtmlOptions::default())
                    .unwrap()
                    .as_bytes(),
            ),
        ),
    ];
    let names_and_digests: Vec<(&str, &str)> = got.iter().map(|(n, h)| (*n, h.as_str())).collect();
    assert_eq!(
        names_and_digests,
        PINNED_BINDER.to_vec(),
        "a writer's output for the binder document changed"
    );
}

/// The digests of the F5.12 binder document in every writer, taken when boxes and side margins were
/// added. A later change to a writer that alters this output must re-pin them on purpose.
const PINNED_BINDER: [(&str, &str); 7] = [
    (
        "ir dump",
        "08df8842ed4c832ad4ee8f421f0836f371f67d3fb1a42f1cd3e5ff3d48055796",
    ),
    (
        "layout dump std14",
        "3d574998231a9ad1fe035194a0a6ce02594926a7c1efba5a56295a3ae0ec9fe0",
    ),
    (
        "pdf std14 tagged",
        "9fb47a82eca14183627a5f8d336f97531ee1a59a6826604ff1055b7e381dc41a",
    ),
    (
        "pdf std14 plain",
        "68ac1e6a25d29e1223591efb63d86f9822309eaa0cd780bd702778784922d7dd",
    ),
    (
        "pdf tinos tagged",
        "57c6d900929f6383580a6b7d3c6e80c94345b5a5a7028b5c3bb1378bf217f0d2",
    ),
    (
        "docx",
        "c6fc05f2583b72722c1e000027dba20a0b16789d32a32043951cb4dff728a813",
    ),
    (
        "html",
        "b17a5c5cdd0bbffbc0937e5a9c7fd82adbc143c325d1edb9662c08840339b439",
    ),
];

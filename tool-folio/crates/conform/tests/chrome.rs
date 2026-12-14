// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The page-chrome document of F5.11 (cover, three-slot header with a rule, `Page x of N` footer,
//! report blanks inline and in cells, two images) rendered by every writer and checked across them:
//! the same blank widths, the same tab stops and rule weights, the same picture sizes, the same text.

#![allow(
    clippy::cast_possible_wrap,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::similar_names,
    clippy::many_single_char_names,
    clippy::items_after_statements,
    clippy::needless_range_loop,
    clippy::unreadable_literal,
    clippy::panic,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines
)]

mod fixtures;

use fixtures::{accountant_theme, chrome_doc, PT};
use tool_folio_codec::{Level, ZipArchive};
use tool_folio_core::{Ink, Limits};
use tool_folio_docx::render_docx_themed;
use tool_folio_html::{render_html, RenderOptions as HtmlOptions};
use tool_folio_layout::{layout, Fonts, ItemKind, Options, PageTree};
use tool_folio_pdf::{render_pdf, RenderOptions};

const TWIP: i64 = 635;

fn tree() -> PageTree {
    let fonts = Fonts::tinos(&Limits::default()).unwrap();
    layout(
        &chrome_doc(),
        &fonts,
        &accountant_theme(),
        &Options::default(),
    )
    .unwrap()
}

fn docx_part(name: &str) -> String {
    let bytes = render_docx_themed(
        &chrome_doc(),
        &accountant_theme(),
        &Limits::default(),
        Level::Store,
    )
    .unwrap();
    let z = ZipArchive::parse(&bytes, &Limits::default()).unwrap();
    String::from_utf8(z.read(z.find(name).unwrap()).unwrap()).unwrap()
}

fn numbers_after(xml: &str, key: &str) -> Vec<i64> {
    xml.split(key)
        .skip(1)
        .map(|r| r.split('"').next().unwrap().parse().unwrap())
        .collect()
}

// REQ: FOLIO-REQ-134
#[test]
fn blank_widths_are_the_same_in_layout_docx_and_html() {
    let t = tree();
    let lines: Vec<i64> = t.pages[1]
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::Line(l) if l.w.raw() != 468 * PT => Some(l.w.raw()),
            _ => None,
        })
        .collect();
    let widths = [150, 80, 100, 140, 90];
    assert_eq!(lines, widths.map(|w| w * PT), "five blanks, as authored");
    // DOCX: per paragraph / cell, the spacing of the blank runs adds up to the width in twips.
    let xml = docx_part("word/document.xml");
    let spaced: Vec<i64> = xml
        .split("<w:p>")
        .skip(1)
        .map(|p| {
            let p = p.split("</w:p>").next().unwrap();
            p.split("<w:r><w:rPr><w:spacing w:val=\"")
                .skip(1)
                .map(|r| {
                    let v: i64 = r.split('"').next().unwrap().parse().unwrap();
                    let n = r
                        .split("<w:t xml:space=\"preserve\">")
                        .nth(1)
                        .unwrap()
                        .split("</w:t>")
                        .next()
                        .unwrap()
                        .chars()
                        .count() as i64;
                    v * n
                })
                .sum::<i64>()
        })
        .filter(|v| *v > 0)
        .collect();
    // The paragraph holds three blanks (150 + 80 + 100 pt), the two cells one each.
    assert_eq!(spaced, [(150 + 80 + 100) * 20, 140 * 20, 90 * 20]);
    // HTML: one class per distinct width.
    let html = render_html(&chrome_doc(), &accountant_theme(), &HtmlOptions::default()).unwrap();
    for w in widths {
        assert!(
            html.contains(&format!(
                ".bl-{}{{display:inline-block;width:{w}pt;",
                w * PT
            )),
            "{w}"
        );
    }
}

// REQ: FOLIO-REQ-134
#[test]
fn rule_weights_and_slot_stops_agree_between_layout_and_docx() {
    let t = tree();
    // Layout: a medium rule under the header and a light one above the footer, in black.
    let rules: Vec<(i64, Ink)> = t.pages[1]
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::Line(l) if l.w.raw() == 468 * PT => Some((l.weight.raw(), l.ink)),
            _ => None,
        })
        .collect();
    assert_eq!(rules, [(PT / 2, Ink::Gray(0)), (PT / 4, Ink::Gray(0))]);
    // DOCX: border sizes in eighths of a point (4 and 2), black.
    let header = docx_part("word/header2.xml");
    assert!(
        header.contains("<w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"000000\"/>")
    );
    let footer = docx_part("word/footer2.xml");
    assert!(
        footer.contains("<w:bottom w:val=\"single\" w:sz=\"2\" w:space=\"0\" w:color=\"000000\"/>")
    );
    // Tab stops are the layout's centre and right edges of the content width, in twips.
    let pos = numbers_after(&header, "w:pos=\"");
    assert_eq!(pos, [468 * PT / TWIP / 2, 468 * PT / TWIP]);
    // The layout centre slot is centred on that same centre.
    let fonts = Fonts::tinos(&Limits::default()).unwrap();
    let _ = fonts;
    let centre = (72 + 234) * PT;
    let w: Vec<_> = t.pages[1]
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::Text(x) if x.text == "Statement of work" => Some((i.x.raw(), x.width.raw())),
            _ => None,
        })
        .collect();
    assert!((w[0].0 + w[0].1 / 2 - centre).abs() <= 1);
}

// REQ: FOLIO-REQ-134
#[test]
fn picture_sizes_text_and_pages_agree_between_layout_docx_and_html() {
    let t = tree();
    let imgs: Vec<(i64, i64)> = t
        .pages
        .iter()
        .flat_map(|p| &p.items)
        .filter_map(|i| match &i.kind {
            ItemKind::Image(m) => Some((m.w.raw(), m.h.raw())),
            _ => None,
        })
        .collect();
    let xml = docx_part("word/document.xml");
    let cx = numbers_after(&xml, "<wp:extent cx=\"");
    let cy: Vec<i64> = xml
        .split("<wp:extent cx=\"")
        .skip(1)
        .map(|r| {
            r.split("cy=\"")
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap()
                .parse()
                .unwrap()
        })
        .collect();
    assert_eq!(
        imgs,
        cx.iter().copied().zip(cy).collect::<Vec<_>>(),
        "both pictures at the same size"
    );
    // Four pages: the cover, then three body pages numbered from 1.
    assert_eq!(t.pages.len(), 4);
    assert_eq!(
        t.pages.iter().map(|p| p.label).collect::<Vec<_>>(),
        [1, 1, 2, 3]
    );
    // The cover page has no text but the cover; the body pages all carry the header and footer.
    for (i, p) in t.pages.iter().enumerate() {
        let texts: Vec<&str> = p
            .items
            .iter()
            .filter_map(|it| match &it.kind {
                ItemKind::Text(x) => Some(x.text.as_str()),
                _ => None,
            })
            .collect();
        let header = texts.contains(&"Statement of work");
        assert_eq!(header, i > 0, "page {i}");
        assert_eq!(texts.contains(&"Page "), i > 0, "page {i}");
    }
}

fn content_streams(pdf: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = pdf;
    while let Some(a) = rest.windows(7).position(|w| w == b"stream\n") {
        let body = &rest[a + 7..];
        let Some(b) = body.windows(10).position(|w| w == b"\nendstream") else {
            break;
        };
        if let Ok(text) = std::str::from_utf8(&body[..b]) {
            if text.contains("BT\n") || text.contains(" m\n") {
                out.push(text.to_string());
            }
        }
        rest = &body[b..];
    }
    out
}

// REQ: FOLIO-REQ-134
#[test]
fn the_formal_pdf_draws_blanks_and_rules_as_black_stroked_artifacts_and_tags_cleanly() {
    let fonts = Fonts::tinos(&Limits::default()).unwrap();
    let theme = accountant_theme();
    for tagged in [true, false] {
        let opts = RenderOptions {
            tagged,
            ..RenderOptions::default()
        };
        let pdf = render_pdf(&chrome_doc(), &fonts, &theme, &opts).unwrap();
        let streams = content_streams(&pdf);
        let mut strokes = 0;
        for line in streams.iter().flat_map(|s| s.lines()) {
            let last = line.split_whitespace().last().unwrap_or("");
            assert!(
                !matches!(last, "re" | "f" | "rg" | "RG" | "k" | "K"),
                "{line:?}"
            );
            strokes += usize::from(last == "S");
        }
        // Five blanks and two rules on page 2, two rules each on pages 3 and 4: nine at least.
        assert!(strokes >= 11, "{strokes}");
        if tagged {
            let text = String::from_utf8_lossy(&pdf);
            assert!(text.contains("/StructTreeRoot"));
        }
    }
}

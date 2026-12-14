// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The accountants' acceptance documents rendered by every writer, checked against each other:
//! the rules layout draws are the borders DOCX writes and the classes HTML gives, on the same
//! rows and the same columns; the paragraph measures layout places are the ones the DOCX styles
//! name. (Test numbers refer to the acceptance list of the F5.10 request.)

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

use fixtures::{accountant_theme, paragraph_doc, statement_doc, INDENT_EMU, LEADING_PT, PT};
use std::collections::BTreeMap;
use tool_folio_codec::{Level, ZipArchive};
use tool_folio_core::Limits;
use tool_folio_docx::render_docx_themed;
use tool_folio_html::{render_html, RenderOptions};
use tool_folio_layout::{layout, Fonts, ItemKind, Options, PageTree};

const TWIP: i64 = 635;

fn tree(d: &tool_folio_ir::Document) -> PageTree {
    let fonts = Fonts::tinos(&Limits::default()).unwrap();
    layout(d, &fonts, &accountant_theme(), &Options::default()).unwrap()
}

fn docx_part(d: &tool_folio_ir::Document, name: &str) -> String {
    let bytes =
        render_docx_themed(d, &accountant_theme(), &Limits::default(), Level::Store).unwrap();
    let z = ZipArchive::parse(&bytes, &Limits::default()).unwrap();
    String::from_utf8(z.read(z.find(name).unwrap()).unwrap()).unwrap()
}

/// `(attribute value)` of `attr` in `tag`, for the first `tag` in `xml` at or after `from`.
fn attr<'a>(xml: &'a str, from: usize, tag: &str, attr: &str) -> Option<&'a str> {
    let at = xml[from..].find(&format!("<{tag} "))? + from;
    let end = xml[at..].find('>')? + at;
    let key = format!("{attr}=\"");
    let k = xml[at..end].find(&key)? + at + key.len();
    Some(&xml[k..xml[k..].find('"')? + k])
}

/// Per row of the first table: the cells' widths (twips) and whether each has a top and a bottom
/// border, read from `document.xml`.
fn docx_rows(xml: &str) -> Vec<Vec<(i64, bool, bool)>> {
    let mut rows = Vec::new();
    for tr in xml.split("<w:tr>").skip(1) {
        let tr = tr.split("</w:tr>").next().unwrap();
        let mut cells = Vec::new();
        for tc in tr.split("<w:tc>").skip(1) {
            let tcpr = tc.split("</w:tcPr>").next().unwrap();
            let w: i64 = attr(tcpr, 0, "w:tcW", "w:w").unwrap().parse().unwrap();
            cells.push((
                w,
                tcpr.contains("<w:top w:val=\"single\""),
                tcpr.contains("<w:bottom w:val=\"double\""),
            ));
        }
        rows.push(cells);
    }
    rows
}

// REQ: FOLIO-REQ-124
#[test]
fn statement_rules_are_the_same_rows_and_columns_in_layout_docx_and_html() {
    let d = statement_doc();
    let t = tree(&d);
    // Layout: the lines of each row node, with their extents.
    let mut by_row: BTreeMap<u32, Vec<(i64, i64)>> = BTreeMap::new();
    for it in t.pages.iter().flat_map(|p| &p.items) {
        if let ItemKind::Line(l) = &it.kind {
            by_row
                .entry(it.node.path()[3])
                .or_default()
                .push((it.x.raw(), l.w.raw()));
        }
    }
    assert_eq!(by_row.keys().copied().collect::<Vec<_>>(), [5, 7]);
    assert_eq!(by_row[&5].len(), 1, "subtotal: one rule");
    assert_eq!(by_row[&7].len(), 3, "total: one above, two below");
    let margin = 72 * PT;

    // DOCX: the same rows carry borders, on the cells that start at the money column.
    let xml = docx_part(&d, "word/document.xml");
    let rows = docx_rows(&xml);
    assert_eq!(rows.len(), 8);
    for (r, cells) in rows.iter().enumerate() {
        let ruled: Vec<bool> = cells.iter().map(|c| c.1).collect();
        match r {
            5 | 7 => assert_eq!(ruled, [false, false, true]),
            _ => assert!(ruled.iter().all(|b| !b), "row {r}"),
        }
        let double: Vec<bool> = cells.iter().map(|c| c.2).collect();
        assert_eq!(double.iter().any(|b| *b), r == 7, "row {r} double rule");
        // The layout rule spans exactly the cells with a border: its left edge is the sum of the
        // widths before them and its length their widths (within a twip of rounding).
        if let Some(lines) = by_row.get(&(r as u32)) {
            let before: i64 = cells.iter().take_while(|c| !c.1).map(|c| c.0).sum();
            let under: i64 = cells.iter().filter(|c| c.1).map(|c| c.0).sum();
            for (x, w) in lines {
                assert!(
                    ((x - margin) / TWIP - before).abs() <= 1,
                    "row {r} left edge"
                );
                assert!((w / TWIP - under).abs() <= 1, "row {r} length");
            }
        }
    }

    // HTML: the same rows carry the role classes, and the same cells the rule classes.
    let html = render_html(&d, &accountant_theme(), &RenderOptions::default()).unwrap();
    let body = &html[html.find("<main").unwrap()..];
    let trs: Vec<&str> = body.split("<tr").skip(1).collect();
    assert_eq!(trs.len(), 8);
    for (r, tr) in trs.iter().enumerate() {
        let cells: Vec<&str> = tr
            .split("<td")
            .skip(1)
            .chain(tr.split("<th").skip(1))
            .collect();
        let ruled: usize = cells
            .iter()
            .filter(|c| {
                c.starts_with(" class=\"")
                    && c.split('"').nth(1).unwrap().split(' ').any(|k| k == "ru")
            })
            .count();
        match r {
            5 | 7 => assert_eq!(ruled, 1, "row {r}"),
            _ => assert_eq!(ruled, 0, "row {r}"),
        }
        assert_eq!(tr.contains(" rd"), r == 7, "row {r} double rule");
    }
    let role_of = |r: usize| trs[r].split('>').next().unwrap();
    assert!(role_of(1).contains("rr-banner"));
    assert!(role_of(2).contains("rr-opening"));
    assert!(role_of(5).contains("rr-subtotal"));
    assert!(role_of(7).contains("rr-total"));
}

// REQ: FOLIO-REQ-124
#[test]
fn the_paragraph_measures_layout_places_are_the_ones_the_docx_styles_name() {
    let d = paragraph_doc();
    let t = tree(&d);
    // Layout: baselines of the first paragraph's lines, its left edges and the gap made by the
    // spacer between the italic line and the second paragraph.
    let mut lines: BTreeMap<i64, Vec<(i64, &str)>> = BTreeMap::new();
    for it in &t.pages[0].items {
        if let ItemKind::Text(x) = &it.kind {
            lines
                .entry(-it.y.raw())
                .or_default()
                .push((it.x.raw(), &x.text));
        }
    }
    let ys: Vec<i64> = lines.keys().map(|k| -k).collect();
    assert_eq!(ys[0] - ys[1], LEADING_PT * PT, "leading in layout");
    let first = lines
        .values()
        .next()
        .unwrap()
        .iter()
        .map(|e| e.0)
        .min()
        .unwrap();
    assert_eq!(first - 72 * PT, INDENT_EMU, "indent in layout");

    let styles = docx_part(&d, "word/styles.xml");
    let at = styles.find("w:styleId=\"TSP_legal\"").unwrap();
    assert_eq!(
        attr(&styles, at, "w:spacing", "w:line"),
        Some((LEADING_PT * PT / TWIP).to_string().as_str())
    );
    assert_eq!(attr(&styles, at, "w:spacing", "w:lineRule"), Some("exact"));
    assert_eq!(
        attr(&styles, at, "w:ind", "w:left"),
        Some((INDENT_EMU / TWIP).to_string().as_str())
    );
    assert_eq!(attr(&styles, at, "w:jc", "w:val"), Some("both"));
    let italic = styles.find("w:styleId=\"TSC_see\"").unwrap();
    assert!(styles[italic..(italic + 400).min(styles.len())].contains("<w:i/>"));

    // The spacer: its height is the extra gap layout leaves and the exact line of its DOCX paragraph.
    let xml = docx_part(&d, "word/document.xml");
    let line = attr(&xml, 0, "w:spacing", "w:line").unwrap();
    let spacer_twips: i64 = line.parse().unwrap();
    let plain = {
        let mut p = paragraph_doc();
        if let tool_folio_ir::Body::Flow(s) = &mut p.body {
            s[0].blocks.remove(2);
        }
        let t = tree(&p);
        let mut ys: Vec<i64> = t.pages[0]
            .items
            .iter()
            .filter_map(|i| matches!(i.kind, ItemKind::Text(_)).then_some(i.y.raw()))
            .collect();
        ys.sort_unstable();
        ys.dedup();
        ys
    };
    let with: Vec<i64> = {
        let mut v: Vec<i64> = t.pages[0]
            .items
            .iter()
            .filter_map(|i| matches!(i.kind, ItemKind::Text(_)).then_some(i.y.raw()))
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    // Without the spacer the last line of the document is higher on the page by exactly its height.
    assert_eq!(plain[0] - with[0], spacer_twips * TWIP);
    assert_eq!(spacer_twips * TWIP, 12 * PT);
}

/// The text of every stream in a PDF that is plain ASCII and holds page content operators.
fn content_streams(pdf: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = pdf;
    while let Some(a) = rest.windows(7).position(|w| w == b"stream\n") {
        let body = &rest[a + 7..];
        let Some(b) = body.windows(10).position(|w| w == b"\nendstream") else {
            break;
        };
        if let Ok(text) = std::str::from_utf8(&body[..b]) {
            if text.contains("BT\n") || text.contains(" re\n") || text.contains(" m\n") {
                out.push(text.to_string());
            }
        }
        rest = &body[b..];
    }
    out
}

// REQ: FOLIO-REQ-119
#[test]
fn formal_pdfs_of_both_acceptance_documents_have_no_colour_operator_and_no_filled_rectangle() {
    let fonts = Fonts::tinos(&Limits::default()).unwrap();
    for d in [statement_doc(), paragraph_doc()] {
        let pdf = tool_folio_pdf::render_pdf(
            &d,
            &fonts,
            &accountant_theme(),
            &tool_folio_pdf::RenderOptions::default(),
        )
        .unwrap();
        let streams = content_streams(&pdf);
        assert!(!streams.is_empty());
        let mut ops = 0;
        for line in streams.iter().flat_map(|s| s.lines()) {
            let last = line.split_whitespace().last().unwrap_or("");
            assert!(
                !matches!(
                    last,
                    "re" | "f"
                        | "F"
                        | "f*"
                        | "B"
                        | "b"
                        | "rg"
                        | "RG"
                        | "k"
                        | "K"
                        | "sc"
                        | "SC"
                        | "scn"
                        | "SCN"
                ),
                "{line:?}"
            );
            if matches!(last, "g" | "G") {
                assert!(line == "0 g" || line == "0 G", "{line:?}");
                ops += 1;
            }
        }
        assert!(ops > 0, "the streams were read");
    }
}

// REQ: FOLIO-REQ-119
#[test]
fn a_rectangle_that_draws_nothing_leaves_no_empty_marked_content_and_its_cell_stays_tagged() {
    let fonts = Fonts::tinos(&Limits::default()).unwrap();
    let pdf = tool_folio_pdf::render_pdf(
        &statement_doc(),
        &fonts,
        &accountant_theme(),
        &tool_folio_pdf::RenderOptions::default(),
    )
    .unwrap();
    for stream in content_streams(&pdf) {
        let lines: Vec<&str> = stream.lines().collect();
        for pair in lines.windows(2) {
            assert!(
                !(pair[0].ends_with(" BMC") && pair[1] == "EMC"),
                "an artifact sequence with nothing in it"
            );
        }
        // Every artifact sequence that is opened is closed.
        let opened = lines
            .iter()
            .filter(|l| l.ends_with(" BMC") || l.ends_with(" BDC"))
            .count();
        let closed = lines.iter().filter(|l| **l == "EMC").count();
        assert_eq!(opened, closed);
    }
    // The formal statement has no grid and no shading, so every cell rectangle is empty; the tagged
    // structure still has all 8 rows of 3 cells (the header row is TH).
    let text = String::from_utf8_lossy(&pdf);
    let cells = text.matches("/S /TD").count() + text.matches("/S /TH").count();
    assert_eq!(cells, 8 * 3, "every cell keeps its structure element");
}

// REQ: FOLIO-REQ-124
#[test]
fn a_run_with_a_paragraph_role_gets_no_paragraph_settings_in_any_writer() {
    use tool_folio_ir::{Block, Body, Document, Inline, Pagination, Para, Section};
    let d = Document {
        meta: tool_folio_ir::Meta {
            title: "T".into(),
            author: "A".into(),
            date: "2026-03-04".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![Section::new(
            tool_folio_ir::PageSetup {
                width: fixtures::pts(612),
                height: fixtures::pts(792),
                margin: fixtures::pts(72),
            },
            vec![Block::Para(Para {
                role: String::new(),
                inlines: vec![
                    Inline::Text("before ".into()),
                    Inline::Run {
                        role: "legal".into(),
                        text: "run".into(),
                    },
                ],
                pagination: Pagination::default(),
                align: None,
            })],
        )]),
    };
    // Layout: the paragraph starts at the margin and the run follows the text on the same line,
    // whatever indent, leading and alignment the `legal` role names.
    let t = tree(&d);
    let items: Vec<(i64, i64, String)> = t.pages[0]
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::Text(x) => Some((i.x.raw(), i.y.raw(), x.text.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(items[0].0, 72 * PT, "no indent");
    assert_eq!(items[0].1, items[1].1, "one line");
    assert_eq!(items[1].2, "run");
    // DOCX: the character style of the run has run properties only.
    let styles = docx_part(&d, "word/styles.xml");
    let at = styles.find("w:styleId=\"TSC_legal\"").unwrap();
    let style = &styles[at..at + styles[at..].find("</w:style>").unwrap()];
    for forbidden in ["<w:ind", "<w:spacing", "<w:jc", "<w:pPr>"] {
        assert!(!style.contains(forbidden), "{forbidden}");
    }
    // HTML: the text rule of the role has no paragraph property; the paragraph rule is `p.`-scoped.
    let html = render_html(&d, &accountant_theme(), &RenderOptions::default()).unwrap();
    let text_rule = html
        .lines()
        .find(|l| l.starts_with(".r-legal{"))
        .map_or("", |l| l);
    for forbidden in [
        "margin-left",
        "text-indent",
        "margin-top",
        "margin-bottom",
        "line-height",
        "text-align",
    ] {
        assert!(!text_rule.contains(forbidden), "{forbidden}");
    }
    assert!(html
        .lines()
        .any(|l| l.starts_with("p.r-legal{") && l.contains("margin-left")));
}

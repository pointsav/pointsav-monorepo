// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The F5.10 formatting in the PDF writer: rules as artifacts, the formal theme's operators,
//! italic faces embedded one subset per face, the PDF/A rule for standard fonts.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::range_plus_one,
    clippy::items_after_statements,
    clippy::cast_lossless,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines
)]

mod common;

use common::Pdf;
use tool_folio_core::{Emu, FolioError, Limits};
use tool_folio_ir::{
    Align, Block, Body, Cell, CellValue, ColWidth, ColumnSpec, Document, Inline, Meta, PageSetup,
    Pagination, Para, Row, RowRole, Section, Table,
};
use tool_folio_layout::{Fonts, RoleStyle, Theme};
use tool_folio_pdf::{render_pdf, PdfA, RenderOptions};

fn pts(n: i64) -> Emu {
    Emu::from_points(n).unwrap()
}

fn cell(s: &str, number: bool) -> Cell {
    Cell {
        value: match (s.is_empty(), number) {
            (true, _) => CellValue::Empty,
            (false, true) => CellValue::Number(s.into()),
            (false, false) => CellValue::Text(s.into()),
        },
        span: 1,
        role: String::new(),
        align: None,
        indent: 0,
    }
}

fn spec(p: u32) -> ColumnSpec {
    ColumnSpec {
        width: ColWidth::Percent(p),
        align: None,
    }
}

fn doc(blocks: Vec<Block>) -> Document {
    Document {
        meta: Meta {
            title: "Statement".into(),
            author: "Synthetic".into(),
            date: "2026-03-04".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: pts(400),
                height: pts(600),
                margin: pts(36),
            },
            blocks,
        )]),
    }
}

fn statement() -> Block {
    let r = |role, a: &str, b: &str, c: &str| Row {
        cells: vec![cell(a, false), cell(b, false), cell(c, true)],
        can_split: true,
        role,
    };
    Block::Table(Table {
        columns: 3,
        column_specs: vec![spec(6000), spec(1500), spec(2500)],
        repeat_header_rows: 1,
        rows: vec![
            r(RowRole::Body, "Statement", "Note", "2026"),
            r(RowRole::Banner, "Assets", "", ""),
            r(RowRole::Body, "Cash", "3", "250.00"),
            r(RowRole::Subtotal, "Current assets", "", "250.00"),
            r(RowRole::Total, "Total assets", "", "250.00"),
        ],
        rules_from_col: Some(2),
    })
}

fn page_content(bytes: Vec<u8>) -> Vec<String> {
    let pdf = Pdf::parse(bytes);
    pdf.content(pdf.pages()[0])
}

// REQ: FOLIO-REQ-119
#[test]
fn the_formal_statement_draws_only_black_strokes_and_text_and_no_filled_rectangle() {
    let d = doc(vec![statement()]);
    let bytes = render_pdf(
        &d,
        &Fonts::std14(),
        &Theme::formal(),
        &RenderOptions::default(),
    )
    .unwrap();
    let content = page_content(bytes);
    for op in &content {
        let last = op.split_whitespace().last().unwrap_or("");
        assert!(
            !matches!(
                last,
                "re" | "f" | "B" | "f*" | "b" | "rg" | "RG" | "k" | "K" | "sc" | "scn"
            ),
            "operator {op:?} is a fill or a colour"
        );
        if matches!(last, "g" | "G") {
            assert_eq!(op, &format!("0 {last}"), "gray operators are pure black");
        }
    }
    // Four rules: one above the subtotal, one above the total and two below it; each is a
    // stroked segment inside an artifact.
    assert_eq!(content.iter().filter(|l| *l == "S").count(), 4);
    let moves: Vec<&String> = content.iter().filter(|l| l.ends_with(" m")).collect();
    assert_eq!(moves.len(), 4);
    // The money column starts at 36 + 328 * 75 % = 282 pt and ends at 364 pt.
    for (i, l) in content
        .iter()
        .enumerate()
        .filter(|(_, l)| l.ends_with(" m"))
    {
        assert!(l.starts_with("282 "), "{l}");
        assert!(content[i + 1].starts_with("364 ") && content[i + 1].ends_with(" l"));
        assert_eq!(content[i + 2], "S");
        assert_eq!(content[i - 1], "0.5 w");
        // The segment is wrapped in an artifact sequence.
        assert_eq!(content[i - 4], "/Artifact BMC", "{:?}", &content[i - 5..=i]);
        assert_eq!(content[i - 3], "q");
        assert_eq!(content[i + 3], "Q");
        assert_eq!(content[i + 4], "EMC");
    }
    // The rectangles of the cells are invisible (no `re`), so the cells are still artifacts.
    assert!(content.iter().filter(|l| *l == "/Artifact BMC").count() >= 4);
}

// REQ: FOLIO-REQ-119
#[test]
fn the_standard_theme_adds_black_rules_to_the_grid_it_has_always_drawn() {
    let d = doc(vec![statement()]);
    let content = page_content(
        render_pdf(
            &d,
            &Fonts::std14(),
            &Theme::standard(),
            &RenderOptions::default(),
        )
        .unwrap(),
    );
    assert_eq!(content.iter().filter(|l| l.ends_with(" re")).count(), 15);
    assert_eq!(content.iter().filter(|l| l.ends_with(" m")).count(), 4);
    // Untagged output carries the same rules without marked content.
    let plain = page_content(
        render_pdf(
            &d,
            &Fonts::std14(),
            &Theme::formal(),
            &RenderOptions {
                tagged: false,
                ..RenderOptions::default()
            },
        )
        .unwrap(),
    );
    assert_eq!(plain.iter().filter(|l| *l == "S").count(), 4);
    assert!(!plain.iter().any(|l| l.contains("BMC") || l.contains("BDC")));
}

fn italic_doc() -> (Document, Theme) {
    let mut th = Theme::standard();
    th.roles.insert(
        "see".into(),
        RoleStyle {
            italic: true,
            ..RoleStyle::default()
        },
    );
    let d = doc(vec![Block::Para(Para {
        role: String::new(),
        inlines: vec![
            Inline::Text("A plain line and ".into()),
            Inline::Run {
                role: "see".into(),
                text: "see notes".into(),
            },
        ],
        pagination: Pagination::default(),
        align: Some(Align::Justify),
    })]);
    (d, th)
}

// REQ: FOLIO-REQ-119
#[test]
fn italic_text_embeds_the_italic_face_as_its_own_subset() {
    let (d, th) = italic_doc();
    let fonts = Fonts::tinos(&Limits::default()).unwrap();
    let bytes = render_pdf(&d, &fonts, &th, &RenderOptions::default()).unwrap();
    assert_eq!(
        bytes,
        render_pdf(&d, &fonts, &th, &RenderOptions::default()).unwrap(),
        "two renders are byte-identical"
    );
    let pdf = Pdf::parse(bytes);
    let all: String = (1..pdf.objs.len())
        .map(|i| String::from_utf8_lossy(pdf.body(i)).to_string())
        .collect();
    assert_eq!(all.matches("/FontFile2").count(), 2, "regular and italic");
    assert!(all.contains("Tinos-Italic"), "the italic face is named");
    assert!(all.contains("Tinos-Regular"));
    assert!(!all.contains("Tinos-Bold"), "unused faces are not written");
    // Standard fonts: the oblique base font, nothing embedded.
    let bytes = render_pdf(&d, &Fonts::std14(), &th, &RenderOptions::default()).unwrap();
    let pdf = Pdf::parse(bytes);
    let all: String = (1..pdf.objs.len())
        .map(|i| String::from_utf8_lossy(pdf.body(i)).to_string())
        .collect();
    assert!(all.contains("/BaseFont /Helvetica-Oblique"), "{all}");
    assert!(!all.contains("/FontFile2"));
}

// REQ: FOLIO-REQ-119
#[test]
fn pdfa_refuses_standard_italic_and_accepts_embedded_italic_and_rules() {
    let (d, th) = italic_doc();
    let opts = RenderOptions {
        pdfa: Some(PdfA::A2b),
        ..RenderOptions::default()
    };
    assert_eq!(
        render_pdf(&d, &Fonts::std14(), &th, &opts).unwrap_err(),
        FolioError::Unsupported("PDF/A needs embedded fonts; supply TrueType faces")
    );
    let fonts = Fonts::tinos(&Limits::default()).unwrap();
    let bytes = render_pdf(&d, &fonts, &th, &opts).unwrap();
    assert!(String::from_utf8_lossy(&bytes).contains("GTS_PDFA1"));
    // The formal statement with rules and Tinos is a PDF/A file too (rules are gray strokes).
    let st = doc(vec![statement()]);
    let mut formal = Theme::formal();
    formal.body_family = tool_folio_layout::Family::Serif;
    let bytes = render_pdf(&st, &fonts, &formal, &opts).unwrap();
    let pdf = Pdf::parse(bytes);
    let content = pdf.content(pdf.pages()[0]);
    assert_eq!(content.iter().filter(|l| *l == "S").count(), 4);
}

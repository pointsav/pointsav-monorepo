// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Per-side margins in the DOCX writer (F5.12): `w:pgMar` for each side, header and footer distances from
//! their own edge, the text width that tables resolve against, rounding in the right margin, one margin
//! set per section.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::too_many_lines
)]

mod common;

use common::{part, well_formed};
use tool_folio_core::{Emu, Limits, EMU_PER_POINT};
use tool_folio_docx::render_docx;
use tool_folio_ir::{
    Block, Body, Cell, CellValue, ColWidth, ColumnSpec, Document, Inline, Margins, Meta, PageSetup,
    Pagination, Para, Row, RowRole, Section, Table,
};

const PT: i64 = EMU_PER_POINT;

fn pts(n: i64) -> Emu {
    Emu::from_raw(n * PT)
}

fn para() -> Block {
    Block::Para(Para {
        role: String::new(),
        inlines: vec![Inline::Text("x".into())],
        pagination: Pagination::default(),
        align: None,
    })
}

fn table() -> Block {
    let cell = |s: &str| Cell {
        value: CellValue::Text(s.into()),
        span: 1,
        role: String::new(),
        align: None,
        indent: 0,
    };
    Block::Table(Table {
        columns: 2,
        column_specs: vec![
            ColumnSpec {
                width: ColWidth::Percent(2500),
                align: None,
            },
            ColumnSpec {
                width: ColWidth::Percent(7500),
                align: None,
            },
        ],
        repeat_header_rows: 0,
        rows: vec![Row {
            cells: vec![cell("a"), cell("b")],
            can_split: true,
            role: RowRole::Body,
        }],
        rules_from_col: None,
    })
}

fn doc(sections: Vec<Section>) -> Document {
    Document {
        meta: Meta {
            title: "T".into(),
            author: "A".into(),
            date: "2026-01-01".into(),
            lang: "en".into(),
        },
        body: Body::Flow(sections),
    }
}

fn section(margin: Emu, m: Option<Margins>, blocks: Vec<Block>) -> Section {
    let mut s = Section::new(
        PageSetup {
            width: pts(612),
            height: pts(792),
            margin,
        },
        blocks,
    );
    s.margins = m;
    s
}

fn xml(d: &Document) -> String {
    let x = part(
        &render_docx(d, &Limits::default()).unwrap(),
        "word/document.xml",
    );
    assert!(well_formed(&x), "{x}");
    x
}

fn pg_mar(x: &str) -> Vec<String> {
    x.split("<w:pgMar ")
        .skip(1)
        .map(|s| s.split("/>").next().unwrap().to_string())
        .collect()
}

// REQ: FOLIO-REQ-142
#[test]
fn a_uniform_margin_is_written_as_it_always_was() {
    let x = xml(&doc(vec![section(pts(72), None, vec![para()])]));
    assert_eq!(
        pg_mar(&x),
        ["w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\""]
    );
    // An override equal to the uniform margin writes the same.
    let y = xml(&doc(vec![section(
        pts(72),
        Some(Margins::uniform(pts(72))),
        vec![para()],
    )]));
    assert_eq!(x, y);
}

// REQ: FOLIO-REQ-142
#[test]
fn each_side_has_its_own_page_margin_and_header_and_footer_sit_half_a_margin_from_their_edge() {
    let m = Margins {
        top: pts(30),
        right: pts(24),
        bottom: pts(100),
        left: pts(60),
    };
    let x = xml(&doc(vec![section(pts(72), Some(m), vec![para()])]));
    assert_eq!(
        pg_mar(&x),
        ["w:top=\"600\" w:right=\"480\" w:bottom=\"2000\" w:left=\"1200\" w:header=\"300\" w:footer=\"720\" w:gutter=\"0\""],
        "the footer distance is capped at half an inch"
    );
    // Zero margins are allowed.
    let z = Margins::uniform(Emu::ZERO);
    let x = xml(&doc(vec![section(pts(72), Some(z), vec![para()])]));
    assert_eq!(
        pg_mar(&x),
        ["w:top=\"0\" w:right=\"0\" w:bottom=\"0\" w:left=\"0\" w:header=\"0\" w:footer=\"0\" w:gutter=\"0\""]
    );
}

// REQ: FOLIO-REQ-142
#[test]
fn left_margin_text_and_right_margin_add_up_to_the_page_width_when_the_sides_do_not_round() {
    // 10.01 pt on the left and 20.03 pt on the right are not whole twips: the right margin takes the rounding.
    let m = Margins {
        top: pts(36),
        right: Emu::from_raw(20 * PT + 381),
        bottom: pts(36),
        left: Emu::from_raw(10 * PT + 127),
    };
    let x = xml(&doc(vec![section(pts(72), Some(m), vec![para()])]));
    let mar = &pg_mar(&x)[0];
    let get = |k: &str| -> i64 {
        mar.split(k)
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    let (left, right) = (get("w:left=\""), get("w:right=\""));
    let text = (pts(612).raw() - m.left.raw() - m.right.raw() + 317) / 635;
    assert_eq!(left, 200, "10.01 pt rounds to 200 twips");
    assert_eq!(left + text + right, 612 * 20, "the page width");
}

// REQ: FOLIO-REQ-142
#[test]
fn a_table_resolves_against_the_text_width_between_the_side_margins() {
    // 612 - 60 - 24 = 528 pt = 10560 twips: 25 % and 75 % are 2640 and 7920.
    let m = Margins {
        top: pts(30),
        right: pts(24),
        bottom: pts(40),
        left: pts(60),
    };
    let x = xml(&doc(vec![section(pts(72), Some(m), vec![table()])]));
    let g = &x[x.find("<w:tblGrid>").unwrap()..x.find("</w:tblGrid>").unwrap()];
    let widths: Vec<i64> = g
        .split("w:w=\"")
        .skip(1)
        .map(|p| p.split('"').next().unwrap().parse().unwrap())
        .collect();
    assert_eq!(widths, [2640, 7920]);
    assert!(x.contains("<w:tblW w:w=\"10560\" w:type=\"dxa\"/>"));
}

// REQ: FOLIO-REQ-142
#[test]
fn every_section_carries_its_own_margins() {
    let m = Margins {
        top: pts(20),
        right: pts(30),
        bottom: pts(40),
        left: pts(50),
    };
    let x = xml(&doc(vec![
        section(pts(72), Some(m), vec![para()]),
        section(pts(36), None, vec![para()]),
    ]));
    let all = pg_mar(&x);
    assert_eq!(all.len(), 2);
    assert!(all[0].starts_with("w:top=\"400\" w:right=\"600\" w:bottom=\"800\" w:left=\"1000\""));
    assert!(all[1].starts_with("w:top=\"720\" w:right=\"720\" w:bottom=\"720\" w:left=\"720\""));
}

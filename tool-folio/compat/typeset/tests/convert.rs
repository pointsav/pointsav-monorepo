// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Adapter tests (task F2.3).

#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use tool_folio_compat_typeset::convert;
use tool_folio_core::{Emu, FolioError, Limits};
use tool_folio_ir::{self as ir, validate, Block as IB, Body, Meta};
use tool_typeset::{
    Align, Block, Cell, ColWidth, Column, Doc, PageSetup, PageSize, ParaStyle, Row, Span, Table,
};

fn meta() -> Meta {
    Meta {
        title: "T".into(),
        author: "A".into(),
        date: "2026-11-22".into(),
        lang: "en".into(),
    }
}
fn col() -> Column {
    Column {
        width: ColWidth::Pct(50.0),
        align: Align::Left,
    }
}
fn doc(blocks: Vec<Block>) -> Doc {
    Doc {
        page: PageSetup::default(),
        blocks,
    }
}
fn blocks_of(c: &ir::Document) -> &Vec<IB> {
    match &c.body {
        Body::Flow(s) => &s[0].blocks,
        Body::Workbook(_) => panic!("flow expected"),
    }
}

// REQ: FOLIO-REQ-024
#[test]
fn page_geometry_is_exact_emu() {
    let c = convert(&doc(vec![]), meta()).unwrap();
    let Body::Flow(s) = &c.document.body else {
        panic!()
    };
    let p = &s[0].page;
    // Letter portrait, 612 x 792 pt.
    assert_eq!(p.width, Emu::from_points(612).unwrap());
    assert_eq!(p.height, Emu::from_points(792).unwrap());
    let mut d = doc(vec![]);
    d.page.landscape = true;
    let c = convert(&d, meta()).unwrap();
    let Body::Flow(s) = &c.document.body else {
        panic!()
    };
    assert_eq!(s[0].page.width, Emu::from_points(792).unwrap());
}

// REQ: FOLIO-REQ-024
#[test]
fn quantisation_rule_and_bad_lengths() {
    let mut d = doc(vec![]);
    d.page.margin_pt = 0.006; // rounds to one hundredth: 127 EMU
    let c = convert(&d, meta()).unwrap();
    let Body::Flow(s) = &c.document.body else {
        panic!()
    };
    assert_eq!(s[0].page.margin.raw(), 127);
    for bad in [f32::NAN, f32::INFINITY, 1.0e9] {
        let mut d = doc(vec![]);
        d.page.margin_pt = bad;
        assert!(matches!(convert(&d, meta()), Err(FolioError::Invalid(_))));
    }
}

// REQ: FOLIO-REQ-024
#[test]
fn text_blocks_convert_and_validate() {
    let d = doc(vec![
        Block::Masthead {
            entity_name: "E".into(),
            statement_title: "S".into(),
            period_label: "P".into(),
        },
        Block::Heading {
            level: 9,
            text: "H".into(),
        },
        Block::Para {
            spans: vec![Span::Text("a".into()), Span::Bold("b".into())],
            style: ParaStyle::default(),
        },
        Block::PageBreak,
        Block::Rule,
        Block::Placeholder {
            kind: "chart".into(),
            caption: "c".into(),
        },
    ]);
    let c = convert(&d, meta()).unwrap();
    validate(&c.document, &Limits::default()).unwrap();
    let b = blocks_of(&c.document);
    assert_eq!(b.len(), 8);
    assert!(matches!(&b[3], IB::Heading(h) if h.level == 6));
    assert!(matches!(&b[4], IB::Para(p) if p.inlines.len() == 2));
    assert!(c.notes.iter().any(|n| n.contains("indent")));
}

// REQ: FOLIO-REQ-024
#[test]
fn table_converts_pads_and_validates() {
    let mut t = Table::new(vec![col(), col(), col()]);
    t.header = Some(vec![Cell::text("a"), Cell::text("b"), Cell::text("c")]);
    t.repeat_header = true;
    t.rows.push(Row::data(vec![
        Cell::text("x").indent(2),
        Cell::figure("(1.00)"),
    ]));
    t.rows.push(Row::section_banner("S", 3));
    let c = convert(&doc(vec![Block::Table(t)]), meta()).unwrap();
    validate(&c.document, &Limits::default()).unwrap();
    let IB::Table(t) = &blocks_of(&c.document)[0] else {
        panic!()
    };
    assert_eq!(t.repeat_header_rows, 1);
    assert_eq!(t.rows.len(), 3);
    assert_eq!(t.rows[1].cells.len(), 3); // padded with one Empty
    assert_eq!(t.rows[1].cells[1].role, "figure");
    assert_eq!(t.rows[1].cells[0].role, "data");
    assert_eq!(t.rows[1].cells[0].indent, 2);
    assert_eq!(t.rows[2].cells[0].span, 3);
}

// REQ: FOLIO-REQ-024
#[test]
fn over_wide_row_is_malformed() {
    let mut t = Table::new(vec![col()]);
    t.rows
        .push(Row::data(vec![Cell::text("a"), Cell::text("b")]));
    assert!(matches!(
        convert(&doc(vec![Block::Table(t)]), meta()),
        Err(FolioError::Malformed(_))
    ));
}

// REQ: FOLIO-REQ-024
#[test]
fn page_sizes_all_convert() {
    for size in [PageSize::Letter, PageSize::Tabloid, PageSize::Legal] {
        let mut d = doc(vec![]);
        d.page.size = size;
        validate(&convert(&d, meta()).unwrap().document, &Limits::default()).unwrap();
    }
}

// REQ: FOLIO-REQ-125
#[test]
fn a_ruled_row_cell_that_spans_the_rule_column_is_split_at_it_and_the_document_validates() {
    let mut t = Table::new(vec![col(), col(), col(), col()]);
    t.rules_from_col = Some(2);
    // A total whose label spans columns 0-2 (across the rule column 2), and one that does not span it.
    t.rows.push(Row::total(vec![
        Cell::text("Total assets").colspan(3).indent(1),
        Cell::figure("725.00"),
    ]));
    t.rows.push(Row::subtotal(vec![
        Cell::text("Current").colspan(2),
        Cell::figure("(1.00)"),
        Cell::figure("2.00"),
    ]));
    // A data row spanning the same columns is not ruled and is left alone.
    t.rows.push(Row::data(vec![
        Cell::text("Other").colspan(3),
        Cell::figure("1.00"),
    ]));
    let c = convert(&doc(vec![Block::Table(t)]), meta()).unwrap();
    validate(&c.document, &Limits::default()).unwrap();
    let IB::Table(t) = &blocks_of(&c.document)[0] else {
        panic!()
    };
    assert_eq!(t.rules_from_col, Some(2));
    let spans = |i: usize| t.rows[i].cells.iter().map(|c| c.span).collect::<Vec<_>>();
    assert_eq!(
        spans(0),
        [2, 1, 1],
        "the label keeps columns 0-1; an empty cell covers the rule column"
    );
    assert_eq!(t.rows[0].cells[0].indent, 1);
    assert_eq!(t.rows[0].cells[0].role, "total");
    assert_eq!(t.rows[0].cells[1].value, ir::CellValue::Empty);
    assert_eq!(
        spans(1),
        [2, 1, 1],
        "a row that does not straddle is unchanged"
    );
    assert_eq!(spans(2), [3, 1], "an unruled row is unchanged");
    let notes = c.notes.iter().filter(|n| n.contains("split at it")).count();
    assert_eq!(notes, 1, "one note per table");
}

// REQ: FOLIO-REQ-148
#[test]
fn the_one_margin_of_tool_typeset_stays_the_one_margin_and_carries_no_side_override() {
    // tool-typeset has one margin for all four sides, so the adapter writes the single margin and no
    // per-side override; the text width the columns resolve against is the page less twice that margin.
    let mut d = doc(vec![]);
    d.page.margin_pt = 54.0;
    let c = convert(&d, meta()).unwrap();
    let Body::Flow(s) = &c.document.body else {
        panic!()
    };
    assert_eq!(s[0].margins, None);
    assert_eq!(s[0].page.margin, Emu::from_points(54).unwrap());
    let m = s[0].margins();
    assert!(m.is_uniform());
    assert_eq!(
        m.text_width(s[0].page.width).unwrap(),
        s[0].page
            .width
            .checked_sub(Emu::from_points(108).unwrap())
            .unwrap()
    );
    validate(&c.document, &Limits::default()).unwrap();
}

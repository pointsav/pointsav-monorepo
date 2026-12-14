// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! A date cell in a flow table reaches every flow writer as its ISO text (task F6.5).

#![allow(clippy::unwrap_used)]

use tool_folio_core::{Emu, Limits};
use tool_folio_docx::render_docx;
use tool_folio_html::{render_html, RenderOptions as HtmlOptions};
use tool_folio_ir::{
    check_target, Block, Body, Cell, CellValue, Document, Meta, PageSetup, Row, RowRole, Section,
    Table, Target,
};
use tool_folio_layout::{dump as layout_dump, layout, Fonts, Options, Theme};
use tool_folio_pdf::{render_pdf, RenderOptions};

fn doc() -> Document {
    let c = |v| Cell {
        value: v,
        span: 1,
        role: String::new(),
        align: None,
        indent: 0,
    };
    let table = Table {
        columns: 2,
        column_specs: vec![],
        repeat_header_rows: 0,
        rows: vec![Row {
            cells: vec![
                c(CellValue::Text("Due".into())),
                c(CellValue::Date("2026-01-31".into())),
            ],
            can_split: true,
            role: RowRole::Body,
        }],
        rules_from_col: None,
    };
    Document {
        meta: Meta {
            title: "T".into(),
            author: "A".into(),
            date: "2026-11-22".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: Emu::from_inches(8).unwrap(),
                height: Emu::from_inches(11).unwrap(),
                margin: Emu::from_inches(1).unwrap(),
            },
            vec![Block::Table(table)],
        )]),
    }
}

// REQ: FOLIO-REQ-152
#[test]
fn a_flow_table_date_is_its_iso_text_in_layout_pdf_docx_and_html() {
    let d = doc();
    let lim = Limits::default();
    let th = Theme::standard();
    let std = Fonts::std14();
    let tree = layout(&d, &std, &th, &Options::default()).unwrap();
    assert!(layout_dump(&tree).contains("2026-01-31"));
    assert!(!render_pdf(&d, &std, &th, &RenderOptions::default())
        .unwrap()
        .is_empty());
    let docx = render_docx(&d, &lim).unwrap();
    let z = tool_folio_codec::ZipArchive::parse(&docx, &lim).unwrap();
    let body = String::from_utf8(z.read(z.find("word/document.xml").unwrap()).unwrap()).unwrap();
    assert!(body.contains("2026-01-31"));
    let html = render_html(&d, &th, &HtmlOptions::default()).unwrap();
    assert!(html.contains("<td>2026-01-31</td>"));
    for t in [Target::Pdf, Target::Docx, Target::Html] {
        assert_eq!(check_target(&d, t).unwrap().len(), 1, "{t:?}");
    }
}

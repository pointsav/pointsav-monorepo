// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! XLSX recalculate on load and hidden sheets (REQ-192, REQ-193).

#![allow(clippy::unwrap_used)]

mod common;
use common::{part, well_formed};
use tool_folio_core::{FolioError, Limits};
use tool_folio_ir::{Body, Cell, CellValue, Document, Meta, Row, RowRole, Sheet};
use tool_folio_xlsx::{render_xlsx, render_xlsx_opts, render_xlsx_with, StyleMap, XlsxOptions};

fn sheet(name: &str, hidden: bool) -> Sheet {
    Sheet {
        name: name.into(),
        columns: 1,
        rows: vec![Row {
            cells: vec![Cell {
                value: CellValue::Text("x".into()),
                span: 1,
                role: String::new(),
                align: None,
                indent: 0,
            }],
            can_split: true,
            role: RowRole::Body,
        }],
        hidden,
        ..Sheet::default()
    }
}
fn book(sheets: Vec<Sheet>) -> Document {
    Document {
        meta: Meta {
            title: "T".into(),
            author: "A".into(),
            date: "2026-12-20".into(),
            lang: "en".into(),
        },
        body: Body::Workbook(sheets),
    }
}
fn with(doc: &Document, o: XlsxOptions) -> Vec<u8> {
    render_xlsx_opts(
        doc,
        &StyleMap::default(),
        &Limits::default(),
        tool_folio_codec::Level::Store,
        &o,
    )
    .unwrap()
}

// REQ: FOLIO-REQ-192
#[test]
fn recalc_on_load_writes_calc_pr_after_the_sheets() {
    let d = book(vec![sheet("A", false)]);
    let on = with(&d, XlsxOptions::default().with_recalc_on_load(true));
    let x = part(&on, "xl/workbook.xml");
    assert!(well_formed(&x));
    assert!(x.ends_with("</sheets><calcPr fullCalcOnLoad=\"1\"/></workbook>"));
    // Other parts are untouched.
    let off = with(&d, XlsxOptions::default());
    assert_eq!(part(&on, "xl/styles.xml"), part(&off, "xl/styles.xml"));
    assert_eq!(
        part(&on, "xl/worksheets/sheet1.xml"),
        part(&off, "xl/worksheets/sheet1.xml")
    );
}

// REQ: FOLIO-REQ-192
#[test]
fn recalc_on_load_comes_after_defined_names() {
    let mut s = sheet("A", false);
    s.names.push(tool_folio_ir::DefinedName {
        name: "N".into(),
        row: 0,
        col: 0,
        rows: 1,
        cols: 1,
    });
    let b = with(
        &book(vec![s]),
        XlsxOptions::default().with_recalc_on_load(true),
    );
    let x = part(&b, "xl/workbook.xml");
    assert!(x.contains("</definedNames><calcPr fullCalcOnLoad=\"1\"/></workbook>"));
}

// REQ: FOLIO-REQ-192
#[test]
fn the_default_writes_no_calc_pr_and_the_same_bytes_as_before() {
    let d = book(vec![sheet("A", false), sheet("B", false)]);
    let plain = render_xlsx(&d, &StyleMap::default(), &Limits::default()).unwrap();
    assert!(!part(&plain, "xl/workbook.xml").contains("calcPr"));
    assert_eq!(plain, with(&d, XlsxOptions::default()));
    assert_eq!(
        plain,
        render_xlsx_with(
            &d,
            &StyleMap::default(),
            &Limits::default(),
            tool_folio_codec::Level::Store
        )
        .unwrap()
    );
    assert!(!part(&plain, "xl/workbook.xml").contains("state="));
}

// REQ: FOLIO-REQ-193
#[test]
fn a_hidden_sheet_has_state_hidden_and_a_visible_one_has_no_state() {
    let d = book(vec![
        sheet("Shown", false),
        sheet("Lookup", true),
        sheet("Also", false),
    ]);
    let b = render_xlsx(&d, &StyleMap::default(), &Limits::default()).unwrap();
    let x = part(&b, "xl/workbook.xml");
    assert!(well_formed(&x));
    assert!(x.contains("<sheet name=\"Shown\" sheetId=\"1\" r:id=\"rId1\"/>"));
    assert!(x.contains("<sheet name=\"Lookup\" sheetId=\"2\" state=\"hidden\" r:id=\"rId2\"/>"));
    assert!(x.contains("<sheet name=\"Also\" sheetId=\"3\" r:id=\"rId3\"/>"));
    assert_eq!(x.matches("state=").count(), 1);
    // The sheet part itself is written as for a visible sheet and only the first is selected.
    assert!(part(&b, "xl/worksheets/sheet2.xml").contains("<sheetData>"));
    assert!(part(&b, "xl/worksheets/sheet1.xml").contains("tabSelected=\"1\""));
    assert!(!part(&b, "xl/worksheets/sheet2.xml").contains("tabSelected"));
}

// REQ: FOLIO-REQ-193
#[test]
fn all_hidden_and_a_hidden_first_sheet_are_refused() {
    let all = book(vec![sheet("A", true), sheet("B", true)]);
    let e = render_xlsx(&all, &StyleMap::default(), &Limits::default()).unwrap_err();
    assert_eq!(e, FolioError::Invalid("workbook has no visible sheet"));
    let first = book(vec![sheet("A", true), sheet("B", false)]);
    let e = render_xlsx(&first, &StyleMap::default(), &Limits::default()).unwrap_err();
    assert_eq!(e, FolioError::Invalid("the first sheet must not be hidden"));
}

/// Manual oracle: with `FOLIO_ORACLE_DIR` set, write a workbook with a hidden sheet and
/// recalculate on load there for openpyxl.
// REQ: FOLIO-REQ-193
#[test]
fn oracle_workbook_is_written_on_request() {
    let Some(dir) = std::env::var_os("FOLIO_ORACLE_DIR") else {
        return;
    };
    let d = book(vec![sheet("Shown", false), sheet("Lookup", true)]);
    let b = with(&d, XlsxOptions::default().with_recalc_on_load(true));
    std::fs::write(std::path::Path::new(&dir).join("hidden_recalc.xlsx"), b).unwrap();
}

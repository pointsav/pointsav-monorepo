// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Sheets ignore the F5.10 row roles and cell indents: XLSX and CSV render a workbook that uses
//! them to the bytes of the same workbook without them, and the capability matrix says so in its
//! degradation notes.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use tool_folio_core::Limits;
use tool_folio_csv::{render_csv, CsvOptions};
use tool_folio_ir::{
    check_target, Body, Cell, CellValue, Document, Meta, Row, RowRole, Sheet, Target,
};
use tool_folio_xlsx::{render_xlsx, StyleMap};

fn cell(text: &str, number: bool, indent: u8) -> Cell {
    Cell {
        value: if number {
            CellValue::Number(text.into())
        } else {
            CellValue::Text(text.into())
        },
        span: 1,
        role: String::new(),
        align: None,
        indent,
    }
}

fn book(formatted: bool) -> Document {
    let role = |r| if formatted { r } else { RowRole::Body };
    let indent = if formatted { 3 } else { 0 };
    let rows = vec![
        (RowRole::Banner, "Assets", "0"),
        (RowRole::Body, "Cash", "250.00"),
        (RowRole::Subtotal, "Current", "250.00"),
        (RowRole::Total, "Total", "250.00"),
    ];
    Document {
        meta: Meta {
            title: "T".into(),
            author: "A".into(),
            date: "2026-11-22".into(),
            lang: "en".into(),
        },
        body: Body::Workbook(vec![Sheet {
            name: "S".into(),
            columns: 2,
            rows: rows
                .into_iter()
                .map(|(r, label, amount)| Row {
                    cells: vec![cell(label, false, indent), cell(amount, true, 0)],
                    can_split: true,
                    role: role(r),
                })
                .collect(),
            ..Sheet::default()
        }]),
    }
}

// REQ: FOLIO-REQ-114
#[test]
fn sheets_ignore_row_roles_and_cell_indents_and_report_it() {
    let (with, without) = (book(true), book(false));
    let lim = Limits::default();
    assert_eq!(
        render_xlsx(&with, &StyleMap::new(), &lim).unwrap(),
        render_xlsx(&without, &StyleMap::new(), &lim).unwrap()
    );
    assert_eq!(
        render_csv(&with, 0, CsvOptions::default(), &lim).unwrap(),
        render_csv(&without, 0, CsvOptions::default(), &lim).unwrap()
    );
    for target in [Target::Xlsx, Target::Csv] {
        let notes = check_target(&with, target).unwrap();
        assert!(notes.iter().any(|n| n.contains("row roles are ignored")));
        assert!(notes.iter().any(|n| n.contains("cell indent is ignored")));
        let none = check_target(&without, target).unwrap();
        assert!(!none.iter().any(|n| n.contains("ignored")));
    }
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Synthetic workbooks for the evaluator tests (invented values only).

#![allow(dead_code, clippy::unwrap_used, clippy::indexing_slicing)]

use tool_folio_calc::{evaluate_formula, CalcError, CalcLimits, Value};
use tool_folio_ir::{Cell, CellValue, Formula, Row, Sheet};

pub(crate) fn num(s: &str) -> CellValue {
    CellValue::Number(s.into())
}

pub(crate) fn text(s: &str) -> CellValue {
    CellValue::Text(s.into())
}

pub(crate) fn cell(v: CellValue) -> Cell {
    Cell {
        value: v,
        span: 1,
        role: String::new(),
        align: None,
        indent: 0,
    }
}

pub(crate) fn sheet(name: &str, rows: Vec<Vec<CellValue>>) -> Sheet {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(1);
    Sheet {
        name: name.into(),
        columns: u32::try_from(columns).unwrap(),
        rows: rows
            .into_iter()
            .map(|r| Row {
                cells: r.into_iter().map(cell).collect(),
                can_split: true,
                role: tool_folio_ir::RowRole::Body,
            })
            .collect(),
        ..Sheet::default()
    }
}

pub(crate) fn formula(s: &mut Sheet, row: u32, col: u32, text: &str) {
    s.formulas.push(Formula {
        row,
        col,
        text: text.into(),
    });
}

/// The shared fixture: sheet "Data" and sheet "My Sheet".
pub(crate) fn book() -> Vec<Sheet> {
    let data = sheet(
        "Data",
        vec![
            vec![num("10"), text("apple"), num("5")],
            vec![num("20"), text("Apricot"), num("-3")],
            vec![num("30"), text("banana"), num("2.5")],
            vec![text("x"), CellValue::Bool(true), CellValue::Empty],
            vec![CellValue::Date("2024-03-01".into()), text(""), num("0.1")],
        ],
    );
    let mut other = sheet("My Sheet", vec![vec![num("100"), num("7")]]);
    other.names.push(tool_folio_ir::DefinedName {
        name: "Rate".into(),
        row: 0,
        col: 1,
        rows: 1,
        cols: 1,
    });
    vec![data, other]
}

/// Evaluate `formula` on sheet "Data" and show the result.
pub(crate) fn ev(sheets: &[Sheet], formula: &str) -> String {
    show(evaluate_formula(
        sheets,
        "Data",
        formula,
        &CalcLimits::default(),
    ))
}

pub(crate) fn show(r: Result<Value, CalcError>) -> String {
    match r {
        Ok(v) => v.to_string(),
        Err(e) => format!("ERR {e}"),
    }
}

/// Check a table of `(formula, expected)` pairs against the fixture.
pub(crate) fn table(rows: &[(&str, &str)]) {
    let b = book();
    for (f, want) in rows {
        assert_eq!(ev(&b, f), *want, "formula {f}");
    }
}

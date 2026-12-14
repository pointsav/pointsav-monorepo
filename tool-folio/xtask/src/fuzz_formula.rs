// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The `formula` fuzz kind: the mutant is formula text. Evaluating it over a small synthetic
//! workbook (and verifying a sheet that holds it as a formula cell) must not panic, must give the
//! same answer twice, and must stay within the work limit.

use tool_folio_calc::{evaluate_formula, verify, CalcLimits};
use tool_folio_ir::{Cell, CellValue, DefinedName, Formula, Row, RowRole, Sheet};

fn cell(v: CellValue) -> Cell {
    Cell {
        value: v,
        span: 1,
        role: String::new(),
        align: None,
        indent: 0,
    }
}

fn row(values: Vec<CellValue>) -> Row {
    Row {
        cells: values.into_iter().map(cell).collect(),
        can_split: true,
        role: RowRole::Body,
    }
}

/// Two sheets: numbers, text, a boolean, a date, a defined name and a formula cell that reads
/// the mutant's neighbours.
fn book(mutant: &str) -> Vec<Sheet> {
    let n = |s: &str| CellValue::Number(s.into());
    let t = |s: &str| CellValue::Text(s.into());
    let data = Sheet {
        name: "Data".into(),
        columns: 4,
        rows: vec![
            row(vec![n("10"), t("apple"), n("5"), n("1")]),
            row(vec![n("20.5"), t("Apricot"), n("-3"), n("2")]),
            row(vec![
                t("x"),
                CellValue::Bool(true),
                CellValue::Date("2024-03-01".into()),
                n("3"),
            ]),
        ],
        names: vec![DefinedName {
            name: "Rate".into(),
            row: 0,
            col: 2,
            rows: 1,
            cols: 1,
        }],
        formulas: vec![
            Formula {
                row: 0,
                col: 3,
                text: "A1+D2".into(),
            },
            Formula {
                row: 1,
                col: 3,
                text: mutant.into(),
            },
            Formula {
                row: 2,
                col: 3,
                text: "D1+D2".into(),
            },
        ],
        ..Sheet::default()
    };
    let other = Sheet {
        name: "My Sheet".into(),
        columns: 1,
        rows: vec![row(vec![n("100")])],
        ..Sheet::default()
    };
    vec![data, other]
}

/// Run one mutant; a panic here is the gate's failure.
pub(crate) fn exercise(data: &[u8]) {
    let text = String::from_utf8_lossy(data).into_owned();
    let limits = CalcLimits {
        max_work: 2_000_000,
        max_range_cells: 4096,
        ..CalcLimits::default()
    };
    let sheets = book(&text);
    let first = evaluate_formula(&sheets, "Data", &text, &limits);
    let second = evaluate_formula(&sheets, "Data", &text, &limits);
    assert_eq!(first, second, "evaluation is not deterministic");
    let a = verify(&sheets, &limits);
    let b = verify(&sheets, &limits);
    assert_eq!(a, b, "verification is not deterministic");
}

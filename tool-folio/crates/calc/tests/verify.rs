// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The verifier: a synthetic ledger with all 18 functions, wrong cached values, errors, cycles.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines
)]

mod common;
use common::{formula, num, sheet, text};
use tool_folio_calc::{evaluate, verify, CalcError, CalcLimits, ErrorKind, Value};
use tool_folio_ir::{CellValue, Sheet};

fn lim() -> CalcLimits {
    CalcLimits::default()
}

/// The 18-function ledger: items in A..D, one formula per function in column F.
fn ledger() -> Sheet {
    let items = [
        ("rent", "fixed", "1200.50", true),
        ("power", "var", "85.25", false),
        ("water", "var", "40", true),
        ("fees", "fixed", "19.99", false),
    ];
    let cached: [CellValue; 18] = [
        num("1345.74"),
        num("336.435"),
        num("19.99"),
        num("1200.5"),
        num("4"),
        num("28.42"),
        num("40"),
        text("high"),
        CellValue::Bool(true),
        CellValue::Bool(false),
        num("125.25"),
        num("1200.5"),
        num("2"),
        num("12"),
        num("28.41"),
        text("RENT-FIXED"),
        text("n/a"),
        CellValue::Bool(false),
    ];
    let texts = [
        "SUM(C1:C4)",
        "AVERAGE(C1:C4)",
        "MIN(C1:C4)",
        "MAX(C1:C4)",
        "COUNT(C1:C4)",
        "ROUND(C2/3,2)",
        "ABS(0-C3)",
        "IF(C1>1000,\"high\",\"low\")",
        "AND(D1,D3)",
        "OR(D2,D4)",
        "SUMIF(B1:B4,\"var\",C1:C4)",
        "SUMIFS(C1:C4,B1:B4,\"fixed\",D1:D4,TRUE)",
        "COUNTIF(B1:B4,\"fixed\")",
        "COUNTA(A1:C4)",
        "ROUNDDOWN(C2/3,2)",
        "UPPER(A1&\"-\"&B1)",
        "IFERROR(C1/0,\"n/a\")",
        "NOT(D1)",
    ];
    let mut rows = Vec::new();
    for (i, c) in cached.iter().enumerate() {
        let (a, b, v, d) = items.get(i).copied().map_or(
            (
                CellValue::Empty,
                CellValue::Empty,
                CellValue::Empty,
                CellValue::Empty,
            ),
            |(a, b, v, d)| (text(a), text(b), num(v), CellValue::Bool(d)),
        );
        rows.push(vec![a, b, v, d, CellValue::Empty, c.clone()]);
    }
    let mut s = sheet("Ledger", rows);
    for (i, t) in texts.iter().enumerate() {
        formula(&mut s, u32::try_from(i).unwrap(), 5, t);
    }
    s
}

// REQ: FOLIO-REQ-160
#[test]
fn a_workbook_using_all_eighteen_functions_verifies_clean() {
    let s = ledger();
    assert_eq!(s.formulas.len(), 18);
    let m = verify(&[s], &lim());
    assert!(m.is_empty(), "{m:#?}");
}

// REQ: FOLIO-REQ-160
#[test]
fn a_wrong_cached_value_is_flagged_with_where_what_and_both_values() {
    let mut s = ledger();
    if let Some(r) = s.rows.get_mut(1) {
        r.cells[5].value = num("336.44");
    }
    let m = verify(&[s], &lim());
    assert_eq!(m.len(), 1, "{m:#?}");
    let m = &m[0];
    assert_eq!(m.sheet, "Ledger");
    assert_eq!(m.cell, "F2");
    assert_eq!(m.formula, "AVERAGE(C1:C4)");
    assert_eq!(m.cached, num("336.44"));
    assert_eq!(m.evaluated.as_ref().unwrap().to_string(), "336.435");
    assert!(!m.inexact);
}

// REQ: FOLIO-REQ-160
#[test]
fn every_function_is_checked_a_single_wrong_cache_each() {
    for i in 0..18_usize {
        let mut s = ledger();
        let wrong = match &s.rows[i].cells[5].value {
            CellValue::Number(_) => num("-1"),
            CellValue::Text(_) => text("wrong"),
            CellValue::Bool(b) => CellValue::Bool(!*b),
            other => other.clone(),
        };
        s.rows[i].cells[5].value = wrong;
        let m = verify(&[s], &lim());
        assert_eq!(m.len(), 1, "row {i}: {m:#?}");
        assert_eq!(m[0].cell, format!("F{}", i + 1));
    }
}

// REQ: FOLIO-REQ-160
#[test]
fn a_cached_value_of_the_wrong_type_is_flagged() {
    for (cached, f) in [
        (text("3"), "1+2"),
        (num("1"), "TRUE"),
        (CellValue::Bool(true), "1"),
        (num("3"), "\"3\""),
        (text("A"), "UPPER(\"a\")&\"b\""),
        (text("a"), "UPPER(\"a\")"),
    ] {
        let mut s = sheet("S", vec![vec![cached.clone()]]);
        formula(&mut s, 0, 0, f);
        assert_eq!(verify(&[s], &lim()).len(), 1, "{cached:?} vs {f}");
    }
}

// REQ: FOLIO-REQ-160
#[test]
fn error_values_are_cached_as_their_text_code() {
    let mut s = sheet("S", vec![vec![text("#DIV/0!"), num("0"), text("#N/A")]]);
    formula(&mut s, 0, 0, "1/0");
    formula(&mut s, 0, 1, "1/0");
    formula(&mut s, 0, 2, "1/0");
    let m = verify(&[s], &lim());
    let cells: Vec<&str> = m.iter().map(|x| x.cell.as_str()).collect();
    assert_eq!(cells, ["B1", "C1"]);
    assert_eq!(m[0].evaluated, Ok(Value::Error(ErrorKind::DivZero)));
}

// REQ: FOLIO-REQ-160
#[test]
fn only_the_first_wrong_formula_of_a_dependency_chain_is_reported() {
    let mut s = sheet(
        "S",
        vec![
            vec![num("5")],
            vec![num("10")],
            vec![num("21")],
            vec![num("2")],
        ],
    );
    formula(&mut s, 1, 0, "A1*2");
    formula(&mut s, 2, 0, "A2+1");
    formula(&mut s, 3, 0, "A3+A1");
    let m = verify(&[s], &lim());
    // A2 = 10 and A3 = 11 are right; A3 is cached 21: wrong; A4 is 11+5 = 16, cached 2: wrong.
    let cells: Vec<&str> = m.iter().map(|x| x.cell.as_str()).collect();
    assert_eq!(cells, ["A3", "A4"]);
    assert_eq!(m[1].evaluated.as_ref().unwrap().to_string(), "16");
}

// REQ: FOLIO-REQ-160
#[test]
fn cross_sheet_references_and_formula_order_do_not_matter() {
    let mut a = sheet("Totals", vec![vec![num("0")]]);
    let b = {
        let mut b = sheet(
            "Detail Lines",
            vec![vec![num("1.5"), num("2.5")], vec![num("4"), num("0")]],
        );
        formula(&mut b, 1, 1, "SUM(A1:B1)+A2");
        b
    };
    formula(&mut a, 0, 0, "'Detail Lines'!B2*2");
    let mut book = vec![a, b];
    book[1].rows[1].cells[1].value = num("8");
    // Totals!A1 is 16 (not the cached 0) and Detail Lines!B2 is right.
    let m = verify(&book, &lim());
    assert_eq!(m.len(), 1, "{m:#?}");
    assert_eq!((m[0].sheet.as_str(), m[0].cell.as_str()), ("Totals", "A1"));
    assert_eq!(m[0].evaluated.as_ref().unwrap().to_string(), "16");
}

// REQ: FOLIO-REQ-160
#[test]
fn a_formula_without_a_cell_or_with_a_duplicate_cannot_be_confirmed() {
    let mut s = sheet("S", vec![vec![num("1")]]);
    formula(&mut s, 5, 5, "1");
    formula(&mut s, 0, 0, "1");
    formula(&mut s, 0, 0, "2");
    let m = verify(&[s], &lim());
    assert_eq!(m.len(), 2, "{m:#?}");
    assert_eq!(m[0].evaluated, Err(CalcError::NoCell));
    assert_eq!(m[1].formula, "2");
    assert!(m[1].evaluated.is_err());
}

// REQ: FOLIO-REQ-160
#[test]
fn evaluate_returns_one_cell_formula_or_plain() {
    let s = ledger();
    let book = [s];
    let v = evaluate(&book, "ledger", "F2", &lim()).unwrap();
    assert_eq!(v.to_string(), "336.435");
    assert_eq!(
        evaluate(&book, "Ledger", "$C$1", &lim())
            .unwrap()
            .to_string(),
        "1200.5"
    );
    assert_eq!(
        evaluate(&book, "Ledger", "Z50", &lim()).unwrap(),
        Value::Empty
    );
    assert_eq!(
        evaluate(&book, "Nope", "A1", &lim()),
        Err(CalcError::NoCell)
    );
    assert_eq!(
        evaluate(&book, "Ledger", "A0", &lim()),
        Err(CalcError::NoCell)
    );
}

// REQ: FOLIO-REQ-160
#[test]
fn verify_is_deterministic() {
    let mut s = ledger();
    s.rows[3].cells[5].value = num("0");
    s.rows[9].cells[5].value = CellValue::Bool(true);
    let a = verify(&[s.clone()], &lim());
    let b = verify(&[s], &lim());
    assert_eq!(a, b);
    assert_eq!(a.len(), 2);
}

// REQ: FOLIO-REQ-160
#[test]
fn a_date_cache_is_compared_as_its_serial() {
    let mut s = sheet("S", vec![vec![CellValue::Date("2024-03-01".into())]]);
    formula(&mut s, 0, 0, "45352");
    assert!(verify(&[s.clone()], &lim()).is_empty());
    s.formulas[0].text = "45353".into();
    assert_eq!(verify(&[s.clone()], &lim()).len(), 1);
    s.formulas[0].text = "DATEVALUE".into();
    assert_eq!(verify(&[s], &lim()).len(), 1);
}

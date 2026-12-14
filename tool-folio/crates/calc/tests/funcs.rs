// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The 18 whitelisted functions: dispatch coverage, aggregates, logic, rounding, criteria.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines
)]

mod common;
use common::{book, ev, num, sheet, table, text};
use std::collections::BTreeSet;
use tool_folio_calc::implemented_functions;
use tool_folio_ir::{CellValue, FORMULA_FUNCTIONS};

// REQ: FOLIO-REQ-156
#[test]
fn every_whitelisted_function_has_an_evaluator_and_no_other() {
    let have: BTreeSet<&str> = implemented_functions().into_iter().collect();
    let want: BTreeSet<&str> = FORMULA_FUNCTIONS.iter().copied().collect();
    assert_eq!(
        have, want,
        "evaluator arms and the validator whitelist differ"
    );
    assert_eq!(implemented_functions().len(), FORMULA_FUNCTIONS.len());
}

// REQ: FOLIO-REQ-156
#[test]
fn every_whitelisted_function_evaluates_without_name_error() {
    let b = book();
    for name in FORMULA_FUNCTIONS {
        let call = match name {
            "SUMIFS" => "SUMIFS(A1:A3,C1:C3,\">0\")".to_string(),
            "SUMIF" | "COUNTIF" => format!("{name}(A1:A3,\">0\")"),
            "ROUND" | "ROUNDDOWN" | "IFERROR" => format!("{name}(1.55,1)"),
            "IF" => "IF(TRUE,1,2)".to_string(),
            _ => format!("{name}(A1:A3)"),
        };
        for f in [call.clone(), call.to_lowercase()] {
            let r = ev(&b, &f);
            assert!(
                !r.contains("#NAME?") && !r.starts_with("ERR"),
                "{f} gave {r}"
            );
        }
    }
}

// REQ: FOLIO-REQ-156
#[test]
fn aggregates_follow_excel_on_references_and_literals() {
    table(&[
        ("SUM(A1:A4)", "60"),
        ("SUM(A1:A3,5)", "65"),
        ("SUM(\"3\",TRUE)", "4"),
        ("SUM(\"x\")", "#VALUE!"),
        ("SUM(A4)", "0"),
        ("SUM(B4)", "0"),
        ("SUM(C1:C5)", "4.6"),
        ("SUM(1,,2)", "3"),
        ("AVERAGE(A1:A3)", "20"),
        ("AVERAGE(C1:C3)", "1.5"),
        ("AVERAGE(C1:C5)", "1.15"),
        ("AVERAGE(A4)", "#DIV/0!"),
        ("ROUND(AVERAGE(1,2,4),4)", "2.3333"),
        ("MIN(C1:C5)", "-3"),
        ("MAX(C1:C5)", "5"),
        ("MIN(A4)", "0"),
        ("MAX(-5,-2)", "-2"),
        ("MIN(\"5\",A1)", "5"),
        ("COUNT(A1:A5)", "4"),
        ("COUNT(B1:B5)", "0"),
        ("COUNT(1,\"2\",\"x\",TRUE)", "3"),
        ("COUNT(1/0)", "0"),
        ("COUNTA(A1:A5)", "5"),
        ("COUNTA(B1:B5)", "5"),
        ("COUNTA(C1:C5)", "4"),
        ("COUNTA(C4)", "0"),
        ("COUNTA(1/0)", "1"),
        ("SUM(1/0)", "#DIV/0!"),
    ]);
}

// REQ: FOLIO-REQ-156
#[test]
fn logic_functions() {
    table(&[
        ("AND(TRUE,1)", "TRUE"),
        ("AND(TRUE,0)", "FALSE"),
        ("OR(FALSE,0)", "FALSE"),
        ("OR(0,2)", "TRUE"),
        ("AND(A1:A3)", "TRUE"),
        ("AND(A4)", "#VALUE!"),
        ("AND(\"x\")", "#VALUE!"),
        ("AND(\"true\")", "TRUE"),
        ("AND(B1:B4)", "TRUE"),
        ("OR(1/0,TRUE)", "#DIV/0!"),
        ("AND(FALSE,1/0)", "#DIV/0!"),
        ("NOT(TRUE)", "FALSE"),
        ("NOT(0)", "TRUE"),
        ("NOT(\"false\")", "TRUE"),
        ("NOT(\"x\")", "#VALUE!"),
        ("NOT(C4)", "TRUE"),
        ("IF(1,\"y\",\"n\")", "\"y\""),
        ("IF(0,\"y\")", "FALSE"),
        ("IF(1,,5)", "0"),
        ("IF(\"TRUE\",1,2)", "1"),
        ("IF(\"x\",1,2)", "#VALUE!"),
        ("IF(A1>5,\"big\",\"small\")", "\"big\""),
        ("IF(C4,1,2)", "2"),
        ("IF(TRUE,1,1/0)", "1"),
        ("IFERROR(1/0,\"bad\")", "\"bad\""),
        ("IFERROR(5,1/0)", "5"),
        ("IFERROR(\"a\"+1,0)", "0"),
        ("IFERROR(A1,0)", "10"),
        ("IFERROR(Nope,1)", "1"),
        ("IFERROR(1/0,1/0)", "#DIV/0!"),
    ]);
}

// REQ: FOLIO-REQ-158
#[test]
fn rounding_is_half_away_from_zero_on_exact_decimals() {
    table(&[
        ("ROUND(2.5,0)", "3"),
        ("ROUND(-2.5,0)", "-3"),
        ("ROUND(0.5,0)", "1"),
        ("ROUND(-0.5,0)", "-1"),
        ("ROUND(2.45,1)", "2.5"),
        ("ROUND(-2.45,1)", "-2.5"),
        ("ROUND(2.449,1)", "2.4"),
        ("ROUND(1.005,2)", "1.01"),
        ("ROUND(1234.5678,-2)", "1200"),
        ("ROUND(1250,-2)", "1300"),
        ("ROUND(-1250,-2)", "-1300"),
        ("ROUND(1249.99,-2)", "1200"),
        ("ROUND(5,1.9)", "5"),
        ("ROUND(2.567,1.9)", "2.6"),
        ("ROUND(123.456,40)", "123.456"),
        ("ROUND(123.456,-400)", "0"),
        ("ROUND(\"2.5\",0)", "3"),
        ("ROUNDDOWN(2.9,0)", "2"),
        ("ROUNDDOWN(-2.9,0)", "-2"),
        ("ROUNDDOWN(1234.5678,2)", "1234.56"),
        ("ROUNDDOWN(-1.999,2)", "-1.99"),
        ("ROUNDDOWN(1999,-3)", "1000"),
        ("ROUNDDOWN(-1999,-3)", "-1000"),
        ("ROUNDDOWN(0.9999999999999999999,0)", "0"),
        ("ROUND(1/3,2)", "0.33"),
        ("ROUND(2/3,2)", "0.67"),
        ("ROUND(\"x\",0)", "#VALUE!"),
        ("ABS(-3.5)", "3.5"),
        ("ABS(\"-2\")", "2"),
        ("ABS(C2)", "3"),
        ("ABS(A4)", "#VALUE!"),
    ]);
}

// REQ: FOLIO-REQ-156
#[test]
fn upper_converts_text_and_numbers() {
    table(&[
        ("UPPER(\"abc\")", "\"ABC\""),
        ("UPPER(B1)", "\"APPLE\""),
        ("UPPER(1.5)", "\"1.5\""),
        ("UPPER(TRUE)", "\"TRUE\""),
        ("UPPER(\"\u{e9}t\u{e9}\")", "\"\u{c9}T\u{c9}\""),
        ("UPPER(1/0)", "#DIV/0!"),
    ]);
}

// REQ: FOLIO-REQ-157
#[test]
fn sumif_sumifs_countif_operators() {
    table(&[
        ("SUMIF(A1:A3,\">15\")", "50"),
        ("SUMIF(A1:A3,\"<=20\")", "30"),
        ("SUMIF(A1:A3,\">=20\")", "50"),
        ("SUMIF(A1:A3,\"<20\")", "10"),
        ("SUMIF(A1:A3,\"<>20\")", "40"),
        ("SUMIF(A1:A3,20)", "20"),
        ("SUMIF(A1:A3,\"=20\")", "20"),
        ("SUMIF(B1:B3,\"a*\",A1:A3)", "30"),
        ("SUMIF(B1:B3,\"a????\",A1:A3)", "10"),
        ("SUMIF(B1:B3,\"*an*\",A1:A3)", "30"),
        ("SUMIF(B1:B3,\"<>apple\",A1:A3)", "50"),
        ("SUMIF(B1:B3,\"apple\")", "0"),
        ("SUMIF(C1:C5,\">0\")", "7.6"),
        ("SUMIF(B1:B3,\"b*\",C1:C3)", "2.5"),
        ("SUMIF(A1:A2,\">0\",C1:C5)", "2"),
        ("SUMIFS(A1:A3,B1:B3,\"a*\",C1:C3,\">0\")", "10"),
        ("SUMIFS(A1:A3,B1:B3,\"a*\")", "30"),
        ("SUMIFS(A1:A3,C1:C3,\">=2.5\",C1:C3,\"<=5\")", "40"),
        ("SUMIFS(A1:A3,B1:B2,\"a*\")", "#VALUE!"),
        ("SUMIFS(C1:C5,A1:A5,\"\")", "0"),
        ("SUMIFS(A1:A3,B1:B3,\"<>\",C1:C3,\"<>\")", "60"),
        ("COUNTIF(A1:A3,\">15\")", "2"),
        ("COUNTIF(B1:B3,\"A*\")", "2"),
        ("COUNTIF(B1:B5,\"\")", "1"),
        ("COUNTIF(C1:C5,\"\")", "1"),
        ("COUNTIF(C1:C5,\"=\")", "1"),
        ("COUNTIF(C1:C5,\"<>\")", "4"),
        ("COUNTIF(C1:C5,\"<>0.1\")", "4"),
        ("COUNTIF(B1:B5,TRUE)", "1"),
        ("COUNTIF(B1:B5,\"true\")", "1"),
        ("COUNTIF(A1:A5,\"x\")", "1"),
        ("COUNTIF(A:A,\"\")", "1048571"),
        ("COUNTIF(A1:A3,10)", "1"),
        ("COUNTIF(A1:A3,\"10\")", "1"),
        ("COUNTIF(B1:B3,\"APPLE\")", "1"),
        ("COUNTIF(A1:A3,B1)", "0"),
        ("COUNTIF(A1:A3,1/0)", "#DIV/0!"),
        ("COUNTIF(1,1)", "#VALUE!"),
    ]);
}

// REQ: FOLIO-REQ-157
#[test]
fn wildcards_escapes_and_text_numbers() {
    let mut rows: Vec<Vec<CellValue>> = ["a*b", "ab", "axxb", "a?b", "axb", "~x", "5"]
        .iter()
        .map(|t| vec![text(t)])
        .collect();
    rows.push(vec![num("5")]);
    let b = vec![sheet("Data", rows)];
    let cases = [
        ("a*b", 5),
        ("a~*b", 1),
        ("a?b", 3),
        ("a~?b", 1),
        ("~~x", 1),
        ("a??b", 1),
        ("*", 7),
        ("<>*x*", 5),
        ("5", 2),
        (">4", 1),
        ("=5", 2),
        ("<>5", 6),
        ("A*B", 5),
        ("?", 1),
        ("???????", 0),
    ];
    for (crit, want) in cases {
        let f = format!("COUNTIF(A1:A8,\"{crit}\")");
        assert_eq!(ev(&b, &f), want.to_string(), "{f}");
    }
}

// REQ: FOLIO-REQ-157
#[test]
fn text_ordering_criteria_are_case_insensitive() {
    let rows = ["apple", "Banana", "cherry"]
        .iter()
        .map(|t| vec![text(t)])
        .collect();
    let b = vec![sheet("Data", rows)];
    for (crit, want) in [
        (">b", 2),
        ("<=banana", 2),
        ("<B", 1),
        (">=APPLE", 3),
        ("<>BANANA", 2),
    ] {
        let f = format!("COUNTIF(A1:A3,\"{crit}\")");
        assert_eq!(ev(&b, &f), want.to_string(), "{f}");
    }
}

// REQ: FOLIO-REQ-156
#[test]
fn formula_cells_are_evaluated_not_trusted() {
    let mut s = sheet("Data", vec![vec![num("1"), num("999"), num("0")]]);
    common::formula(&mut s, 0, 1, "A1+1");
    let b = vec![s];
    assert_eq!(ev(&b, "SUM(A1:B1)"), "3");
    assert_eq!(ev(&b, "B1*2"), "4");
    assert_eq!(ev(&b, "COUNTIF(A1:C1,2)"), "1");
}

// REQ: FOLIO-REQ-156
#[test]
fn iferror_catches_excel_errors_but_never_a_hard_error() {
    let b = book();
    // `2^0.5` is unsupported (a hard error): IFERROR must not turn it into the fallback.
    assert!(ev(&b, "IFERROR(2^0.5,1)").starts_with("ERR unsupported"));
    assert!(ev(&b, "IFERROR(1/0,2^0.5)").starts_with("ERR unsupported"));
    assert_eq!(ev(&b, "IFERROR(1/0,1)"), "1");
}

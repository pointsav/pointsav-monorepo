// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Operators, references, coercion and error values.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines
)]

mod common;
use common::{book, ev, table};

// REQ: FOLIO-REQ-155
#[test]
fn arithmetic_is_exact_decimal() {
    table(&[
        ("0.1+0.2", "0.3"),
        ("1-0.9", "0.1"),
        ("0.1*3", "0.3"),
        ("1.5*1.5", "2.25"),
        ("7/2", "3.5"),
        ("2^10", "1024"),
        ("2^-2", "0.25"),
        ("10%", "0.1"),
        ("50%+1", "1.5"),
        ("1E3+1", "1001"),
        ("1.5E-1", "0.15"),
        ("123456789012345.678*1000", "123456789012345678"),
    ]);
}

// REQ: FOLIO-REQ-155
#[test]
fn precedence_and_associativity_follow_excel() {
    table(&[
        ("1+2*3", "7"),
        ("(1+2)*3", "9"),
        ("-2^2", "4"),
        ("2^3^2", "64"),
        ("2*3^2", "18"),
        ("10-4-3", "3"),
        ("100/10/5", "2"),
        ("1+2&\"x\"", "\"3x\""),
        ("1+1=2", "TRUE"),
        ("\"a\"&\"b\"=\"ab\"", "TRUE"),
        ("--3", "3"),
        ("+3", "3"),
        ("-(2+3)", "-5"),
        ("-50%", "-0.5"),
    ]);
}

// REQ: FOLIO-REQ-155
#[test]
fn strings_booleans_and_concatenation() {
    table(&[
        ("\"a\"\"b\"", "\"a\"b\""),
        ("\"\"&\"\"", "\"\""),
        ("TRUE", "TRUE"),
        ("true&\"x\"", "\"TRUEx\""),
        ("1&2", "\"12\""),
        ("1.50&\"\"", "\"1.5\""),
        ("TRUE+1", "2"),
        ("\"3\"+1", "4"),
        (" \"3\" *2", "6"),
    ]);
}

// REQ: FOLIO-REQ-155
#[test]
fn error_values_propagate_left_to_right() {
    table(&[
        ("1/0", "#DIV/0!"),
        ("1/0+\"a\"+1", "#DIV/0!"),
        ("\"a\"+1", "#VALUE!"),
        ("\"a\"+1/0", "#VALUE!"),
        ("1+Nope", "#NAME?"),
        ("Foo(1)", "#NAME?"),
        ("Missing!A1", "#REF!"),
        ("-(1/0)", "#DIV/0!"),
        ("(1/0)%", "#DIV/0!"),
        ("0^0", "#NUM!"),
        ("0^-1", "#DIV/0!"),
        ("(1/0)&\"x\"", "#DIV/0!"),
        ("IF(1/0,1,2)", "#DIV/0!"),
        ("A1:A2+1", "#VALUE!"),
        ("Nope=1/0", "#NAME?"),
        ("1/0=Nope", "#DIV/0!"),
        ("Nope<1/0", "#NAME?"),
        ("1/0>=Nope", "#DIV/0!"),
        ("1=1/0", "#DIV/0!"),
        ("1/0<>1", "#DIV/0!"),
    ]);
}

// REQ: FOLIO-REQ-155
#[test]
fn comparison_orders_types_and_ignores_case() {
    table(&[
        ("\"a\"=\"A\"", "TRUE"),
        ("\"a\"<\"B\"", "TRUE"),
        ("\"a\">1", "TRUE"),
        ("1<\"a\"", "TRUE"),
        ("TRUE>\"z\"", "TRUE"),
        ("TRUE>100", "TRUE"),
        ("1=TRUE", "FALSE"),
        ("1<>2", "TRUE"),
        ("2>=2", "TRUE"),
        ("2<=1", "FALSE"),
        ("C4=0", "TRUE"),
        ("C4=\"\"", "TRUE"),
        ("B5=\"\"", "TRUE"),
        ("\"b\">\"A\"", "TRUE"),
    ]);
}

// REQ: FOLIO-REQ-155
#[test]
fn references_ranges_sheets_and_names() {
    table(&[
        ("A1", "10"),
        ("$A$1+A2", "30"),
        ("C3", "2.5"),
        ("B1", "\"apple\""),
        ("B4", "TRUE"),
        ("C4", "0"),
        ("A5", "45352"),
        ("Z99", "0"),
        ("SUM(A1:A3)", "60"),
        ("SUM(A3:A1)", "60"),
        ("SUM(C1:A3)", "64.5"),
        ("SUM(A3:C1)", "64.5"),
        ("SUM(C3:A1)", "64.5"),
        ("SUM(C:A)", "45416.6"),
        ("SUM(A:A)", "45412"),
        ("SUM(1:2)", "32"),
        ("SUM(A1:C3)", "64.5"),
        ("'My Sheet'!A1", "100"),
        ("'my sheet'!A1+1", "101"),
        ("SUM('My Sheet'!A1:B1)", "107"),
        ("Rate*2", "14"),
        ("rate+1", "8"),
        ("SUM(Rate,1)", "8"),
        ("A1+'My Sheet'!B1", "17"),
    ]);
}

// REQ: FOLIO-REQ-155
#[test]
fn quoted_sheet_names_with_apostrophes_and_spaces() {
    let mut b = book();
    b.push(common::sheet("O'Neil Co", vec![vec![common::num("42")]]));
    assert_eq!(ev(&b, "'O''Neil Co'!A1"), "42");
    assert_eq!(ev(&b, "'O''Neil Co'!A1:A1+1"), "43");
    assert_eq!(ev(&b, "'Nope Co'!A1"), "#REF!");
}

// REQ: FOLIO-REQ-155
#[test]
fn syntax_errors_are_errors_not_panics() {
    let b = book();
    for f in [
        "",
        "1+",
        "(1",
        "1)",
        "SUM(",
        "SUM(1,",
        "1 2",
        "\"abc",
        "A1:",
        "1:",
        "'x",
        "#REF!",
        "3D!A1:B1:C1",
        "SUM()",
        "IF(1)",
        "ROUND(1)",
        "NOT(1,2)",
        "*1",
        "1..2",
        "A1:B2:C3",
        "1:A",
    ] {
        let r = ev(&b, f);
        assert!(r.starts_with("ERR"), "{f:?} gave {r}");
    }
}

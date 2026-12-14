// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The decimal type through the evaluator: range, overflow, precision flag, tolerance.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines
)]

mod common;
use common::{book, ev, formula, num, sheet, show, table, text};
use tool_folio_calc::{evaluate_formula, verify, CalcLimits, Comparison, Value};
use tool_folio_ir::CellValue;

#[allow(clippy::panic)]
fn number(f: &str) -> tool_folio_calc::Num {
    match evaluate_formula(&book(), "Data", f, &CalcLimits::default()) {
        Ok(Value::Number(n)) => n,
        other => panic!("{f}: {other:?}"),
    }
}

// REQ: FOLIO-REQ-159
#[test]
fn an_unrepresentable_result_is_an_error_never_a_wrapped_value() {
    for f in [
        "170141183460469231731687303715884105727+1",
        "99999999999999999999*99999999999999999999",
        "2^200",
        "10^40",
        "(10^19)^3",
        "170141183460469231731687303715884105728",
        "1E39",
        "-170141183460469231731687303715884105727-2",
        "ROUND(1E38*3,-37)",
        "1E999999999999",
    ] {
        let r = ev(&book(), f);
        assert!(r.starts_with("ERR overflow"), "{f} gave {r}");
    }
    assert_eq!(
        ev(&book(), "99999999999999999999999999999999999999+1"),
        "100000000000000000000000000000000000000"
    );
    assert_eq!(
        ev(&book(), "170141183460469231731687303715884105727"),
        "170141183460469231731687303715884105727"
    );
}

// REQ: FOLIO-REQ-159
#[test]
fn digits_dropped_are_flagged_and_exact_results_are_not() {
    for exact in [
        "0.1+0.2",
        "0.5*0.5",
        "1/4",
        "7/2",
        "1000000*0.000001",
        "2^-3",
        "1E-5*1E-5",
    ] {
        assert!(!number(exact).inexact(), "{exact}");
    }
    for lossy in [
        "1/3",
        "2/3",
        "1/7",
        "1E-30/3",
        "0.123456789012345678901234567890*0.123456789012345678901234567890",
    ] {
        assert!(number(lossy).inexact(), "{lossy}");
    }
    // The flag survives later arithmetic and rounding to a coarse result keeps it.
    assert!(number("1/3+1").inexact());
    assert!(number("ROUND(1/3,2)").inexact());
    assert_eq!(
        show(Ok(Value::Number(number("1/3")))),
        "0.333333333333333333333333333333"
    );
    assert_eq!(ev(&book(), "ROUND(1/3,10)"), "0.3333333333");
}

// REQ: FOLIO-REQ-159
#[test]
fn tiny_values_underflow_to_a_flagged_zero_not_an_error() {
    let n = number("1E-100");
    assert!(n.inexact());
    assert_eq!(ev(&book(), "1E-100"), "0");
    assert_eq!(ev(&book(), "1E-30"), "0.000000000000000000000000000001");
}

// REQ: FOLIO-REQ-159
#[test]
fn number_text_has_fifteen_digits_and_refuses_scientific_form() {
    table(&[
        ("1/3&\"\"", "\"0.333333333333333\""),
        ("123456.789&\"\"", "\"123456.789\""),
        ("0.0001&\"\"", "\"0.0001\""),
        ("100000000000000&\"\"", "\"100000000000000\""),
        ("-0.5&\"\"", "\"-0.5\""),
    ]);
    for f in ["1E15&\"\"", "123456789012345678&\"\"", "0.00001&\"\""] {
        let r = ev(&book(), f);
        assert!(r.starts_with("ERR unsupported"), "{f} gave {r}");
    }
}

// REQ: FOLIO-REQ-159
#[test]
fn non_integer_exponents_are_unsupported_not_approximated() {
    let r = ev(&book(), "2^0.5");
    assert!(r.starts_with("ERR unsupported"), "{r}");
}

// REQ: FOLIO-REQ-159
#[test]
fn dates_are_excel_serials_in_arithmetic() {
    table(&[("A5", "45352"), ("A5+1", "45353"), ("A5-45351", "1")]);
}

fn one(cached: CellValue, f: &str) -> Vec<tool_folio_calc::Mismatch> {
    let mut s = sheet("S", vec![vec![cached]]);
    formula(&mut s, 0, 0, f);
    verify(&[s], &CalcLimits::default())
}

// REQ: FOLIO-REQ-159
#[test]
fn exact_results_compare_at_tolerance_zero() {
    assert!(one(num("0.3"), "0.1+0.2").is_empty());
    assert!(one(num("0.30"), "0.1+0.2").is_empty());
    assert!(one(num("0.3000"), "0.1+0.2").is_empty());
    for wrong in ["0.29999999999999", "0.31", "0.3000001", "0.30001"] {
        let m = one(num(wrong), "0.1+0.2");
        assert_eq!(m.len(), 1, "{wrong}");
        assert!(!m[0].inexact);
        assert_eq!(m[0].comparison, Comparison::Exact, "{wrong}");
    }
    let m = one(num("300000000000000004"), "300000000000000000");
    assert_eq!(m.len(), 1, "integers compare exactly");
    assert_eq!(m[0].comparison, Comparison::Exact);
}

// REQ: FOLIO-REQ-159
#[test]
fn inexact_results_compare_at_fifteen_significant_digits() {
    for cached in [
        "0.333333333333333",
        "0.3333333333333333",
        "0.33333333333333333333",
    ] {
        assert!(one(num(cached), "1/3").is_empty(), "{cached}");
    }
    for cached in ["0.33333333333333", "0.333333333333334", "0.3333"] {
        let m = one(num(cached), "1/3");
        assert_eq!(m.len(), 1, "{cached}");
        assert!(m[0].inexact);
    }
    assert!(one(num("2.333333333333333"), "7/3").is_empty());
    assert!(one(num("666666666.666667"), "2000000000/3").is_empty());
    assert_eq!(one(num("666666666.66667"), "2000000000/3").len(), 1);
}

// REQ: FOLIO-REQ-159
#[test]
fn a_cached_number_that_is_not_a_decimal_is_flagged() {
    let m = one(CellValue::Number("1,5".into()), "1+0.5");
    assert_eq!(m.len(), 1);
    assert_eq!(
        m[0].evaluated.as_ref().map(ToString::to_string),
        Ok("1.5".to_string())
    );
    assert_eq!(one(text("1.5"), "1+0.5").len(), 1);
}

// REQ: FOLIO-REQ-159
#[test]
fn a_cache_written_as_a_17_digit_double_is_compared_at_fifteen_digits() {
    for (cached, f) in [
        ("0.30000000000000004", "0.1+0.2"),
        ("3.3000000000000003", "1.1*3"),
        ("3.3000000000000003", "SUM(1.1,2.2)"),
        ("0.3000000000000001", "0.1+0.2"),
        ("-3.3000000000000003", "-1.1*3"),
    ] {
        assert!(one(num(cached), f).is_empty(), "{cached} for {f}");
    }
    // A wrong long cache is still flagged, and the mismatch names the rule that was used.
    let m = one(num("0.30000100000000004"), "0.1+0.2");
    assert_eq!(m.len(), 1);
    assert_eq!(m[0].comparison, Comparison::FifteenDigits);
    assert!(!m[0].inexact);
    let m = one(num("0.333"), "1/3");
    assert_eq!(m[0].comparison, Comparison::FifteenDigits);
    assert!(m[0].inexact);
    assert_eq!(one(num("0.31"), "0.1+0.2")[0].comparison, Comparison::Exact);
}

// REQ: FOLIO-REQ-159
#[test]
fn division_of_large_mantissas_is_correct_or_flagged() {
    let b = book();
    let big = "100000000000000000000000000000000000000";
    assert_eq!(
        ev(
            &b,
            &format!("ROUND({big}/120000000000000000000000000000000000000,6)")
        ),
        "0.833333"
    );
    assert_eq!(
        ev(
            &b,
            &format!("ROUND({big}/150000000000000000000000000000000000000,6)")
        ),
        "0.666667"
    );
    assert_eq!(
        ev(
            &b,
            &format!("ROUND(120000000000000000000000000000000000000/{big},6)")
        ),
        "1.2"
    );
    let n =
        number("99999999999999999999999999999999999999/100000000000000000000000000000000000000");
    assert!(n.inexact(), "thinned operands must be flagged");
    assert_eq!(ev(&b, "ROUND(99999999999999999999999999999999999999/100000000000000000000000000000000000000,6)"), "1");
    assert_eq!(
        ev(&b, "ROUND(-100000000000000000000000000000000000000/120000000000000000000000000000000000000,6)"),
        "-0.833333"
    );
    // Cross-check against the same ratio on small operands.
    let scale = "1000000000000000000000000000000";
    for a in [1_u64, 7, 13, 99, 12_345, 170_141] {
        for d in [3_u64, 7, 11, 128, 1_000_003, 99_991] {
            let wide = format!("ROUND(({a}*{scale})/({d}*{scale}),12)");
            let small = format!("ROUND({a}/{d},12)");
            assert_eq!(ev(&b, &wide), ev(&b, &small), "{a}/{d}");
        }
    }
}

// REQ: FOLIO-REQ-159
#[test]
fn numeric_text_coercion_trims_spaces_only_and_reads_plain_decimals() {
    table(&[
        ("\" 5 \"+1", "6"),
        ("\"\t5\"+1", "#VALUE!"),
        ("\"\u{a0}5\"+1", "#VALUE!"),
        ("\"5%\"+1", "#VALUE!"),
        ("\"1,000\"+1", "#VALUE!"),
        ("\"abc\"+1", "#VALUE!"),
        ("\"-2.5\"*2", "-5"),
        ("\"1E2\"+0", "100"),
        ("\"\"+1", "#VALUE!"),
    ]);
}

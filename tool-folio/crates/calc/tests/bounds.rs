// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Hostile and large inputs: cycles, depth, nodes, ranges, work, long chains.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines
)]

mod common;
use common::{book, ev, formula, num, sheet, text};
use std::time::{Duration, Instant};
use tool_folio_calc::{evaluate_formula, verify, CalcError, CalcLimits, Value};
use tool_folio_ir::Sheet;

fn quick(f: &str, limits: &CalcLimits) -> Result<Value, CalcError> {
    evaluate_formula(&book(), "Data", f, limits)
}

fn is_limit(r: &Result<Value, CalcError>) -> bool {
    matches!(r, Err(CalcError::Limit(_)))
}

// REQ: FOLIO-REQ-161
#[test]
fn circular_references_are_errors_for_every_cell_on_or_behind_the_cycle() {
    let mut s = sheet(
        "S",
        vec![vec![num("0"), num("0"), num("0"), num("0"), num("1")]],
    );
    formula(&mut s, 0, 0, "B1+1");
    formula(&mut s, 0, 1, "A1+1");
    formula(&mut s, 0, 2, "A1+10");
    formula(&mut s, 0, 3, "D1");
    formula(&mut s, 0, 4, "SUM(A1:E1)");
    let m = verify(&[s], &CalcLimits::default());
    assert_eq!(m.len(), 5, "{m:#?}");
    for x in &m {
        assert!(matches!(x.evaluated, Err(CalcError::Circular(_))), "{x:?}");
    }
    assert!(matches!(&m[3].evaluated, Err(CalcError::Circular(c)) if c == "S!D1"));
}

// REQ: FOLIO-REQ-161
#[test]
fn a_cycle_inside_an_untaken_branch_is_still_reported_conservatively() {
    let mut s = sheet("S", vec![vec![num("1"), num("1")]]);
    formula(&mut s, 0, 0, "IF(TRUE,1,B1)");
    formula(&mut s, 0, 1, "A1");
    let m = verify(&[s], &CalcLimits::default());
    assert_eq!(m.len(), 2);
}

fn chain(n: u32, wrong_at_end: bool) -> Sheet {
    let mut rows = vec![vec![num("1")]];
    for i in 1..n {
        rows.push(vec![num(&(i + 1).to_string())]);
    }
    let mut s = sheet("S", rows);
    for i in 1..n {
        formula(&mut s, i, 0, &format!("A{i}+1"));
    }
    if wrong_at_end {
        s.rows[(n - 1) as usize].cells[0].value = num("-1");
    }
    s
}

// REQ: FOLIO-REQ-161
#[test]
fn a_chain_of_one_hundred_thousand_cells_needs_no_deep_recursion() {
    let start = Instant::now();
    let s = chain(100_000, false);
    assert!(verify(&[s], &CalcLimits::default()).is_empty());
    let s = chain(100_000, true);
    let m = verify(&[s], &CalcLimits::default());
    assert_eq!(m.len(), 1);
    assert_eq!(m[0].cell, "A100000");
    assert!(
        start.elapsed() < Duration::from_mins(1),
        "{:?}",
        start.elapsed()
    );
}

// REQ: FOLIO-REQ-161
#[test]
fn a_reversed_chain_is_as_cheap_as_a_forward_one() {
    let n = 50_000_u32;
    let mut rows = Vec::new();
    for i in 0..n {
        rows.push(vec![num(&(n - i).to_string())]);
    }
    let mut s = sheet("S", rows);
    for i in 0..n - 1 {
        formula(&mut s, i, 0, &format!("A{}+1", i + 2));
    }
    assert!(verify(&[s], &CalcLimits::default()).is_empty());
}

// REQ: FOLIO-REQ-161
#[test]
fn huge_ranges_are_refused_quickly() {
    let start = Instant::now();
    let l = CalcLimits::default();
    for f in [
        "SUM(A1:XFD1048576)",
        "SUM(A:XFD)",
        "COUNTIF(A1:XFD1048576,\"\")",
        "SUMIF(A1:XFD1048576,\">0\")",
        "SUM(1:1048576)",
        "AVERAGE(Data!A1:XFD1048576)",
    ] {
        assert!(is_limit(&quick(f, &l)), "{f}");
    }
    // A whole column is within the area limit and answers from the cells that exist.
    assert_eq!(ev(&book(), "SUM(A:A)"), "45412");
    assert!(start.elapsed() < Duration::from_secs(5));
}

// REQ: FOLIO-REQ-161
#[test]
fn range_cell_and_work_limits_apply() {
    let tight = CalcLimits {
        max_range_cells: 3,
        ..CalcLimits::default()
    };
    assert!(is_limit(&quick("SUM(A1:C5)", &tight)));
    let small = CalcLimits {
        max_work: 20,
        ..CalcLimits::default()
    };
    assert!(is_limit(&quick("SUM(A1:C5)", &small)));
    let area = CalcLimits {
        max_range_area: 4,
        ..CalcLimits::default()
    };
    assert!(is_limit(&quick("SUM(A1:C5)", &area)));
    assert_eq!(quick("SUM(A1:B2)", &area).unwrap().to_string(), "30");
}

// REQ: FOLIO-REQ-161
#[test]
fn deep_nesting_and_long_formulas_stop_with_an_error() {
    let l = CalcLimits::default();
    let parens = format!("{}1{}", "(".repeat(300), ")".repeat(300));
    assert!(is_limit(&quick(&parens, &l)));
    let calls = format!("{}1{}", "SUM(".repeat(200), ")".repeat(200));
    assert!(is_limit(&quick(&calls, &l)));
    let right = format!("{}1{}", "1+(".repeat(300), ")".repeat(300));
    assert!(is_limit(&quick(&right, &l)));
    assert_eq!(
        quick(&format!("{}1{}", "SUM(".repeat(50), ")".repeat(50)), &l)
            .unwrap()
            .to_string(),
        "1"
    );
    let big = CalcLimits {
        max_formula_bytes: 2_000_000,
        max_nodes: 2_000_000,
        ..CalcLimits::default()
    };
    let minus = format!("{}1", "-".repeat(500_000));
    assert!(is_limit(&quick(&minus, &big)));
    let pct = format!("1{}", "%".repeat(500_000));
    assert!(is_limit(&quick(&pct, &big)));
    let long = "1+".repeat(10_000);
    assert!(is_limit(&quick(&format!("{long}1"), &l)));
    let nodes = CalcLimits {
        max_nodes: 10,
        ..CalcLimits::default()
    };
    assert!(is_limit(&quick("1+2+3+4+5+6+7+8", &nodes)));
}

// REQ: FOLIO-REQ-161
#[test]
fn a_long_left_chain_is_evaluated_by_a_loop() {
    let terms = 4_000;
    let f = vec!["1"; terms].join("+");
    assert_eq!(
        quick(&f, &CalcLimits::default()).unwrap().to_string(),
        terms.to_string()
    );
    let f = vec!["\"a\""; 2_000].join("&");
    assert_eq!(
        quick(&f, &CalcLimits::default()).unwrap().to_string().len(),
        2_002
    );
}

// REQ: FOLIO-REQ-161
#[test]
fn text_growth_through_cells_stops_at_the_cell_text_limit() {
    // Ten characters doubled on every row: 10 * 2^12 passes 32 767 units, so from row 12 on the
    // result is #VALUE!. Twenty rows keep a run without the cap small and quick to fail.
    let mut rows = vec![vec![text("0123456789")]];
    rows.extend((0..20).map(|_| vec![text("x")]));
    let mut s = sheet("S", rows);
    for i in 1..21_u32 {
        formula(&mut s, i, 0, &format!("A{i}&A{i}"));
    }
    let m = verify(&[s], &CalcLimits::default());
    assert_eq!(m.len(), 20);
    assert!(matches!(&m[4].evaluated, Ok(Value::Text(t)) if t.len() == 320));
    assert!(matches!(&m[10].evaluated, Ok(Value::Text(t)) if t.len() == 20_480));
    for later in &m[11..] {
        assert_eq!(
            later.evaluated,
            Ok(Value::Error(tool_folio_calc::ErrorKind::Value))
        );
    }
}

// REQ: FOLIO-REQ-161
#[test]
fn long_texts_are_charged_by_length() {
    // 300 text cells of 32 000 characters, 300 formulas that each read all of them: the work
    // charged for the text alone passes the default limit, so the run ends with `Limit(work)`.
    let long = "x".repeat(32_000);
    let n = 300_u32;
    let rows: Vec<_> = (0..n).map(|_| vec![text(&long), num("0")]).collect();
    let mut s = sheet("S", rows);
    for i in 0..n {
        formula(&mut s, i, 1, "COUNTIF(A1:A300,5)");
    }
    let m = verify(&[s], &CalcLimits::default());
    assert!(m
        .iter()
        .any(|x| matches!(x.evaluated, Err(CalcError::Limit("work")))));
    // One read of such a text costs 501 units; a budget below that stops a single reference.
    let s = sheet("S", vec![vec![text(&long)]]);
    let tight = CalcLimits {
        max_work: 40,
        ..CalcLimits::default()
    };
    assert!(is_limit(&evaluate_formula(
        std::slice::from_ref(&s),
        "S",
        "A1&\"\"",
        &tight
    )));
    let ok = CalcLimits {
        max_work: 10_000,
        ..CalcLimits::default()
    };
    assert!(evaluate_formula(std::slice::from_ref(&s), "S", "A1&\"\"", &ok).is_ok());
    // A comparison reads the text without building a new one: the read itself is charged.
    assert!(is_limit(&evaluate_formula(
        std::slice::from_ref(&s),
        "S",
        "A1=\"\"",
        &tight
    )));
    assert!(evaluate_formula(&[s], "S", "A1=\"\"", &ok).is_ok());
}

// REQ: FOLIO-REQ-161
#[test]
fn a_huge_max_depth_is_clamped_to_the_hard_ceiling() {
    // The ceiling is 512 levels; a debug build needs a large stack to parse that many.
    let run = || {
        let l = CalcLimits {
            max_depth: u32::MAX,
            max_formula_bytes: 100_000,
            ..CalcLimits::default()
        };
        let parens = format!("{}1{}", "(".repeat(600), ")".repeat(600));
        assert!(is_limit(&quick(&parens, &l)));
        let ifs = format!("{}1{}", "IF(TRUE,".repeat(600), ",0)".repeat(600));
        assert!(is_limit(&quick(&ifs, &l)));
        let ok = format!("{}1{}", "(".repeat(400), ")".repeat(400));
        assert_eq!(quick(&ok, &l).unwrap().to_string(), "1");
    };
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(run)
        .unwrap()
        .join()
        .unwrap();
}

// REQ: FOLIO-REQ-161
#[test]
fn pathological_wildcards_cost_work_not_time() {
    let long = "a".repeat(2_000);
    let s = sheet("S", vec![vec![text(&long)]]);
    let pat = format!("{}b", "*a".repeat(120));
    let l = CalcLimits {
        max_work: 1_000_000,
        ..CalcLimits::default()
    };
    let r = evaluate_formula(&[s], "S", &format!("COUNTIF(A1:A1,\"{pat}\")"), &l);
    assert!(is_limit(&r) || r.is_ok());
}

// REQ: FOLIO-REQ-161
#[test]
fn many_range_formulas_hit_the_work_limit_not_the_clock() {
    let n = 3_000_u32;
    let rows: Vec<_> = (0..n)
        .map(|i| vec![num(&i.to_string()), num("0")])
        .collect();
    let mut s = sheet("S", rows);
    for i in 0..n {
        formula(&mut s, i, 1, "SUM(A1:A3000)");
    }
    let l = CalcLimits {
        max_work: 2_000_000,
        ..CalcLimits::default()
    };
    let start = Instant::now();
    let m = verify(&[s], &l);
    assert!(m
        .iter()
        .any(|x| matches!(x.evaluated, Err(CalcError::Limit("work")))));
    assert!(start.elapsed() < Duration::from_secs(20));
}

// REQ: FOLIO-REQ-161
#[test]
fn text_that_is_not_a_formula_never_panics() {
    let l = CalcLimits::default();
    for f in [
        "\u{0}",
        "é",
        "SUM(A1:B)",
        "A1:B",
        "$",
        "$$A1",
        "A1:$",
        "'",
        "''",
        "'a'",
        "'a'!",
        "!A1",
        "A1!B1",
        "1E",
        "1E+",
        "E1",
        ".",
        "..1",
        "1.",
        "1.e1",
        "%",
        "%%",
        "(%)",
        "A0",
        "A1048577",
        "XFE1",
        "ZZZZ1",
        "1:0",
        "0:1",
        "1048577:1",
        "SUM(,)",
        "IF(,,)",
        "IF(1,,)",
        "COUNTIF(,)",
        "SUMIFS(,,)",
        "ROUND(,)",
        "AND(,)",
        "UPPER()",
        "SUM(A1,)",
        "TRUE()",
        "A1(1)",
        "SUM(A1)(1)",
        "1 1",
        "\"a\"\"",
        "\"\"\"",
        "Rate!A1",
        "Data!Rate",
    ] {
        let _ = quick(f, &l);
    }
}

// REQ: FOLIO-REQ-161
#[test]
fn evaluation_is_charged_per_node_after_parsing() {
    let f = vec!["1"; 4_000].join("+");
    // Parsing charges the text and the nodes (about 16 000 units); evaluating the same nodes
    // again must push a run with a little more than that over the limit.
    let just_parse = CalcLimits {
        max_work: 16_100,
        ..CalcLimits::default()
    };
    assert!(is_limit(&quick(&f, &just_parse)));
    // Parsing and the operator loop cost about 20 000; the per-node charge of the 4 000
    // leaves is what takes a run past 22 000 (it needs 24 021).
    let mid = CalcLimits {
        max_work: 22_000,
        ..CalcLimits::default()
    };
    assert!(is_limit(&quick(&f, &mid)));
    let room = CalcLimits {
        max_work: 100_000,
        ..CalcLimits::default()
    };
    assert_eq!(quick(&f, &room).unwrap().to_string(), "4000");
}

// REQ: FOLIO-REQ-161
#[test]
fn every_cell_of_a_range_read_is_charged_not_only_every_row() {
    // One row of 2 000 numbers, summed from the row below. Reading the range touches each cell
    // in the dependency scan and again in the evaluation, so the smallest work limit that lets
    // the run finish must exceed the cells read (twice) plus the grid index (once).
    let cells: Vec<_> = (0..2_000).map(|i| num(&i.to_string())).collect();
    let mut s = sheet("S", vec![cells, vec![num("0")]]);
    formula(&mut s, 1, 0, "SUM(A1:BXX1)");
    let finishes = |max_work: u64| {
        let l = CalcLimits {
            max_work,
            ..CalcLimits::default()
        };
        evaluate_formula(std::slice::from_ref(&s), "S", "SUM(A1:BXX1)", &l).is_ok()
    };
    let (mut lo, mut hi) = (0_u64, 1_000_000_u64);
    while lo + 1 < hi {
        let mid = lo.midpoint(hi);
        if finishes(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    assert!(hi >= 7_000, "smallest sufficient work limit was {hi}");
}

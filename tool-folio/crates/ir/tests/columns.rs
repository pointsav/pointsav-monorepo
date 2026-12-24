// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Column widths and cell alignment of a table: the model, validation, the one resolution rule
//! (`column_edges`), `cell_align`, the canonical dump and the capability matrix (task F5.9).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_wrap,
    clippy::too_many_lines
)]

use tool_folio_core::{Emu, FolioError, Limits};
use tool_folio_ir::{
    cell_align, column_edges, dump, features, support, validate, Align, Block, Body, Cell,
    CellValue, ColWidth, ColumnSpec, Document, Feature, Meta, PageSetup, Row, Section, Support,
    Table, Target, MIN_COLUMN_EMU,
};

fn pt(n: i64) -> Emu {
    Emu::from_points(n).unwrap()
}

fn spec(width: ColWidth, align: Option<Align>) -> ColumnSpec {
    ColumnSpec { width, align }
}

fn cell(v: CellValue, span: u32) -> Cell {
    Cell {
        value: v,
        span,
        role: String::new(),
        align: None,
        indent: 0,
    }
}

fn text(s: &str) -> Cell {
    cell(CellValue::Text(s.into()), 1)
}

fn table(specs: Vec<ColumnSpec>) -> Table {
    let n = u32::try_from(specs.len()).unwrap();
    Table {
        columns: n,
        column_specs: specs,
        repeat_header_rows: 0,
        rows: vec![Row {
            cells: (0..n).map(|_| text("x")).collect(),
            can_split: true,
            role: tool_folio_ir::RowRole::Body,
        }],
        rules_from_col: None,
    }
}

fn doc(t: Table) -> Document {
    Document {
        meta: Meta {
            title: "T".into(),
            author: "A".into(),
            date: "2026-11-21".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![Section::new(
            // 300 pt wide with 30 pt margins: a 240 pt content width.
            PageSetup {
                width: pt(300),
                height: pt(400),
                margin: pt(30),
            },
            vec![Block::Table(t)],
        )]),
    }
}

fn edges(t: &Table, total: i64) -> Result<Vec<i64>, FolioError> {
    column_edges(t, Emu::from_raw(total)).map(|v| v.iter().map(|e| e.raw()).collect())
}

use ColWidth::{Auto, Fixed, Percent};

// REQ: FOLIO-REQ-093
#[test]
fn an_empty_spec_list_means_equal_columns_and_resolves_to_nothing() {
    let t = Table {
        column_specs: vec![],
        ..table(vec![spec(Auto, None); 3])
    };
    assert_eq!(edges(&t, 1000), Ok(vec![]));
    assert!(validate(&doc(t), &Limits::default()).is_ok());
}

// REQ: FOLIO-REQ-093
#[test]
fn percent_fixed_and_auto_widths_resolve_with_one_rule() {
    let a = None;
    // Percentages of the whole width, to the hundredth of a percent: 10/45/15/15/15 of 1000.
    let t = table(
        [1000, 4500, 1500, 1500, 1500]
            .map(|p| spec(Percent(p), a))
            .to_vec(),
    );
    assert_eq!(edges(&t, 1000), Ok(vec![0, 100, 550, 700, 850, 1000]));
    // Rounded down, the last column takes the remainder when the percentages sum to 100.
    let t = table([3333, 3333, 3334].map(|p| spec(Percent(p), a)).to_vec());
    assert_eq!(edges(&t, 1000), Ok(vec![0, 333, 666, 1000]));
    let t = table([3333, 3333, 3333].map(|p| spec(Percent(p), a)).to_vec());
    assert_eq!(
        edges(&t, 1000),
        Ok(vec![0, 333, 666, 999]),
        "99.99 % leaves the right edge short, not stretched"
    );
    // Fixed widths are as given; with nothing automatic the table is narrower than the width.
    let t = table(vec![
        spec(Fixed(Emu::from_raw(100)), a),
        spec(Fixed(Emu::from_raw(250)), a),
    ]);
    assert_eq!(edges(&t, 1000), Ok(vec![0, 100, 350]));
    // Auto columns share what is left equally; the last one takes the remainder.
    let t = table(vec![
        spec(Fixed(Emu::from_raw(100)), a),
        spec(Auto, a),
        spec(Percent(2500), a),
        spec(Auto, a),
        spec(Auto, a),
    ]);
    // 1000 - 100 - 250 = 650 over three: 216, 216, 218.
    assert_eq!(edges(&t, 1000), Ok(vec![0, 100, 316, 566, 782, 1000]));
    // All auto is an equal split with the remainder in the last column.
    let t = table(vec![spec(Auto, a); 3]);
    assert_eq!(edges(&t, 1000), Ok(vec![0, 333, 666, 1000]));
    // Percent plus fixed that sum to less than the width leave the rest to the auto column.
    let t = table(vec![
        spec(Percent(5000), a),
        spec(Fixed(Emu::from_raw(200)), a),
        spec(Auto, a),
    ]);
    assert_eq!(edges(&t, 1000), Ok(vec![0, 500, 700, 1000]));
}

// REQ: FOLIO-REQ-093
#[test]
fn widths_that_cannot_be_resolved_are_invalid() {
    let a = None;
    let bad = |t: Table| matches!(edges(&t, 1000), Err(FolioError::Invalid(_)));
    // Percentages over 100 %, zero percent, zero or negative fixed, fixed wider than the width.
    assert!(bad(table(vec![
        spec(Percent(6000), a),
        spec(Percent(4001), a)
    ])));
    assert!(bad(table(vec![spec(Percent(0), a), spec(Auto, a)])));
    assert!(bad(table(vec![spec(Fixed(Emu::ZERO), a), spec(Auto, a)])));
    assert!(bad(table(vec![
        spec(Fixed(Emu::from_raw(-5)), a),
        spec(Auto, a)
    ])));
    assert!(bad(table(vec![
        spec(Fixed(Emu::from_raw(1001)), a),
        spec(Auto, a)
    ])));
    // Together wider than the width, or leaving nothing for the auto column.
    assert!(bad(table(vec![
        spec(Percent(7000), a),
        spec(Fixed(Emu::from_raw(400)), a)
    ])));
    assert!(bad(table(vec![
        spec(Fixed(Emu::from_raw(600)), a),
        spec(Fixed(Emu::from_raw(401)), a)
    ])));
    assert!(bad(table(vec![spec(Percent(10_000), a), spec(Auto, a)])));
    assert!(bad(table(vec![
        spec(Fixed(Emu::from_raw(1000)), a),
        spec(Auto, a)
    ])));
    // Auto columns that would get less than one EMU each.
    assert!(bad(table(vec![
        spec(Fixed(Emu::from_raw(999)), a),
        spec(Auto, a),
        spec(Auto, a)
    ])));
    // The same widths just fit.
    assert!(!bad(table(vec![spec(Percent(9999), a), spec(Auto, a)])));
    // Spec count must equal the column count.
    let mut t = table(vec![spec(Auto, a); 3]);
    t.columns = 2;
    assert!(bad(t));
    assert!(matches!(
        column_edges(&table(vec![spec(Auto, a)]), Emu::ZERO),
        Err(FolioError::Invalid(_))
    ));
}

// REQ: FOLIO-REQ-093
#[test]
fn validation_resolves_the_widths_against_the_section_content_width() {
    let l = Limits::default();
    let ok = table(vec![
        spec(Percent(2500), Some(Align::Left)),
        spec(Fixed(pt(240) /* the whole content width */), None),
    ]);
    assert!(
        validate(&doc(ok), &l).is_err(),
        "25 % and then a column as wide as the content do not fit"
    );
    let fits = table(vec![spec(Percent(2500), None), spec(Fixed(pt(180)), None)]);
    assert!(
        validate(&doc(fits), &l).is_ok(),
        "60 pt and 180 pt fill 240 pt"
    );
    let over = table(vec![spec(Percent(2500), None), spec(Fixed(pt(181)), None)]);
    assert_eq!(
        validate(&doc(over), &l).unwrap_err(),
        FolioError::Invalid("column widths are wider than the content width")
    );
    let wide = table(vec![spec(Fixed(pt(241)), None), spec(Auto, None)]);
    assert!(matches!(
        validate(&doc(wide), &l),
        Err(FolioError::Invalid(_))
    ));
    let mut count = table(vec![spec(Auto, None); 3]);
    count.columns = 4;
    count.rows[0].cells.push(text("x"));
    assert_eq!(
        validate(&doc(count), &l).unwrap_err(),
        FolioError::Invalid("column specs must be empty or one per column")
    );
    // Header and footer tables resolve against the same width.
    let mut d = doc(table(vec![spec(Auto, None)]));
    if let Body::Flow(s) = &mut d.body {
        s[0].header = vec![Block::Table(table(vec![spec(Fixed(pt(500)), None)]))];
    }
    assert!(validate(&d, &l).is_err());
}

// REQ: FOLIO-REQ-093
#[test]
fn a_cell_is_aligned_by_itself_then_its_column_then_its_content() {
    let t = table(vec![
        spec(Auto, None),
        spec(Auto, Some(Align::Right)),
        spec(Auto, Some(Align::Center)),
    ]);
    let n = cell(CellValue::Number("5".into()), 1);
    let own = Cell {
        align: Some(Align::Left),
        ..n.clone()
    };
    assert_eq!(cell_align(&t, 0, &text("a")), Align::Left);
    assert_eq!(
        cell_align(&t, 0, &n),
        Align::Right,
        "a number follows its content"
    );
    assert_eq!(cell_align(&t, 1, &text("a")), Align::Right, "the column's");
    assert_eq!(cell_align(&t, 2, &text("a")), Align::Center);
    assert_eq!(
        cell_align(&t, 1, &own),
        Align::Left,
        "the cell's own beats the column"
    );
    assert_eq!(
        cell_align(&t, 2, &n),
        Align::Center,
        "the column beats the content"
    );
    assert_eq!(
        cell_align(&t, 9, &text("a")),
        Align::Left,
        "no column: the content"
    );
    // Without specs: numbers right, everything else left.
    let plain = Table {
        column_specs: vec![],
        ..table(vec![spec(Auto, None)])
    };
    assert_eq!(cell_align(&plain, 0, &n), Align::Right);
    assert_eq!(cell_align(&plain, 0, &text("a")), Align::Left);
}

// REQ: FOLIO-REQ-093
#[test]
fn the_dump_shows_specs_and_cell_alignment_and_is_unchanged_without_them() {
    let plain = doc(Table {
        column_specs: vec![],
        ..table(vec![spec(Auto, None)])
    });
    let mut with = plain.clone();
    let mut t = table(vec![
        spec(Percent(2500), Some(Align::Left)),
        spec(Fixed(pt(100)), Some(Align::Right)),
        spec(Auto, None),
    ]);
    t.rows[0].cells[1].align = Some(Align::Center);
    with.body = Body::Flow(vec![Section::new(
        PageSetup {
            width: pt(300),
            height: pt(400),
            margin: pt(30),
        },
        vec![Block::Table(t)],
    )]);
    let d = dump(&with);
    assert!(
        d.contains("      column 0 width=percent 2500 align=left\n"),
        "{d}"
    );
    assert!(
        d.contains("      column 1 width=fixed 1270000 align=right\n"),
        "{d}"
    );
    assert!(
        d.contains("      column 2 width=auto align=content\n"),
        "{d}"
    );
    assert!(
        d.contains("text \"x\" span=1 role=\"\" align=center"),
        "{d}"
    );
    assert_eq!(d, dump(&with.clone()), "deterministic");
    // A table without specs and without cell alignment dumps exactly as before this feature.
    let p = dump(&plain);
    assert!(!p.contains("column ") && !p.contains("align="), "{p}");
    assert!(p.contains("    table columns=1 repeat_header_rows=0\n      row split=true | text \"x\" span=1 role=\"\"\n"), "{p}");
}

// REQ: FOLIO-REQ-093
#[test]
fn the_capability_matrix_lists_column_layout_for_tables_that_use_it() {
    let none = Table {
        columns: 1,
        column_specs: vec![],
        repeat_header_rows: 0,
        rows: vec![Row {
            cells: vec![text("x")],
            can_split: true,
            role: tool_folio_ir::RowRole::Body,
        }],
        rules_from_col: None,
    };
    assert!(!features(&doc(none.clone())).contains(&Feature::ColumnLayout));
    let with_specs = table(vec![spec(Auto, None)]);
    assert!(features(&doc(with_specs)).contains(&Feature::ColumnLayout));
    let mut cell_only = none;
    cell_only.rows[0].cells[0].align = Some(Align::Right);
    assert!(features(&doc(cell_only)).contains(&Feature::ColumnLayout));
    assert_eq!(support(Feature::ColumnLayout, Target::Pdf), Support::Native);
    assert_eq!(
        support(Feature::ColumnLayout, Target::Docx),
        Support::Native
    );
    assert_eq!(
        support(Feature::ColumnLayout, Target::Html),
        Support::Native
    );
    for t in [Target::Xlsx, Target::Csv] {
        assert!(matches!(
            support(Feature::ColumnLayout, t),
            Support::Degraded(_)
        ));
    }
}

// REQ: FOLIO-REQ-093
#[test]
fn validate_refuses_a_column_under_3_pt_whatever_the_theme() {
    let l = Limits::default();
    assert_eq!(MIN_COLUMN_EMU, 38_100, "3 pt");
    let refused = FolioError::Invalid("table column is narrower than 3 pt");
    let pct_refused = || {
        FolioError::Invalid(
            "column width given as ColWidth::Percent is under the 3 pt minimum; Percent is in hundredths of a percent, so 2500 = 25 % (ColWidth::percent takes whole percent)",
        )
    };
    // The reviewer's two cases: 100 EMU beside an automatic column, and an automatic column left
    // with 0.01 % (0.024 pt) of the width.
    let a = None;
    let tiny_fixed = table(vec![spec(Fixed(Emu::from_raw(100)), a), spec(Auto, a)]);
    assert_eq!(validate(&doc(tiny_fixed), &l).unwrap_err(), refused);
    let tiny_auto = table(vec![spec(Percent(9999), a), spec(Auto, a)]);
    assert_eq!(validate(&doc(tiny_auto), &l).unwrap_err(), refused);
    // Exactly 3 pt passes; one EMU less does not. The same holds for percentages and for a
    // column that is only narrow because its neighbours are wide.
    let edge = table(vec![spec(Fixed(Emu::from_raw(38_100)), a), spec(Auto, a)]);
    assert!(validate(&doc(edge), &l).is_ok());
    let under = table(vec![spec(Fixed(Emu::from_raw(38_099)), a), spec(Auto, a)]);
    assert_eq!(validate(&doc(under), &l).unwrap_err(), refused);
    // 240 pt content: 1.25 % is exactly 3 pt, 1.24 % is under.
    let pct = |p| table(vec![spec(Percent(p), a), spec(Auto, a)]);
    assert!(validate(&doc(pct(125)), &l).is_ok());
    assert_eq!(validate(&doc(pct(124)), &l).unwrap_err(), pct_refused());
    let squeezed = table(vec![
        spec(Fixed(pt(120)), a),
        spec(Fixed(pt(118)), a),
        spec(Auto, a),
    ]);
    assert_eq!(validate(&doc(squeezed), &l).unwrap_err(), refused);
    // A table without specs has no such rule here (layout's own width rule applies).
    let plain = Table {
        column_specs: vec![],
        ..table(vec![spec(Auto, a); 3])
    };
    assert!(validate(&doc(plain), &l).is_ok());
}

// REQ: FOLIO-REQ-093
#[test]
fn a_cell_alignment_in_a_sheet_is_reported_by_the_capability_matrix() {
    use tool_folio_ir::{check_target, Sheet};
    let sheet = |align| Sheet {
        name: "S".into(),
        columns: 1,
        rows: vec![Row {
            cells: vec![Cell { align, ..text("x") }],
            can_split: true,
            role: tool_folio_ir::RowRole::Body,
        }],
        ..Sheet::default()
    };
    let book = |s| Document {
        meta: doc(table(vec![spec(Auto, None)])).meta,
        body: Body::Workbook(vec![s]),
    };
    let plain = book(sheet(None));
    assert!(!features(&plain).contains(&Feature::ColumnLayout));
    let aligned = book(sheet(Some(Align::Right)));
    assert!(features(&aligned).contains(&Feature::ColumnLayout));
    // Ignored in XLSX and CSV: a note, not an error, and it still validates.
    assert!(validate(&aligned, &Limits::default()).is_ok());
    for target in [Target::Xlsx, Target::Csv] {
        let notes = check_target(&aligned, target).unwrap();
        assert!(
            notes.iter().any(|n| n.contains("alignment")),
            "{target:?}: {notes:?}"
        );
        assert!(check_target(&plain, target)
            .unwrap()
            .iter()
            .all(|n| !n.contains("alignment")));
    }
}

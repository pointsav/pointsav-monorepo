// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The formatting model of F5.10: row roles, rule columns, cell indent, spacer blocks and
//! paragraph alignment (validation, dump, capability matrix).

#![allow(
    clippy::arithmetic_side_effects,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::many_single_char_names,
    clippy::similar_names
)]

use tool_folio_core::{Emu, FolioError, Limits, EMU_PER_POINT};
use tool_folio_ir::{
    check_target, dump, features, support, validate, Align, Block, Body, Cell, CellValue, ColWidth,
    ColumnSpec, Document, Feature, Meta, PageSetup, Pagination, Para, Row, RowRole, Section, Sheet,
    Support, Table, Target, MAX_CELL_INDENT, MAX_SPACER_POINTS,
};

fn pts(n: i64) -> Emu {
    Emu::from_points(n).unwrap()
}

fn doc(blocks: Vec<Block>) -> Document {
    Document {
        meta: Meta {
            title: "T".into(),
            author: "A".into(),
            date: "2026-11-21".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: pts(500),
                height: pts(700),
                margin: pts(36),
            },
            blocks,
        )]),
    }
}

fn cell(text: &str, span: u32) -> Cell {
    Cell {
        value: CellValue::Text(text.into()),
        span,
        role: String::new(),
        align: None,
        indent: 0,
    }
}

fn table(rows: Vec<Row>, rules_from_col: Option<u32>) -> Table {
    Table {
        columns: 3,
        column_specs: Vec::new(),
        repeat_header_rows: 0,
        rows,
        rules_from_col,
    }
}

fn row(role: RowRole, cells: Vec<Cell>) -> Row {
    Row {
        cells,
        can_split: true,
        role,
    }
}

fn para(align: Option<Align>) -> Block {
    Block::Para(Para {
        role: String::new(),
        inlines: Vec::new(),
        pagination: Pagination::default(),
        align,
    })
}

fn check(blocks: Vec<Block>) -> Result<(), FolioError> {
    validate(&doc(blocks), &Limits::default())
}

fn three(role: RowRole) -> Row {
    row(role, vec![cell("a", 1), cell("b", 1), cell("c", 1)])
}

// REQ: FOLIO-REQ-113
#[test]
fn the_defaults_are_the_old_model() {
    assert_eq!(RowRole::default(), RowRole::Body);
    let d = doc(vec![
        para(None),
        Block::Table(table(vec![three(RowRole::Body)], None)),
    ]);
    let text = dump(&d);
    for word in ["align=", "role=body", "indent=", "rules_from_col", "spacer"] {
        assert!(!text.contains(word), "{word} must not appear: {text}");
    }
    assert!(text.contains("row split=true | text \"a\" span=1 role=\"\""));
}

// REQ: FOLIO-REQ-113
#[test]
fn cell_indent_is_bounded_at_eight() {
    let mut r = three(RowRole::Body);
    r.cells[0].indent = MAX_CELL_INDENT;
    assert_eq!(MAX_CELL_INDENT, 8);
    assert_eq!(
        check(vec![Block::Table(table(vec![r.clone()], None))]),
        Ok(())
    );
    r.cells[0].indent = 9;
    assert_eq!(
        check(vec![Block::Table(table(vec![r], None))]),
        Err(FolioError::Invalid("cell indent level is above 8"))
    );
}

// REQ: FOLIO-REQ-113
#[test]
fn a_spacer_is_non_negative_and_bounded() {
    assert_eq!(check(vec![Block::Spacer(Emu::ZERO)]), Ok(()));
    assert_eq!(check(vec![Block::Spacer(Emu::from_raw(180_340))]), Ok(()));
    let max = Emu::from_raw(MAX_SPACER_POINTS * EMU_PER_POINT);
    assert_eq!(check(vec![Block::Spacer(max)]), Ok(()));
    let over = Emu::from_raw(max.raw() + 1);
    let bad = Err(FolioError::Invalid("spacer height out of range"));
    assert_eq!(check(vec![Block::Spacer(over)]), bad);
    assert_eq!(check(vec![Block::Spacer(Emu::from_raw(-1))]), bad);
    // Also in a header or footer.
    let mut d = doc(vec![para(None)]);
    if let Body::Flow(s) = &mut d.body {
        s[0].footer = vec![Block::Spacer(over)];
    }
    assert_eq!(validate(&d, &Limits::default()), bad);
}

// REQ: FOLIO-REQ-113
#[test]
fn justify_is_for_paragraphs_only() {
    for a in [
        None,
        Some(Align::Left),
        Some(Align::Right),
        Some(Align::Justify),
    ] {
        assert_eq!(check(vec![para(a)]), Ok(()), "paragraph {a:?}");
    }
    let refused = Err(FolioError::Invalid("justified text is for paragraphs"));
    let mut r = three(RowRole::Body);
    r.cells[1].align = Some(Align::Justify);
    assert_eq!(check(vec![Block::Table(table(vec![r], None))]), refused);
    let mut t = table(vec![three(RowRole::Body)], None);
    t.column_specs = vec![
        ColumnSpec {
            width: ColWidth::Auto,
            align: None,
        },
        ColumnSpec {
            width: ColWidth::Auto,
            align: Some(Align::Justify),
        },
        ColumnSpec {
            width: ColWidth::Auto,
            align: None,
        },
    ];
    assert_eq!(check(vec![Block::Table(t)]), refused);
}

// REQ: FOLIO-REQ-113
#[test]
fn rule_columns_must_lie_in_the_grid_and_no_ruled_cell_may_straddle_them() {
    let ok = |from, rows| check(vec![Block::Table(table(rows, from))]);
    assert_eq!(ok(Some(0), vec![three(RowRole::Total)]), Ok(()));
    assert_eq!(ok(Some(2), vec![three(RowRole::Total)]), Ok(()));
    assert_eq!(
        ok(Some(3), vec![three(RowRole::Total)]),
        Err(FolioError::Invalid("rules_from_col is outside the table"))
    );
    // A cell that starts before column 1 and ends after it, in a ruled row: refused.
    let straddle = |role| row(role, vec![cell("label", 2), cell("1.00", 1)]);
    let refused = Err(FolioError::Invalid(
        "a ruled row has a cell that spans the first rule column",
    ));
    assert_eq!(ok(Some(1), vec![straddle(RowRole::Subtotal)]), refused);
    assert_eq!(ok(Some(1), vec![straddle(RowRole::Total)]), refused);
    // The same cells in a row without rules, or ending exactly at the rule column, are fine.
    assert_eq!(ok(Some(1), vec![straddle(RowRole::Body)]), Ok(()));
    assert_eq!(ok(Some(1), vec![straddle(RowRole::Banner)]), Ok(()));
    assert_eq!(ok(Some(2), vec![straddle(RowRole::Total)]), Ok(()));
    // Without rules_from_col every column carries the rule, so nothing can straddle.
    assert_eq!(ok(None, vec![straddle(RowRole::Total)]), Ok(()));
}

// REQ: FOLIO-REQ-113
#[test]
fn the_dump_shows_each_new_field_when_it_is_set() {
    let mut indented = three(RowRole::Subtotal);
    indented.cells[0].indent = 2;
    let d = doc(vec![
        para(Some(Align::Justify)),
        Block::Spacer(pts(14)),
        Block::Table(table(vec![indented, three(RowRole::Banner)], Some(1))),
    ]);
    let text = dump(&d);
    assert!(text.contains("para role=\"\" align=justify []"), "{text}");
    assert!(
        text.contains(&format!("spacer {}", 14 * EMU_PER_POINT)),
        "{text}"
    );
    assert!(text.contains("table columns=3 repeat_header_rows=0 rules_from_col=1"));
    assert!(text.contains("row split=true role=subtotal | text \"a\" span=1 role=\"\" indent=2"));
    assert!(text.contains("row split=true role=banner |"));
}

fn feats(blocks: Vec<Block>) -> Vec<Feature> {
    features(&doc(blocks))
}

// REQ: FOLIO-REQ-114
#[test]
fn features_report_what_the_ir_uses() {
    let mut f = feats(vec![para(None)]);
    assert!(!f.contains(&Feature::ParaFormat) && !f.contains(&Feature::Spacer));
    f = feats(vec![para(Some(Align::Right))]);
    assert!(f.contains(&Feature::ParaFormat) && !f.contains(&Feature::Justify));
    f = feats(vec![para(Some(Align::Justify)), Block::Spacer(pts(3))]);
    for x in [Feature::ParaFormat, Feature::Justify, Feature::Spacer] {
        assert!(f.contains(&x), "{x:?}");
    }
    let mut r = three(RowRole::Total);
    r.cells[0].indent = 1;
    f = feats(vec![Block::Table(table(vec![r], None))]);
    assert!(f.contains(&Feature::RowRoles) && f.contains(&Feature::CellIndent));
    f = feats(vec![Block::Table(table(vec![three(RowRole::Body)], None))]);
    assert!(!f.contains(&Feature::RowRoles) && !f.contains(&Feature::CellIndent));
}

// REQ: FOLIO-REQ-114
#[test]
fn the_matrix_has_a_row_for_every_new_feature_and_target() {
    use Target::{Csv, Docx, Html, Pdf, Xlsx};
    let new = [
        Feature::Italic,
        Feature::ParaFormat,
        Feature::Justify,
        Feature::RowRoles,
        Feature::CellIndent,
        Feature::Spacer,
        Feature::FontFamily,
    ];
    for f in new {
        for t in [Pdf, Docx, Html, Xlsx, Csv] {
            let s = support(f, t);
            // A flow-only feature is rejected for sheets, which cannot hold a flow body anyway;
            // every other cell is native or degraded with a reason.
            if let Support::Degraded(why) | Support::Rejected(why) = s {
                assert!(!why.is_empty(), "{f:?} {t:?}");
            }
        }
        for t in [Pdf, Docx] {
            if f != Feature::FontFamily || t == Pdf {
                assert_eq!(support(f, t), Support::Native, "{f:?} {t:?}");
            }
        }
    }
    assert_eq!(support(Feature::RowRoles, Html), Support::Native);
    assert!(matches!(
        support(Feature::RowRoles, Xlsx),
        Support::Degraded(_)
    ));
    assert!(matches!(
        support(Feature::RowRoles, Csv),
        Support::Degraded(_)
    ));
    assert!(matches!(
        support(Feature::CellIndent, Xlsx),
        Support::Degraded(_)
    ));
    assert!(matches!(
        support(Feature::FontFamily, Html),
        Support::Degraded(_)
    ));
    assert!(matches!(
        support(Feature::Spacer, Xlsx),
        Support::Rejected(_)
    ));
}

// REQ: FOLIO-REQ-114
#[test]
fn a_workbook_with_row_roles_and_indents_renders_with_notes() {
    let mut r = three(RowRole::Subtotal);
    r.cells[0].indent = 1;
    let sheet = Sheet {
        name: "S".into(),
        columns: 3,
        rows: vec![r],
        ..Sheet::default()
    };
    let d = Document {
        meta: doc(vec![]).meta,
        body: Body::Workbook(vec![sheet]),
    };
    validate(&d, &Limits::default()).unwrap();
    let f = features(&d);
    assert!(f.contains(&Feature::RowRoles) && f.contains(&Feature::CellIndent));
    for t in [Target::Xlsx, Target::Csv] {
        let notes = check_target(&d, t).unwrap();
        assert!(
            notes.iter().any(|n| n.contains("row roles")),
            "{t:?} {notes:?}"
        );
        assert!(
            notes.iter().any(|n| n.contains("indent")),
            "{t:?} {notes:?}"
        );
    }
}

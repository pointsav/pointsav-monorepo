// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Review 12 findings on the F5.10 layout: theme features of list items, theme bounds, the rule-room
//! check in every themed writer, and two boundary cases of table layout.

#![allow(
    clippy::cast_possible_wrap,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::similar_names,
    clippy::many_single_char_names,
    clippy::items_after_statements,
    clippy::needless_range_loop,
    clippy::unreadable_literal,
    clippy::panic,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines
)]

mod common;

use common::{doc, section, setup, words_of};
use tool_folio_core::{Emu, FolioError, EMU_PER_POINT};
use tool_folio_ir::{Block, Cell, CellValue, Feature, Inline, List, Row, RowRole, Table, Target};
use tool_folio_layout::{
    check_target_themed, layout, theme_features, Family, Fonts, ItemKind, Options, ParaStyle,
    RoleStyle, Theme,
};

const PT: i64 = EMU_PER_POINT;

fn pts(n: i64) -> Emu {
    Emu::from_raw(n * PT)
}

fn cell(value: CellValue, role: &str, indent: u8) -> Cell {
    Cell {
        value,
        span: 1,
        role: role.into(),
        align: None,
        indent,
    }
}

fn table(rows: Vec<Row>, header: u32) -> Block {
    Block::Table(Table {
        columns: rows[0].cells.len() as u32,
        column_specs: Vec::new(),
        repeat_header_rows: header,
        rows,
        rules_from_col: None,
    })
}

fn row(role: RowRole, cells: Vec<Cell>) -> Row {
    Row {
        cells,
        can_split: true,
        role,
    }
}

// REQ: FOLIO-REQ-114
#[test]
fn runs_in_list_items_report_the_theme_features_like_runs_in_paragraphs() {
    let item = |role: &str| {
        Block::List(List {
            numbering: 1,
            ordered: false,
            items: vec![vec![
                Inline::Text("a ".into()),
                Inline::Run {
                    role: role.into(),
                    text: "b".into(),
                },
            ]],
        })
    };
    let d = doc(vec![section(setup(300, 300, 20), vec![item("r")])]);
    assert!(theme_features(&d, &Theme::standard()).is_empty());
    let mut t = Theme::standard();
    t.roles.insert(
        "r".into(),
        RoleStyle {
            italic: true,
            family: Some(Family::Serif),
            para: ParaStyle {
                indent_left: pts(4),
                ..ParaStyle::default()
            },
            ..RoleStyle::default()
        },
    );
    let f = theme_features(&d, &t);
    for x in [Feature::Italic, Feature::FontFamily, Feature::ParaFormat] {
        assert!(f.contains(&x), "{x:?}");
    }
    // A role the list does not use is not reported.
    let other = doc(vec![section(setup(300, 300, 20), vec![item("unused")])]);
    assert!(theme_features(&other, &t).is_empty());
}

// REQ: FOLIO-REQ-115
#[test]
fn the_theme_bounds_every_length_it_holds() {
    let ok = |f: &dyn Fn(&mut Theme)| {
        let mut t = Theme::standard();
        f(&mut t);
        t.check()
    };
    let bad = Err(FolioError::Invalid("theme value out of range"));
    assert_eq!(ok(&|t| t.para_after = pts(720)), Ok(()));
    assert_eq!(ok(&|t| t.para_after = pts(721)), bad);
    assert_eq!(ok(&|t| t.heading_before = pts(721)), bad);
    assert_eq!(ok(&|t| t.heading_after = pts(721)), bad);
    assert_eq!(ok(&|t| t.marker_gap = pts(721)), bad);
    assert_eq!(ok(&|t| t.list_item_after = pts(721)), bad);
    assert_eq!(ok(&|t| t.cell_padding = pts(721)), bad);
    assert_eq!(ok(&|t| t.chrome_gap = pts(721)), bad);
    assert_eq!(ok(&|t| t.toc_entry_after = pts(721)), bad);
    assert_eq!(ok(&|t| t.body_size = pts(721)), bad);
    assert_eq!(ok(&|t| t.chrome_size = pts(721)), bad);
    assert_eq!(ok(&|t| t.heading_sizes[2] = pts(721)), bad);
    assert_eq!(
        ok(&|t| {
            t.roles.insert(
                "x".into(),
                RoleStyle {
                    size: Some(pts(721)),
                    ..RoleStyle::default()
                },
            );
        }),
        bad
    );
    assert_eq!(ok(&|t| t.cell_padding = Emu::from_raw(-1)), bad);
}

// REQ: FOLIO-REQ-121
#[test]
fn thick_rules_are_refused_by_every_themed_writer_as_layout_refuses_them() {
    let ruled = doc(vec![section(
        setup(300, 300, 20),
        vec![table(
            vec![row(
                RowRole::Total,
                vec![cell(CellValue::Text("t".into()), "", 0)],
            )],
            0,
        )],
    )]);
    let plain = doc(vec![section(
        setup(300, 300, 20),
        vec![table(
            vec![row(
                RowRole::Body,
                vec![cell(CellValue::Text("t".into()), "", 0)],
            )],
            0,
        )],
    )]);
    let mut thick = Theme::standard();
    thick.table.single = pts(4); // padding is 3 pt
    let err = Err(FolioError::Invalid(
        "the table rules are thicker than the cell padding",
    ));
    for target in [Target::Pdf, Target::Docx, Target::Html] {
        assert_eq!(
            check_target_themed(&ruled, &thick, target).map(|_| ()),
            err,
            "{target:?}"
        );
        assert!(
            check_target_themed(&plain, &thick, target).is_ok(),
            "no ruled row, no check"
        );
        assert!(check_target_themed(&ruled, &Theme::standard(), target).is_ok());
    }
    assert!(layout(&ruled, &Fonts::std14(), &thick, &Options::default()).is_err());
    // The double rule counts as two strokes and the gap.
    let mut dbl = Theme::standard();
    dbl.table.double = pts(1);
    dbl.table.double_gap = pts(2); // 1 + 2 + 1 = 4 pt > 3 pt
    assert_eq!(
        check_target_themed(&ruled, &dbl, Target::Docx).map(|_| ()),
        err
    );
    dbl.table.double_gap = pts(1); // 3 pt fits exactly
    assert!(check_target_themed(&ruled, &dbl, Target::Docx).is_ok());
}

// REQ: FOLIO-REQ-118
#[test]
fn a_cell_indent_that_leaves_exactly_no_text_width_is_refused_and_one_emu_more_is_not() {
    // One column as wide as the content: 78 pt = 2 x 3 pt padding + eight 9 pt indent steps.
    let t = |extra: i64| {
        let content = 78 * PT + extra;
        let d = doc(vec![section(
            tool_folio_ir::PageSetup {
                width: Emu::from_raw(content + 20 * PT),
                height: pts(200),
                margin: pts(10),
            },
            vec![table(
                vec![row(RowRole::Body, vec![cell(CellValue::Empty, "", 8)])],
                0,
            )],
        )]);
        layout(&d, &Fonts::std14(), &Theme::standard(), &Options::default())
    };
    assert_eq!(
        t(0).map(|_| ()),
        Err(FolioError::Unsupported(
            "cell indent leaves no room for text"
        ))
    );
    assert!(t(1).is_ok(), "one EMU of room is room");
}

// REQ: FOLIO-REQ-118
#[test]
fn a_total_row_cut_over_pages_has_its_top_rule_once_when_a_cell_starts_later_than_another() {
    // One body page holds 200 pt. The header row repeats; the total row has a long cell (many small
    // lines) and a cell whose single line is too tall to start beside the repeated header on the first
    // slice, so on the second slice one cell has started and the other has not.
    let mut theme = Theme::standard();
    theme.roles.insert(
        "big".into(),
        RoleStyle {
            size: Some(pts(150)),
            ..RoleStyle::default()
        },
    );
    theme.table.single = pts(1); // tell the single rule from the two strokes of the double rule
    let long = words_of(3, 160);
    let d = doc(vec![section(
        setup(300, 240, 20),
        vec![table(
            vec![
                row(
                    RowRole::Body,
                    vec![
                        cell(CellValue::Text("h".into()), "", 0),
                        cell(CellValue::Text("h".into()), "", 0),
                    ],
                ),
                row(
                    RowRole::Total,
                    vec![
                        cell(CellValue::Text(long), "", 0),
                        cell(CellValue::Text("X".into()), "big", 0),
                    ],
                ),
            ],
            1,
        )],
    )]);
    let t = layout(&d, &Fonts::std14(), &theme, &Options::default()).unwrap();
    assert!(t.pages.len() >= 2, "the row is cut over pages");
    let single: usize = t
        .pages
        .iter()
        .flat_map(|p| &p.items)
        .filter(|i| matches!(&i.kind, ItemKind::Line(l) if l.weight == pts(1)))
        .count();
    assert_eq!(
        single, 1,
        "one single rule above the row, not one on each slice"
    );
    let double: usize = t
        .pages
        .iter()
        .flat_map(|p| &p.items)
        .filter(|i| matches!(&i.kind, ItemKind::Line(l) if l.weight == Emu::from_raw(PT / 2)))
        .count();
    assert_eq!(double, 2, "the double rule closes the last slice only");
    // The tall cell's text starts on a later page than the long cell's.
    let page_of = |needle: &str| {
        t.pages
            .iter()
            .position(|p| {
                p.items
                    .iter()
                    .any(|i| matches!(&i.kind, ItemKind::Text(x) if x.text.contains(needle)))
            })
            .unwrap()
    };
    assert!(page_of("X") > page_of("lima") || page_of("X") > 0);
}

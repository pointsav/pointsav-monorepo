// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Column widths and alignment through the adapter (task F5.9): tool-typeset's `ColWidth::Pct`,
//! `ColWidth::Pt` and column `Align` become IR column specs, so a 10/45/15/15/15 table is laid out
//! with those widths and its figures sit flush right.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::too_many_lines
)]

use tool_folio_compat_typeset::convert;
use tool_folio_core::{Emu, FolioError, Limits};
use tool_folio_ir::{
    self as ir, cell_align, column_edges, validate, Block as IB, Body, ColWidth as IW, Meta,
};
use tool_folio_layout::{layout, BlockKind, Fonts, ItemKind, Options, Theme};
use tool_typeset::{Align, Block, Cell, ColWidth, Column, Doc, PageSetup, Row, Table};

fn meta() -> Meta {
    Meta {
        title: "T".into(),
        author: "A".into(),
        date: "2026-11-28".into(),
        lang: "en".into(),
    }
}

fn col(width: ColWidth, align: Align) -> Column {
    Column { width, align }
}

fn doc(t: Table) -> Doc {
    Doc {
        page: PageSetup::default(),
        blocks: vec![Block::Table(t)],
    }
}

fn ir_table(c: &tool_folio_compat_typeset::Converted) -> &ir::Table {
    let Body::Flow(s) = &c.document.body else {
        panic!("flow expected")
    };
    let IB::Table(t) = &s[0].blocks[0] else {
        panic!("table expected")
    };
    t
}

fn statement() -> Table {
    let mut t = Table::new(vec![
        col(ColWidth::Pct(10.0), Align::Left),
        col(ColWidth::Pct(45.0), Align::Left),
        col(ColWidth::Pct(15.0), Align::Right),
        col(ColWidth::Pct(15.0), Align::Right),
        col(ColWidth::Pct(15.0), Align::Right),
    ]);
    t.header = Some(
        ["Note", "Item", "2026", "2025", "Change"]
            .map(Cell::text)
            .to_vec(),
    );
    t.repeat_header = true;
    t.rows.push(Row::data(vec![
        Cell::text("4"),
        Cell::text("Receivables"),
        Cell::figure("(36.00)"),
        Cell::figure("-"),
        Cell::figure("1,000.00"),
    ]));
    t
}

// REQ: FOLIO-REQ-097
#[test]
fn percent_point_and_alignment_columns_become_ir_column_specs() {
    let mut t = Table::new(vec![
        col(ColWidth::Pct(12.5), Align::Left),
        col(ColWidth::Pt(60.0), Align::Right),
        col(ColWidth::Pct(33.333), Align::Center),
    ]);
    t.rows.push(Row::data(vec![
        Cell::text("a"),
        Cell::figure("1.00"),
        Cell::text("c"),
    ]));
    let c = convert(&doc(t), meta()).unwrap();
    validate(&c.document, &Limits::default()).unwrap();
    let specs = &ir_table(&c).column_specs;
    assert_eq!(specs.len(), 3);
    assert_eq!(specs[0].width, IW::Percent(1250));
    assert_eq!(specs[1].width, IW::Fixed(Emu::from_points(60).unwrap()));
    assert_eq!(
        specs[2].width,
        IW::Percent(3333),
        "rounded to the hundredth"
    );
    assert_eq!(
        specs.iter().map(|s| s.align).collect::<Vec<_>>(),
        [
            Some(ir::Align::Left),
            Some(ir::Align::Right),
            Some(ir::Align::Center)
        ]
    );
    assert!(
        !c.notes.iter().any(|n| n.contains("column widths")),
        "no longer a loss"
    );
}

// REQ: FOLIO-REQ-097
#[test]
fn figures_and_header_cells_take_their_columns_alignment() {
    let c = convert(&doc(statement()), meta()).unwrap();
    let t = ir_table(&c);
    // Header row (0) and data row (1): columns 2 to 4 right, 0 and 1 left; no cell sets its own.
    for r in 0..2 {
        for (i, want) in [
            ir::Align::Left,
            ir::Align::Left,
            ir::Align::Right,
            ir::Align::Right,
            ir::Align::Right,
        ]
        .into_iter()
        .enumerate()
        {
            let cell = &t.rows[r].cells[i];
            assert_eq!(cell.align, None);
            assert_eq!(cell_align(t, i, cell), want, "row {r} column {i}");
        }
    }
    assert_eq!(t.rows[1].cells[2].role, "figure");
}

// REQ: FOLIO-REQ-097
#[test]
fn percentages_over_a_hundred_are_scaled_down_with_a_note_and_bad_ones_are_refused() {
    let cols = vec![col(ColWidth::Pct(50.0), Align::Left); 3];
    let mut t = Table::new(cols);
    t.rows.push(Row::data(vec![
        Cell::text("a"),
        Cell::text("b"),
        Cell::text("c"),
    ]));
    let c = convert(&doc(t), meta()).unwrap();
    validate(&c.document, &Limits::default()).unwrap();
    assert_eq!(
        ir_table(&c)
            .column_specs
            .iter()
            .map(|s| s.width)
            .collect::<Vec<_>>(),
        [IW::Percent(3334), IW::Percent(3333), IW::Percent(3333)]
    );
    assert!(
        c.notes.iter().any(|n| n.contains("150.00 %")),
        "{:?}",
        c.notes
    );
    for bad in [0.0_f32, -5.0, 0.004, 2.0e6, f32::NAN, f32::INFINITY] {
        let mut t = Table::new(vec![col(ColWidth::Pct(bad), Align::Left)]);
        t.rows.push(Row::data(vec![Cell::text("a")]));
        assert!(
            matches!(convert(&doc(t), meta()), Err(FolioError::Invalid(_))),
            "{bad}"
        );
    }
    for bad in [f32::NAN, 0.0, -3.0, f32::INFINITY] {
        let mut t = Table::new(vec![col(ColWidth::Pt(bad), Align::Left)]);
        t.rows.push(Row::data(vec![Cell::text("a")]));
        assert!(convert(&doc(t), meta()).is_err(), "{bad}");
    }
}

/// The widths of the one table of a converted document, as the specs say.
fn widths(c: &tool_folio_compat_typeset::Converted) -> Vec<IW> {
    ir_table(c).column_specs.iter().map(|s| s.width).collect()
}

fn one_row(cols: Vec<Column>) -> Doc {
    let n = cols.len();
    let mut t = Table::new(cols);
    t.rows
        .push(Row::data((0..n).map(|_| Cell::text("a")).collect()));
    doc(t)
}

// REQ: FOLIO-REQ-097
#[test]
fn many_tiny_percentages_scale_by_largest_remainder_to_at_most_a_hundred_per_cent() {
    // 99.99 % plus 200 columns of 0.01 %: 100.01 + ... = 101.99 %. Each tiny column must keep at
    // least one hundredth, so the excess comes off the widest column: 98.00 % and 200 x 0.01 %.
    let mut cols = vec![col(ColWidth::Pct(99.99), Align::Left)];
    cols.extend(std::iter::repeat_n(
        col(ColWidth::Pct(0.01), Align::Right),
        200,
    ));
    let c = convert(&one_row(cols), meta()).unwrap();
    // (Validation would refuse these 0.05 pt columns by its 3 pt floor; the adapter's job is that
    // the percentages are valid ones: each at least one hundredth, together at most 100 %.)
    assert!(validate(&c.document, &Limits::default()).is_err());
    let w = widths(&c);
    let bps: Vec<u32> = w
        .iter()
        .map(|x| match x {
            IW::Percent(b) => *b,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(bps[0], 9800);
    assert!(bps[1..].iter().all(|b| *b == 1));
    assert_eq!(bps.iter().sum::<u32>(), 10_000);
    assert!(
        c.notes.iter().any(|n| n.contains("101.99 %")),
        "{:?}",
        c.notes
    );
    // Leftover units go to the largest remainders, the lower column first on a tie: 3 x 50 %.
    let c = convert(
        &one_row(vec![col(ColWidth::Pct(50.0), Align::Left); 3]),
        meta(),
    )
    .unwrap();
    assert_eq!(
        widths(&c),
        [IW::Percent(3334), IW::Percent(3333), IW::Percent(3333)]
    );
    // 7 columns of 20 % (140 %): 1428 remainder 4 over seven columns, four of them get one more.
    let c = convert(
        &one_row(vec![col(ColWidth::Pct(20.0), Align::Left); 7]),
        meta(),
    )
    .unwrap();
    let sum: u32 = widths(&c)
        .iter()
        .map(|x| if let IW::Percent(b) = x { *b } else { 0 })
        .sum();
    assert_eq!(sum, 10_000);
    // The sum never exceeds 100 %, whatever the input.
    for n in [2_usize, 3, 5, 9, 50, 333] {
        let cols: Vec<Column> = (0..n)
            .map(|i| col(ColWidth::Pct(1.0 + i as f32 * 0.37), Align::Left))
            .collect();
        let c = convert(&one_row(cols), meta()).unwrap();
        let sum: u32 = widths(&c)
            .iter()
            .map(|x| if let IW::Percent(b) = x { *b } else { 0 })
            .sum();
        assert!(sum <= 10_000, "{n} columns: {sum}");
        assert!(widths(&c)
            .iter()
            .all(|x| matches!(x, IW::Percent(b) if *b >= 1)));
    }
}

// REQ: FOLIO-REQ-097
#[test]
fn more_columns_than_hundredths_of_a_percent_fall_back_to_equal_columns_with_a_note() {
    let cols = vec![col(ColWidth::Pct(5.0), Align::Right); 10_001];
    let c = convert(&one_row(cols), meta()).unwrap();
    assert!(widths(&c).iter().all(|w| *w == IW::Auto));
    assert!(
        c.notes.iter().any(|n| n.contains("equal columns")),
        "{:?}",
        c.notes
    );
    // The alignment survives the fallback.
    assert!(ir_table(&c)
        .column_specs
        .iter()
        .all(|s| s.align == Some(ir::Align::Right)));
}

/// Letter with the default margin: 468 pt between the margins.
const CONTENT_PT: i64 = 468;

// REQ: FOLIO-REQ-097
#[test]
fn points_and_points_with_percent_wider_than_the_text_are_scaled_to_fit_with_a_note() {
    let content = Emu::from_points(CONTENT_PT).unwrap();
    // A lone 700 pt column is the whole text width.
    let c = convert(
        &one_row(vec![col(ColWidth::Pt(700.0), Align::Left)]),
        meta(),
    )
    .unwrap();
    validate(&c.document, &Limits::default()).unwrap();
    assert_eq!(widths(&c), [IW::Fixed(content)]);
    assert!(
        c.notes
            .iter()
            .any(|n| n.contains("700.00 pt of a 468.00 pt text width")),
        "{:?}",
        c.notes
    );
    // 300 pt and 50 % (234 pt) come to 534 pt: both scaled by 468 / 534 together.
    let c = convert(
        &one_row(vec![
            col(ColWidth::Pt(300.0), Align::Left),
            col(ColWidth::Pct(50.0), Align::Right),
        ]),
        meta(),
    )
    .unwrap();
    validate(&c.document, &Limits::default()).unwrap();
    let w = widths(&c);
    let (IW::Fixed(f), IW::Percent(bp)) = (w[0], w[1]) else {
        panic!("{w:?}")
    };
    assert_eq!(bp, 4382, "5000 x 468 / 534, rounded down");
    let fixed_pt = f.raw() * 100 / 12700;
    assert_eq!(fixed_pt, 26292, "300 pt x 468 / 534 = 262.92 pt");
    let total = f.raw() + content.raw() * i64::from(bp) / 10_000;
    assert!(
        total <= content.raw() && total > content.raw() - 20,
        "{total}"
    );
    assert!(
        c.notes.iter().any(|n| n.contains("534.00 pt")),
        "{:?}",
        c.notes
    );
    // Columns that fit are left alone and say nothing.
    let c = convert(
        &one_row(vec![
            col(ColWidth::Pt(200.0), Align::Left),
            col(ColWidth::Pct(50.0), Align::Right),
        ]),
        meta(),
    )
    .unwrap();
    assert_eq!(widths(&c)[0], IW::Fixed(Emu::from_points(200).unwrap()));
    assert_eq!(widths(&c)[1], IW::Percent(5000));
    assert!(
        !c.notes.iter().any(|n| n.contains("scaled")),
        "{:?}",
        c.notes
    );
    // Percentages over 100 % beside points: everything scaled by the same ratio.
    let c = convert(
        &one_row(vec![
            col(ColWidth::Pct(80.0), Align::Left),
            col(ColWidth::Pct(80.0), Align::Left),
            col(ColWidth::Pt(100.0), Align::Left),
        ]),
        meta(),
    )
    .unwrap();
    validate(&c.document, &Limits::default()).unwrap();
}

// REQ: FOLIO-REQ-097
#[test]
fn a_single_column_over_a_hundred_per_cent_is_scaled_like_several() {
    let c = convert(
        &one_row(vec![col(ColWidth::Pct(100.01), Align::Left)]),
        meta(),
    )
    .unwrap();
    validate(&c.document, &Limits::default()).unwrap();
    assert_eq!(widths(&c), [IW::Percent(10_000)]);
    assert!(
        c.notes.iter().any(|n| n.contains("100.01 %")),
        "{:?}",
        c.notes
    );
    let c = convert(
        &one_row(vec![col(ColWidth::Pct(100.0), Align::Left)]),
        meta(),
    )
    .unwrap();
    assert!(!c.notes.iter().any(|n| n.contains("scaled")));
}

// REQ: FOLIO-REQ-097
#[test]
fn rules_from_col_and_continuation_label_are_reported_not_carried() {
    let mut t = statement();
    let quiet = convert(&doc(t.clone()), meta()).unwrap();
    assert!(!quiet.notes.iter().any(|n| n.contains("rules_from_col")));
    t.rules_from_col = Some(2);
    t.continuation_label = Some("Statement".into());
    let c = convert(&doc(t), meta()).unwrap();
    assert!(c
        .notes
        .iter()
        .any(|n| n.starts_with("rules_from_col not carried")));
    assert!(c
        .notes
        .iter()
        .any(|n| n.starts_with("continuation_label not carried")));
}

// REQ: FOLIO-REQ-097
#[test]
fn the_comparison_table_lays_out_at_its_widths_with_figures_flush_right() {
    let c = convert(&doc(statement()), meta()).unwrap();
    // Letter with the default margin: the adapter's own geometry.
    let edges = column_edges(ir_table(&c), {
        let Body::Flow(s) = &c.document.body else {
            panic!()
        };
        s[0].page
            .width
            .checked_sub(s[0].page.margin.checked_mul(2).unwrap())
            .unwrap()
    })
    .unwrap();
    let tree = layout(
        &c.document,
        &Fonts::std14(),
        &Theme::standard(),
        &Options::default(),
    )
    .unwrap();
    let info = tree
        .blocks
        .iter()
        .find_map(|b| match &b.kind {
            BlockKind::Table(i) => Some(i.clone()),
            _ => None,
        })
        .unwrap();
    // 10 / 45 / 15 / 15 / 15 per cent, not 20 each.
    let shares: Vec<i64> = info
        .widths
        .iter()
        .map(|w| w.raw() * 100 / edges[5].raw())
        .collect();
    assert_eq!(shares, [10, 45, 15, 15, 15]);
    // The figures end a cell padding inside the right edge of their column.
    let page = &tree.pages[0];
    let right_edge = |col: u32| -> i64 {
        let rect = page
            .items
            .iter()
            .find_map(|i| match &i.kind {
                ItemKind::Rect(r) if i.node.path() == [0, 0, 0, 1, col] => {
                    Some((i.x.raw(), r.w.raw()))
                }
                _ => None,
            })
            .unwrap();
        // The rectangle is inset by half the 0.5 pt rule on each side.
        rect.0 - 3175 + rect.1 + 6350
    };
    for (col, text) in [(2_u32, "(36.00)"), (3, "-"), (4, "1,000.00")] {
        let it = page
            .items
            .iter()
            .find(|i| {
                i.node.path() == [0, 0, 0, 1, col]
                    && matches!(&i.kind, ItemKind::Text(t) if t.text == text)
            })
            .unwrap();
        let ItemKind::Text(t) = &it.kind else {
            panic!()
        };
        assert_eq!(
            it.x.raw() + t.width.raw(),
            right_edge(col) - 3 * 12700,
            "{text}"
        );
    }
}

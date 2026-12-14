// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Per-column widths and alignment in table layout (task F5.9): widths honoured, alignment of
//! figures and per cell, spans across unequal columns, header repeat and row splitting with
//! unequal widths, the minimum width, page-fit invariants under random specs, determinism.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::many_single_char_names
)]

mod common;

use common::{
    cell, check_invariants, doc, lay, num, pts, row, section, setup, span, try_lay, words_of, Rng,
};
use tool_folio_core::{Emu, FolioError};
use tool_folio_ir::{Align, Block, Cell, ColWidth, ColumnSpec, Row, Table};
use tool_folio_layout::{dump, ItemKind, PageTree};

/// Cell padding of `Theme::standard()` in points.
const PAD: i64 = 3;

fn spec(width: ColWidth, align: Option<Align>) -> ColumnSpec {
    ColumnSpec { width, align }
}

fn pct(p: u32, align: Option<Align>) -> ColumnSpec {
    spec(ColWidth::Percent(p), align)
}

fn fixed(p: i64, align: Option<Align>) -> ColumnSpec {
    spec(ColWidth::Fixed(pts(p)), align)
}

fn table(specs: Vec<ColumnSpec>, header: u32, rows: Vec<Row>) -> Table {
    let columns = if specs.is_empty() {
        rows.first()
            .map_or(1, |r| r.cells.iter().map(|c| c.span).sum())
    } else {
        u32::try_from(specs.len()).unwrap()
    };
    Table {
        columns,
        column_specs: specs,
        repeat_header_rows: header,
        rows,
        rules_from_col: None,
    }
}

/// A page 340 pt wide with 20 pt margins: 300 pt between them.
fn wide(blocks: Vec<Block>) -> tool_folio_ir::Document {
    doc(vec![section(setup(340, 400, 20), blocks)])
}

const LEFT: i64 = 20 * 12700;

/// The text items of the cell `[0, 0, block, row, col]` on `page`: `(x, width, text)` in EMU.
fn cell_text(t: &PageTree, page: usize, block: u32, r: u32, c: u32) -> Vec<(i64, i64, String)> {
    t.pages[page]
        .items
        .iter()
        .filter(|i| i.node.path() == [0, 0, block, r, c])
        .filter_map(|i| match &i.kind {
            ItemKind::Text(x) => Some((i.x.raw(), x.width.raw(), x.text.clone())),
            _ => None,
        })
        .collect()
}

/// The rectangle of the cell `[0, 0, block, row, col]` on `page`: `(x, width)` in EMU.
fn cell_rect(t: &PageTree, page: usize, block: u32, r: u32, c: u32) -> (i64, i64) {
    t.pages[page]
        .items
        .iter()
        .find_map(|i| match &i.kind {
            ItemKind::Rect(x) if i.node.path() == [0, 0, block, r, c] => {
                Some((i.x.raw(), x.w.raw()))
            }
            _ => None,
        })
        .unwrap()
}

fn emu(p: i64) -> i64 {
    p * 12700
}

// REQ: FOLIO-REQ-094
#[test]
fn percent_widths_are_honoured_where_equal_columns_were_the_old_result() {
    // The comparison table: 10 / 45 / 15 / 15 / 15 per cent of 300 pt is 30, 135, 45, 45, 45.
    let a = None;
    let t = table(
        vec![
            pct(1000, a),
            pct(4500, a),
            pct(1500, a),
            pct(1500, a),
            pct(1500, a),
        ],
        1,
        vec![
            row(vec![
                cell("No"),
                cell("Description"),
                cell("A"),
                cell("B"),
                cell("C"),
            ]),
            row(vec![
                cell("1"),
                cell("Rent"),
                cell("10"),
                cell("20"),
                cell("30"),
            ]),
        ],
    );
    let tree = lay(&wide(vec![Block::Table(t)]));
    let want = [30, 135, 45, 45, 45];
    let mut x = LEFT;
    for (c, w) in want.iter().enumerate() {
        let (rx, rw) = cell_rect(&tree, 0, 0, 1, c as u32);
        // The rectangle is inset by half the rule width (0.25 pt) on each side.
        assert_eq!((rx - 3175 - x, rw + 6350), (0, emu(*w)), "column {c}");
        assert_eq!(
            cell_text(&tree, 0, 0, 1, c as u32)[0].0,
            x + emu(PAD),
            "left-aligned text starts a padding inside its column"
        );
        x += emu(*w);
    }
    // The dump records the resolved widths (in EMU) and the alignment each column asks for.
    let d = dump(&tree);
    assert!(
        d.contains("widths=[381000, 1714500, 571500, 571500, 571500] aligns=[\"content\", \"content\", \"content\", \"content\", \"content\"]"),
        "{d}"
    );
    check_invariants(&tree);
}

// REQ: FOLIO-REQ-094
#[test]
fn fixed_percent_and_auto_columns_mix_and_the_auto_remainder_goes_to_the_last() {
    // 60 pt fixed, 20 % (60 pt), then two automatic columns over the 180 pt left: 90 each.
    let a = None;
    let t = table(
        vec![
            fixed(60, a),
            pct(2000, a),
            spec(ColWidth::Auto, a),
            spec(ColWidth::Auto, a),
        ],
        0,
        vec![row(vec![cell("a"), cell("b"), cell("c"), cell("d")])],
    );
    let tree = lay(&wide(vec![Block::Table(t)]));
    let xs: Vec<i64> = (0..4).map(|c| cell_text(&tree, 0, 0, 0, c)[0].0).collect();
    assert_eq!(
        xs,
        [60, 60, 90, 90]
            .iter()
            .scan(LEFT, |x, w| {
                let at = *x + emu(PAD);
                *x += emu(*w);
                Some(at)
            })
            .collect::<Vec<_>>()
    );
    // A table of percentages below 100 and nothing automatic is narrower than the page.
    let t = table(
        vec![pct(2500, a), pct(2500, a)],
        0,
        vec![row(vec![cell("a"), cell("b")])],
    );
    let tree = lay(&wide(vec![Block::Table(t)]));
    let (x1, w1) = cell_rect(&tree, 0, 0, 0, 1);
    assert_eq!(
        x1 - 3175 + w1 + 6350,
        LEFT + emu(150),
        "right edge at 50 % of 300 pt"
    );
    // A single 100 % column takes the full width, however it rounds.
    let t = table(vec![pct(10_000, a)], 0, vec![row(vec![cell("only")])]);
    let tree = lay(&wide(vec![Block::Table(t)]));
    let (_, w) = cell_rect(&tree, 0, 0, 0, 0);
    assert_eq!(w + 6350, emu(300));
}

// REQ: FOLIO-REQ-094
#[test]
fn an_all_auto_spec_lays_out_exactly_like_no_spec() {
    let rows = |n: usize| -> Vec<Row> {
        (0..n)
            .map(|i| row(vec![cell(&words_of(i, 3)), num("12.50"), cell("ok")]))
            .collect()
    };
    let plain = table(vec![], 1, rows(30));
    let mut auto = plain.clone();
    auto.column_specs = vec![spec(ColWidth::Auto, None); 3];
    let a = lay(&wide(vec![Block::Table(plain)]));
    let b = lay(&wide(vec![Block::Table(auto)]));
    assert_eq!(a.pages, b.pages, "every item of every page is the same");
    assert!(a.pages.len() > 1);
}

// REQ: FOLIO-REQ-094
#[test]
fn a_column_alignment_places_text_and_formatted_figures_flush_with_the_cell_edge() {
    let t = table(
        vec![
            pct(4000, Some(Align::Left)),
            pct(3000, Some(Align::Right)),
            pct(3000, Some(Align::Center)),
        ],
        1,
        vec![
            row(vec![cell("Item"), cell("2026"), cell("Note")]),
            row(vec![cell("Rent"), cell("(36.00)"), cell("ab")]),
            row(vec![cell("Dues"), cell("-"), cell("a")]),
            row(vec![cell("Total"), cell("1,000.00"), cell("abc")]),
        ],
    );
    let tree = lay(&wide(vec![Block::Table(t)]));
    let (l1, r1) = (LEFT + emu(120), LEFT + emu(210));
    let (l2, r2) = (r1, LEFT + emu(300));
    for r in 0..4_u32 {
        // Right: the last glyph ends a padding inside the column, header cell included.
        let (x, w, _) = cell_text(&tree, 0, 0, r, 1)[0].clone();
        assert_eq!(x + w, r1 - emu(PAD), "row {r} right");
        assert!(x >= l1 + emu(PAD));
        // Centre: leftover space is split, the odd EMU going right.
        let (x, w, _) = cell_text(&tree, 0, 0, r, 2)[0].clone();
        let inner = (r2 - emu(PAD)) - (l2 + emu(PAD));
        assert_eq!(x, l2 + emu(PAD) + (inner - w) / 2, "row {r} centre");
        // Left stays at the left padding.
        assert_eq!(cell_text(&tree, 0, 0, r, 0)[0].0, LEFT + emu(PAD));
    }
}

// REQ: FOLIO-REQ-094
#[test]
fn a_cells_own_alignment_beats_its_column_and_a_number_follows_its_content() {
    let mut own = cell("x");
    own.align = Some(Align::Right);
    let mut centred = num("7");
    centred.align = Some(Align::Center);
    let mut left_num = num("8");
    left_num.align = Some(Align::Left);
    let t = table(
        vec![
            spec(ColWidth::Auto, None),
            spec(ColWidth::Auto, Some(Align::Right)),
            spec(ColWidth::Auto, None),
        ],
        0,
        vec![
            row(vec![own, cell("col right"), num("9")]),
            row(vec![left_num, centred, cell("plain")]),
        ],
    );
    let tree = lay(&wide(vec![Block::Table(t)]));
    // Row 0: a text cell with its own right alignment; a text cell in a right column; a number in
    // a column with no alignment (right, as a number is without any spec).
    let (x, w, _) = cell_text(&tree, 0, 0, 0, 0)[0].clone();
    assert_eq!(x + w, LEFT + emu(100) - emu(PAD));
    let (x, w, _) = cell_text(&tree, 0, 0, 0, 1)[0].clone();
    assert_eq!(x + w, LEFT + emu(200) - emu(PAD));
    let (x, w, _) = cell_text(&tree, 0, 0, 0, 2)[0].clone();
    assert_eq!(x + w, LEFT + emu(300) - emu(PAD));
    // Row 1: a number forced left, a number centred over its column's right, plain text left.
    assert_eq!(cell_text(&tree, 0, 0, 1, 0)[0].0, LEFT + emu(PAD));
    let (x, w, _) = cell_text(&tree, 0, 0, 1, 1)[0].clone();
    let (l, r) = (LEFT + emu(100) + emu(PAD), LEFT + emu(200) - emu(PAD));
    assert_eq!(x, l + (r - l - w) / 2);
    assert_eq!(
        cell_text(&tree, 0, 0, 1, 2)[0].0,
        LEFT + emu(200) + emu(PAD)
    );
}

// REQ: FOLIO-REQ-094
#[test]
fn a_spanning_cell_covers_its_unequal_columns_and_takes_the_first_columns_alignment() {
    // Columns 20 %, 50 %, 30 % of 300 pt: 60, 150, 90.
    let a = |x| Some(x);
    let t = table(
        vec![
            pct(2000, a(Align::Right)),
            pct(5000, a(Align::Left)),
            pct(3000, a(Align::Left)),
        ],
        0,
        vec![
            row(vec![span("Banner across two", 2), cell("end")]),
            row(vec![cell("a"), span("tail across two", 2)]),
            row(vec![span("all three", 3)]),
        ],
    );
    let tree = lay(&wide(vec![Block::Table(t)]));
    let (x, w) = cell_rect(&tree, 0, 0, 0, 0);
    assert_eq!((x - 3175, w + 6350), (LEFT, emu(210)), "columns 0 and 1");
    let (x, w) = cell_rect(&tree, 0, 0, 0, 1);
    assert_eq!((x - 3175, w + 6350), (LEFT + emu(210), emu(90)));
    let (x, w) = cell_rect(&tree, 0, 0, 1, 1);
    assert_eq!(
        (x - 3175, w + 6350),
        (LEFT + emu(60), emu(240)),
        "columns 1 and 2"
    );
    let (x, w) = cell_rect(&tree, 0, 0, 2, 0);
    assert_eq!((x - 3175, w + 6350), (LEFT, emu(300)));
    // The cell spanning columns 0-1 takes column 0's right alignment, not column 1's left.
    let (x, w, _) = cell_text(&tree, 0, 0, 0, 0)[0].clone();
    assert_eq!(x + w, LEFT + emu(210) - emu(PAD));
    let (x, _, _) = cell_text(&tree, 0, 0, 1, 1)[0].clone();
    assert_eq!(
        x,
        LEFT + emu(60) + emu(PAD),
        "starting in a left column: left"
    );
    // The table info carries per-row spans and the resolved widths.
    assert_eq!(tree.blocks.len(), 1);
    check_invariants(&tree);
}

// REQ: FOLIO-REQ-094
#[test]
fn columns_that_cannot_hold_text_or_do_not_fit_are_refused() {
    let a = None;
    let try_table = |specs: Vec<ColumnSpec>| {
        let n = specs.len();
        let t = table(specs, 0, vec![row((0..n).map(|_| cell("x")).collect())]);
        try_lay(&wide(vec![Block::Table(t)]))
    };
    // Minimum: two paddings and a body size (3 + 3 + 11 = 17 pt); 5 % of 300 pt is 15 pt.
    assert_eq!(
        try_table(vec![pct(500, a), pct(9500, a)]).unwrap_err(),
        FolioError::Unsupported("table columns too narrow")
    );
    assert!(
        try_table(vec![pct(600, a), pct(9400, a)]).is_ok(),
        "18 pt just fits"
    );
    assert_eq!(
        try_table(vec![fixed(16, a), spec(ColWidth::Auto, a)]).unwrap_err(),
        FolioError::Unsupported("table columns too narrow")
    );
    // An automatic column squeezed by wide neighbours is checked after resolution too.
    assert_eq!(
        try_table(vec![fixed(150, a), fixed(140, a), spec(ColWidth::Auto, a)]).unwrap_err(),
        FolioError::Unsupported("table columns too narrow")
    );
    // Over 100 %, a fixed width beyond the page content, specs not one per column: invalid.
    for bad in [
        vec![pct(6000, a), pct(4001, a)],
        vec![fixed(301, a), spec(ColWidth::Auto, a)],
        vec![pct(0, a), pct(9000, a)],
    ] {
        assert!(matches!(try_table(bad), Err(FolioError::Invalid(_))));
    }
}

fn long_rows(n: usize) -> Vec<Row> {
    (0..n)
        .map(|i| {
            row(vec![
                cell(&format!("r{i}")),
                cell(&words_of(i, 6)),
                num(&format!("{i}.00")),
            ])
        })
        .collect()
}

// REQ: FOLIO-REQ-094
#[test]
fn header_rows_repeat_with_the_same_unequal_widths_on_every_page() {
    let mut rows = vec![row(vec![cell("No"), cell("Description"), cell("Amount")])];
    rows.extend(long_rows(60));
    let t = table(
        vec![
            pct(1000, Some(Align::Left)),
            pct(6000, None),
            pct(3000, Some(Align::Right)),
        ],
        1,
        rows,
    );
    let tree = lay(&small_wide(t));
    assert!(tree.pages.len() >= 3, "{} pages", tree.pages.len());
    for p in 0..tree.pages.len() {
        // Each page starts with the header, repeated from page 2 on, in the same columns.
        let header: Vec<&tool_folio_layout::Item> = tree.pages[p]
            .items
            .iter()
            .filter(|i| i.node.path().len() == 5 && i.node.path()[3] == 0)
            .collect();
        assert!(!header.is_empty(), "page {p}");
        assert_eq!(header.iter().all(|i| i.repeated), p > 0, "page {p}");
        let (x, w) = cell_rect(&tree, p, 0, 0, 2);
        assert_eq!(
            (x - 3175 - LEFT, w + 6350),
            (emu(210), emu(90)),
            "amount column on page {p}"
        );
        let (x2, w2, _) = cell_text(&tree, p, 0, 0, 2)[0].clone();
        assert_eq!(
            x2 + w2,
            LEFT + emu(300) - emu(PAD),
            "header cell right-aligned like its column"
        );
    }
    check_invariants(&tree);
}

fn small_wide(t: Table) -> tool_folio_ir::Document {
    doc(vec![section(setup(340, 260, 20), vec![Block::Table(t)])])
}

// REQ: FOLIO-REQ-094
#[test]
fn a_row_splits_across_pages_inside_its_own_unequal_columns() {
    // A 120 pt narrow text column with a very long cell on a 100 pt body: the row must split.
    let mut long = String::new();
    for i in 0..120 {
        long.push_str(&words_of(i, 4));
        long.push(' ');
    }
    let mut r = row(vec![cell("id"), cell(long.trim()), cell("end")]);
    r.can_split = true;
    let t = table(
        vec![
            pct(1000, None),
            pct(6000, Some(Align::Left)),
            pct(3000, Some(Align::Right)),
        ],
        0,
        vec![row(vec![cell("a"), cell("b"), cell("c")]), r],
    );
    let tree = lay(&doc(vec![section(
        setup(340, 160, 20),
        vec![Block::Table(t)],
    )]));
    assert!(tree.pages.len() >= 3, "{} pages", tree.pages.len());
    // Every slice of the long cell stays inside the second column [30, 210) of the table, and the
    // right column's text stays flush right.
    for p in 0..tree.pages.len() {
        for (x, w, _) in cell_text(&tree, p, 0, 1, 1) {
            assert!(
                x >= LEFT + emu(30 + PAD) && x + w <= LEFT + emu(210 - PAD),
                "page {p}"
            );
        }
        for (x, w, _) in cell_text(&tree, p, 0, 1, 2) {
            assert_eq!(x + w, LEFT + emu(300 - PAD), "page {p}");
        }
    }
    check_invariants(&tree);
}

/// An independent resolver of column edges (it shares no code with `column_edges`): `None` when
/// the specs cannot be resolved against `total`.
fn expected_edges(specs: &[ColumnSpec], total: i64, columns: usize) -> Option<Vec<i64>> {
    if specs.is_empty() {
        // Equal shares, the last cell of a row taking the remainder.
        let each = total / i64::try_from(columns).unwrap();
        return Some(
            (0..=columns)
                .map(|i| {
                    if i == columns {
                        total
                    } else {
                        each * i64::try_from(i).unwrap()
                    }
                })
                .collect(),
        );
    }
    let mut widths: Vec<Option<i64>> = Vec::new();
    let (mut pct, mut any_fixed) = (0_i64, false);
    for s in specs {
        widths.push(match s.width {
            ColWidth::Auto => None,
            ColWidth::Percent(p) => {
                pct += i64::from(p);
                Some(i64::try_from(i128::from(total) * i128::from(p) / 10_000).unwrap())
            }
            ColWidth::Fixed(e) => {
                any_fixed = true;
                Some(e.raw())
            }
        });
    }
    let used: i64 = widths.iter().flatten().sum();
    let autos = widths.iter().filter(|w| w.is_none()).count() as i64;
    if pct > 10_000 || used > total || widths.iter().flatten().any(|w| *w <= 0 || *w > total) {
        return None;
    }
    let left = total - used;
    if autos > 0 {
        if left / autos < 1 {
            return None;
        }
        let each = left / autos;
        let mut seen = 0;
        for w in widths.iter_mut().filter(|w| w.is_none()) {
            seen += 1;
            *w = Some(if seen == autos {
                left - each * (autos - 1)
            } else {
                each
            });
        }
    } else if pct == 10_000 && !any_fixed {
        *widths.last_mut().unwrap().as_mut().unwrap() += left;
    }
    let mut edges = vec![0];
    for w in widths {
        edges.push(edges.last().unwrap() + w.unwrap());
    }
    Some(edges)
}

/// The alignment a cell gets, worked out again here: its own, its column's, its content's.
fn expected_align(t: &Table, col: usize, c: &Cell) -> Align {
    c.align
        .or_else(|| t.column_specs.get(col).and_then(|s| s.align))
        .unwrap_or(if matches!(c.value, tool_folio_ir::CellValue::Number(_)) {
            Align::Right
        } else {
            Align::Left
        })
}

const PAGES: [(i64, i64); 6] = [
    (612, 792),
    (792, 612),
    (340, 420),
    (500, 300),
    (300, 520),
    (420, 297),
];

/// A random table for a content width of `cw` points. Specs are chosen so each column is at
/// least 40 pt wide (or, one time in twelve, 8 pt, which layout may refuse), else all `Auto`.
fn random_table(r: &mut Rng, cw: i64, row_cap: usize) -> Table {
    let total = cw * 12700;
    let cols = 1 + r.below(5);
    let narrow = r.chance(8);
    let mut specs = Vec::new();
    if r.chance(85) {
        let mut left = 10_000_u32;
        for c in 0..cols {
            let rest = (cols - c) as u32;
            let w = match r.below(3) {
                0 => ColWidth::Auto,
                1 => {
                    let share = (left / rest).max(2);
                    let p = (share / 2 + r.below(share as usize / 2 + 1) as u32).max(1);
                    left = left.saturating_sub(p);
                    ColWidth::Percent(p)
                }
                _ => ColWidth::Fixed(pts((cw / 6).max(8) + r.below((cw / 3) as usize) as i64)),
            };
            let align = [
                None,
                Some(Align::Left),
                Some(Align::Right),
                Some(Align::Center),
            ][r.below(4)];
            specs.push(spec(w, align));
        }
        let floor = if narrow { 8 * 12700 } else { 40 * 12700 };
        let ok = expected_edges(&specs, total, cols)
            .is_some_and(|e| e.windows(2).all(|w| w[1] - w[0] >= floor));
        if !ok {
            for s in &mut specs {
                s.width = ColWidth::Auto;
            }
        }
    }
    let n = if specs.is_empty() {
        1 + r.below(4)
    } else {
        specs.len()
    };
    let rows = (0..=r.below(row_cap))
        .map(|_| {
            let mut cells: Vec<Cell> = Vec::new();
            let mut left = n;
            while left > 0 {
                let s = 1 + r.below(left);
                let mut c = match r.below(3) {
                    0 => num(&format!("{}.50", r.below(10_000))),
                    1 => cell(["(36.00)", "-", "1 000.00", "n/a"][r.below(4)]),
                    _ => cell(&words_of(r.below(40), 1 + r.below(6))),
                };
                c.span = s as u32;
                if r.chance(15) {
                    c.align = Some([Align::Left, Align::Right, Align::Center][r.below(3)]);
                }
                cells.push(c);
                left -= s;
            }
            let mut rw = row(cells);
            rw.can_split = r.chance(50);
            rw
        })
        .collect::<Vec<_>>();
    let mut t = table(specs, 0, rows);
    t.columns = n as u32;
    t.repeat_header_rows = (r.below(3) as u32).min(t.rows.len() as u32);
    t
}

/// A random document: one to three sections of different sizes, orientations and margins, body
/// tables, and a table in the header or footer of some sections.
fn random_document(seed: u64) -> tool_folio_ir::Document {
    let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut sections = Vec::new();
    for _ in 0..=r.below(3) {
        let (w, h) = PAGES[r.below(PAGES.len())];
        let m = [10, 20, 36, 50][r.below(4)];
        let cw = w - 2 * m;
        let mut body: Vec<Block> = Vec::new();
        if r.chance(50) {
            body.push(common::para(&words_of(r.below(30), 12)));
        }
        for _ in 0..=r.below(2) {
            body.push(Block::Table(random_table(&mut r, cw, 14)));
        }
        let mut s = section(setup(w, h, m), body);
        if r.chance(35) {
            s.header = vec![Block::Table(random_table(&mut r, cw, 0))];
        }
        if r.chance(25) {
            s.footer = vec![Block::Table(random_table(&mut r, cw, 0))];
        }
        sections.push(s);
    }
    doc(sections)
}

/// The tables of a document: section, area (0 body, 1 header, 2 footer), block index, table.
fn tables_of(d: &tool_folio_ir::Document) -> Vec<(u32, u32, u32, &Table)> {
    let tool_folio_ir::Body::Flow(sections) = &d.body else {
        unreachable!()
    };
    let mut out = Vec::new();
    for (si, s) in sections.iter().enumerate() {
        for (area, blocks) in [(0_u32, &s.blocks), (1, &s.header), (2, &s.footer)] {
            for (bi, b) in blocks.iter().enumerate() {
                if let Block::Table(t) = b {
                    out.push((si as u32, area, bi as u32, t));
                }
            }
        }
    }
    out
}

// REQ: FOLIO-REQ-095
#[test]
fn random_column_specs_give_the_independently_computed_edges_and_alignment_on_every_page() {
    let (mut ok, mut refused, mut cells, mut lines) = (0, 0, 0_usize, 0_usize);
    for seed in 1..=400_u64 {
        let d = random_document(seed);
        let tree = match try_lay(&d) {
            Ok(t) => t,
            Err(FolioError::Unsupported(_)) => {
                refused += 1;
                continue;
            }
            Err(e) => panic!("seed {seed}: {e:?}"),
        };
        ok += 1;
        check_invariants(&tree);
        let tables = tables_of(&d);
        for (pi, page) in tree.pages.iter().enumerate() {
            let m = page.margin.raw();
            let total = page.width.raw() - 2 * m;
            for it in &page.items {
                let path = it.node.path();
                if path.len() != 5 {
                    continue;
                }
                let (_, _, _, t) = tables
                    .iter()
                    .find(|(s, a, b, _)| [*s, *a, *b] == path[..3])
                    .unwrap();
                let (r, c) = (path[3] as usize, path[4] as usize);
                let row = &t.rows[r];
                let col: usize = row.cells[..c].iter().map(|x| x.span as usize).sum();
                let end = col + row.cells[c].span as usize;
                let edges = expected_edges(&t.column_specs, total, t.columns as usize).unwrap();
                let (left, right) = (m + edges[col], m + edges[end]);
                match &it.kind {
                    ItemKind::Rect(x) => {
                        // Inset by half the 0.5 pt rule on each side.
                        assert_eq!(
                            it.x.raw() - 3175,
                            left,
                            "seed {seed} page {pi} cell {r},{c}"
                        );
                        assert_eq!(
                            x.w.raw() + 6350,
                            right - left,
                            "seed {seed} page {pi} cell {r},{c}"
                        );
                        cells += 1;
                    }
                    ItemKind::Text(x) => {
                        let (pad, w) = (emu(PAD), x.width.raw());
                        let at = it.x.raw();
                        let want = match expected_align(t, col, &row.cells[c]) {
                            Align::Left | Align::Justify => left + pad,
                            Align::Right => right - pad - w,
                            Align::Center => left + pad + ((right - left - 2 * pad) - w) / 2,
                        };
                        assert_eq!(at, want, "seed {seed} page {pi} cell {r},{c} {:?}", x.text);
                        lines += 1;
                    }
                    ItemKind::Image(_) | ItemKind::Line(_) => {}
                }
            }
        }
        // The resolved widths in the tree are what the independent rule gives.
        for b in &tree.blocks {
            let tool_folio_layout::BlockKind::Table(info) = &b.kind else {
                continue;
            };
            let path = b.node.path();
            let (_, _, _, t) = tables
                .iter()
                .find(|(s, a, bi, _)| [*s, *a, *bi] == path[..3])
                .unwrap();
            let sec = path[0] as usize;
            let page = tree.pages.iter().find(|p| p.section == sec).unwrap();
            let total = page.width.raw() - 2 * page.margin.raw();
            if t.column_specs.is_empty() {
                assert!(info.widths.is_empty());
                continue;
            }
            let edges = expected_edges(&t.column_specs, total, t.columns as usize).unwrap();
            let got: Vec<i64> = info
                .widths
                .iter()
                .scan(0, |a, w| {
                    *a += w.raw();
                    Some(*a)
                })
                .collect();
            assert_eq!(got, edges[1..], "seed {seed}");
        }
        assert_eq!(dump(&tree), dump(&lay(&d)), "seed {seed}: deterministic");
    }
    assert!(
        ok >= 300,
        "only {ok} of 400 documents laid out ({refused} refused)"
    );
    assert!(refused <= 100, "{refused} refusals");
    assert!(
        cells > 3000 && lines > 3000,
        "{cells} cells and {lines} lines checked"
    );
}

// REQ: FOLIO-REQ-094
#[test]
fn a_column_under_the_validation_floor_fails_the_same_way_in_layout() {
    // validate: a floor of 3 pt whatever the theme; layout: two paddings plus the body size
    // (17 pt with the standard theme). Under 3 pt is Invalid in both; 3 pt up to 17 pt passes
    // validation and is Unsupported in layout.
    let a = None;
    let invalid = FolioError::Invalid("table column is narrower than 3 pt");
    for specs in [
        vec![
            spec(ColWidth::Fixed(Emu::from_raw(100)), a),
            spec(ColWidth::Auto, a),
        ],
        vec![pct(9999, a), spec(ColWidth::Auto, a)],
    ] {
        let t = table(specs, 0, vec![row(vec![cell("a"), cell("b")])]);
        let d = wide(vec![Block::Table(t)]);
        assert_eq!(
            tool_folio_ir::validate(&d, &tool_folio_core::Limits::default()).unwrap_err(),
            invalid
        );
        assert_eq!(try_lay(&d).unwrap_err(), invalid);
    }
    let t = table(
        vec![fixed(10, a), spec(ColWidth::Auto, a)],
        0,
        vec![row(vec![cell("a"), cell("b")])],
    );
    let d = wide(vec![Block::Table(t)]);
    assert!(tool_folio_ir::validate(&d, &tool_folio_core::Limits::default()).is_ok());
    assert_eq!(
        try_lay(&d).unwrap_err(),
        FolioError::Unsupported("table columns too narrow")
    );
}

// REQ: FOLIO-REQ-095
#[test]
fn a_laid_out_table_with_specs_is_deterministic_and_noted_in_the_dump_only_when_it_has_them() {
    let rows = long_rows(40);
    let specs = vec![
        pct(1000, None),
        pct(6000, None),
        pct(3000, Some(Align::Right)),
    ];
    let with = wide(vec![Block::Table(table(specs, 0, rows.clone()))]);
    let without = wide(vec![Block::Table(table(vec![], 0, rows))]);
    assert_eq!(dump(&lay(&with)), dump(&lay(&with)));
    let w = dump(&lay(&with));
    let o = dump(&lay(&without));
    assert!(w.contains(" widths=[") && w.contains(" aligns=["), "{w}");
    assert!(
        !o.contains("widths=") && !o.contains("aligns="),
        "no spec, no new words"
    );
    assert!(o.contains("Table header_rows=0 spans="));
}

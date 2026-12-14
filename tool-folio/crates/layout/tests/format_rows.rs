// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Row roles of F5.10 in layout: the rules of subtotal and total rows, the styles of banner and
//! total rows, cell indent, and a random check of rule placement against an independent resolver.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::range_plus_one,
    clippy::items_after_statements,
    clippy::cast_lossless,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod common;

use common::{check_invariants, doc, section, setup, words_of};
use std::collections::BTreeMap;
use tool_folio_core::{Emu, FolioError, Ink, EMU_PER_POINT};
use tool_folio_ir::{Block, Cell, CellValue, ColWidth, ColumnSpec, Row, RowRole, Table};
use tool_folio_layout::{
    layout, FontSlot, Fonts, Item, ItemKind, LineItem, Options, PageTree, TextItem, Theme,
};

const PT: i64 = EMU_PER_POINT;

fn pts(n: i64) -> Emu {
    Emu::from_raw(n * PT)
}

fn text_cell(s: &str, span: u32) -> Cell {
    Cell {
        value: CellValue::Text(s.into()),
        span,
        role: String::new(),
        align: None,
        indent: 0,
    }
}

fn money(s: &str) -> Cell {
    Cell {
        value: if s.is_empty() {
            CellValue::Empty
        } else {
            CellValue::Number(s.into())
        },
        ..text_cell("", 1)
    }
}

fn spec(p: u32) -> ColumnSpec {
    ColumnSpec {
        width: ColWidth::Percent(p),
        align: None,
    }
}

fn row(role: RowRole, cells: Vec<Cell>) -> Row {
    Row {
        cells,
        can_split: true,
        role,
    }
}

fn lines_of(t: &PageTree) -> Vec<(usize, &Item, &LineItem)> {
    let mut out = Vec::new();
    for (pi, p) in t.pages.iter().enumerate() {
        for it in &p.items {
            if let ItemKind::Line(l) = &it.kind {
                out.push((pi, it, l));
            }
        }
    }
    out
}

fn texts(t: &PageTree) -> Vec<(&Item, &TextItem)> {
    t.pages
        .iter()
        .flat_map(|p| &p.items)
        .filter_map(|i| match &i.kind {
            ItemKind::Text(x) => Some((i, x)),
            _ => None,
        })
        .collect()
}

/// The statement of the accountants' acceptance test: label, notes and one money column.
fn statement() -> Table {
    let r = |role, label: &str, note: &str, amount: &str| {
        row(
            role,
            vec![text_cell(label, 1), text_cell(note, 1), money(amount)],
        )
    };
    Table {
        columns: 3,
        column_specs: vec![spec(6000), spec(1500), spec(2500)],
        repeat_header_rows: 0,
        rows: vec![
            r(RowRole::Body, "Statement of position", "Note", "2026"),
            r(RowRole::Banner, "Assets", "", ""),
            r(RowRole::Opening, "Opening balance", "", "100.00"),
            r(RowRole::Body, "Cash", "3", "250.00"),
            r(RowRole::Body, "Receivables", "4", "75.00"),
            r(RowRole::Subtotal, "Current assets", "", "325.00"),
            r(RowRole::Body, "Equipment", "5", "400.00"),
            r(RowRole::Total, "Total assets", "", "725.00"),
        ],
        rules_from_col: Some(2),
    }
}

fn lay(t: Table, theme: &Theme) -> PageTree {
    let d = doc(vec![section(setup(400, 600, 36), vec![Block::Table(t)])]);
    layout(&d, &Fonts::std14(), theme, &Options::default()).unwrap()
}

/// Height of a one-line row in Helvetica 11 pt with 3 pt padding and 120 percent leading.
const ROW_H: i64 = 167_640 + 76_200;

// REQ: FOLIO-REQ-118
#[test]
fn a_statement_has_one_rule_above_each_subtotal_and_a_single_and_double_rule_on_the_total() {
    let t = lay(statement(), &Theme::formal());
    check_invariants(&t);
    let lines = lines_of(&t);
    // One above the subtotal, one above the total and two below it: nothing else is ruled.
    assert_eq!(lines.len(), 4, "{lines:?}");
    let content = 400 * PT - 72 * PT;
    let money_left = 36 * PT + content * 7500 / 10000;
    let right = 36 * PT + content;
    let top = 600 * PT - 36 * PT;
    let row_top = |r: i64| top - r * ROW_H;
    let single = Theme::formal().table.single.raw();
    let double = Theme::formal().table.double.raw();
    let gap = Theme::formal().table.double_gap.raw();
    let mut want = vec![
        (row_top(5) - single / 2, single),
        (row_top(7) - single / 2, single),
        (row_top(8) + double / 2 + double + gap, double),
        (row_top(8) + double / 2, double),
    ];
    want.sort_unstable();
    let mut got: Vec<(i64, i64)> = lines
        .iter()
        .map(|(_, it, l)| (it.y.raw(), l.weight.raw()))
        .collect();
    got.sort_unstable();
    assert_eq!(got, want);
    for (_, it, l) in &lines {
        // Spanning only the money column: from its left edge to the right edge of the table.
        assert_eq!(it.x.raw(), money_left);
        assert_eq!(it.x.raw() + l.w.raw(), right);
        assert_eq!(l.ink, Ink::Gray(0));
        assert_eq!(it.role, tool_folio_layout::StructRole::Artifact);
    }
    // No rule under ordinary rows: every line sits on a subtotal or total row edge, and the
    // double rule's two lines are `gap` apart.
    let ys: Vec<i64> = got.iter().map(|g| g.0).collect();
    assert_eq!(ys[1] - ys[0], double + gap);
}

// REQ: FOLIO-REQ-118
#[test]
fn a_banner_is_a_bold_caption_without_a_rule_and_ordinary_rows_are_plain() {
    let t = lay(statement(), &Theme::formal());
    let all = texts(&t);
    let font_of = |s: &str| all.iter().find(|(_, x)| x.text == s).unwrap().1.font;
    assert_eq!(font_of("Assets"), FontSlot::BOLD, "banner");
    assert_eq!(font_of("Total assets"), FontSlot::BOLD, "total");
    assert_eq!(font_of("Cash"), FontSlot::REGULAR);
    assert_eq!(font_of("Current assets"), FontSlot::REGULAR, "subtotal");
    assert_eq!(font_of("Opening balance"), FontSlot::REGULAR);
    // The banner's row carries no line: lines are on rows 5 and 7 only (checked by position
    // in the test above); here, none of them is at the banner row's edges.
    let banner_top = 564 * PT - ROW_H;
    for (_, it, _) in lines_of(&t) {
        assert!((it.y.raw() - banner_top).abs() > PT);
    }
    // Money is right-aligned in its column.
    let amount = all.iter().find(|(_, x)| x.text == "725.00").unwrap();
    assert_eq!(
        amount.0.x.raw() + amount.1.width.raw(),
        (36 + 328) * PT - 3 * PT
    );
}

// REQ: FOLIO-REQ-118
#[test]
fn rules_span_every_column_without_rules_from_col() {
    let mut s = statement();
    s.rules_from_col = None;
    let t = lay(s, &Theme::formal());
    for (_, it, l) in lines_of(&t) {
        assert_eq!(it.x.raw(), 36 * PT);
        assert_eq!(l.w.raw(), 328 * PT);
    }
}

// REQ: FOLIO-REQ-118
#[test]
fn the_formal_theme_draws_no_fill_and_no_stroke_and_the_standard_one_keeps_its_grid() {
    let t = lay(statement(), &Theme::formal());
    for p in &t.pages {
        for it in &p.items {
            match &it.kind {
                ItemKind::Rect(r) => assert!(r.fill.is_none() && r.stroke.is_none(), "{r:?}"),
                ItemKind::Text(x) => assert_eq!(x.ink, Ink::Gray(0)),
                ItemKind::Line(l) => assert_eq!(l.ink, Ink::Gray(0)),
                ItemKind::Image(_) => {}
            }
        }
    }
    // Standard theme: the stroked cell rectangles stay, and the rules are added to them.
    let std = lay(statement(), &Theme::standard());
    let stroked = std.pages[0]
        .items
        .iter()
        .filter(|i| matches!(&i.kind, ItemKind::Rect(r) if r.stroke.is_some()))
        .count();
    assert_eq!(stroked, 8 * 3);
    assert_eq!(lines_of(&std).len(), 4);
    // A table without row roles has no line at all, in either theme.
    let mut plain = statement();
    for r in &mut plain.rows {
        r.role = RowRole::Body;
    }
    for th in [Theme::standard(), Theme::formal()] {
        assert!(lines_of(&lay(plain.clone(), &th)).is_empty());
    }
}

// REQ: FOLIO-REQ-118
#[test]
fn cell_indent_moves_the_text_by_the_theme_step_and_not_the_cell() {
    let mut s = statement();
    s.rows[3].cells[0].indent = 2;
    s.rows[4].cells[0].indent = 8;
    let th = Theme::formal();
    let t = lay(s, &th);
    let at = |label: &str| {
        let all = texts(&t);
        all.iter().find(|(_, x)| x.text == label).unwrap().0.x.raw()
    };
    let base = at("Assets");
    assert_eq!(at("Cash") - base, 2 * th.cell_indent_step.raw());
    assert_eq!(at("Receivables") - base, 8 * th.cell_indent_step.raw());
    assert_eq!(at("Equipment"), base);
    // A level that leaves no room is refused, not clipped.
    let mut narrow = statement();
    narrow.column_specs = vec![spec(1000), spec(1000), spec(8000)];
    narrow.rows[3].cells[0].indent = 8;
    let d = doc(vec![section(
        setup(400, 600, 36),
        vec![Block::Table(narrow)],
    )]);
    assert_eq!(
        layout(&d, &Fonts::std14(), &th, &Options::default()).unwrap_err(),
        FolioError::Unsupported("cell indent leaves no room for text")
    );
}

// REQ: FOLIO-REQ-118
#[test]
fn rules_thicker_than_the_cell_padding_are_refused() {
    let mut th = Theme::formal();
    th.table.double = pts(2);
    let d = doc(vec![section(
        setup(400, 600, 36),
        vec![Block::Table(statement())],
    )]);
    assert_eq!(
        layout(&d, &Fonts::std14(), &th, &Options::default()).unwrap_err(),
        FolioError::Invalid("the table rules are thicker than the cell padding")
    );
    // Without a ruled row the same theme is fine.
    let mut plain = statement();
    for r in &mut plain.rows {
        r.role = RowRole::Body;
    }
    let d = doc(vec![section(
        setup(400, 600, 36),
        vec![Block::Table(plain)],
    )]);
    layout(&d, &Fonts::std14(), &th, &Options::default()).unwrap();
}

// ---------------------------------------------------------------------------------------
// A random check against an independent resolver

/// xorshift64*.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) % n.max(1) as u64) as usize
    }
}

const ROLES: [RowRole; 5] = [
    RowRole::Body,
    RowRole::Opening,
    RowRole::Subtotal,
    RowRole::Total,
    RowRole::Banner,
];

fn random_table(r: &mut Rng) -> Table {
    let cols = 2 + r.below(3);
    // Percentages of at least 20 per cent each (a 160 pt page leaves 32 pt), summing to 100.
    let mut left = 10_000_u32;
    let mut specs = Vec::new();
    for c in 0..cols {
        let rest = (cols - c) as u32;
        let p = if rest == 1 {
            left
        } else {
            let spare = left - 2000 * (rest - 1) - 2000;
            2000 + r.below(spare as usize / 2 + 1) as u32
        };
        left -= p;
        specs.push(spec(p));
    }
    let from = r.below(cols + 1);
    let rules_from_col = (from < cols).then_some(from as u32);
    let k = rules_from_col.unwrap_or(0) as usize;
    let rows = (0..1 + r.below(16))
        .map(|_| {
            let role = ROLES[r.below(5)];
            let ruled = matches!(role, RowRole::Subtotal | RowRole::Total);
            // Cut the row into cells; a ruled row never lets a cell cross column k.
            let mut cells = Vec::new();
            let mut at = 0;
            while at < cols {
                let limit = if ruled && at < k { k } else { cols };
                let span = 1 + r.below(limit - at);
                let words = if r.below(12) == 0 { 60 } else { 1 + r.below(3) };
                cells.push(text_cell(&words_of(r.below(40), words), span as u32));
                at += span;
            }
            Row {
                can_split: r.below(2) == 0,
                ..row(role, cells)
            }
        })
        .collect();
    Table {
        columns: cols as u32,
        column_specs: specs,
        repeat_header_rows: 0,
        rows,
        rules_from_col,
    }
}

/// Column edges of a table of percent columns summing to 100 per cent, in EMU from its left edge.
fn edges(t: &Table, total: i64) -> Vec<i64> {
    let mut e = vec![0];
    for (i, s) in t.column_specs.iter().enumerate() {
        let ColWidth::Percent(p) = s.width else {
            unreachable!()
        };
        let w = if i + 1 == t.column_specs.len() {
            total - e[i]
        } else {
            total * i64::from(p) / 10_000
        };
        e.push(e[i] + w);
    }
    e
}

// REQ: FOLIO-REQ-118
#[test]
fn random_statements_get_their_rules_where_an_independent_resolver_puts_them() {
    let th = Theme::formal();
    let (single, double, gap) = (
        th.table.single.raw(),
        th.table.double.raw(),
        th.table.double_gap.raw(),
    );
    let (mut checked, mut sliced, mut lines_seen) = (0_usize, 0_usize, 0_usize);
    for seed in 1..=250_u64 {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let table = random_table(&mut r);
        let d = doc(vec![section(
            setup(200, 300, 20),
            vec![Block::Table(table.clone())],
        )]);
        let tree = match layout(&d, &Fonts::std14(), &th, &Options::default()) {
            Ok(t) => t,
            Err(FolioError::Unsupported(_)) => continue,
            Err(e) => panic!("seed {seed}: {e:?}"),
        };
        checked += 1;
        check_invariants(&tree);
        let e = edges(&table, 160 * PT);
        let k = table.rules_from_col.unwrap_or(0) as usize;
        // Rows' slices: the cell rectangles of each row on each page.
        let mut slices: BTreeMap<u32, BTreeMap<usize, (i64, i64)>> = BTreeMap::new();
        for (pi, p) in tree.pages.iter().enumerate() {
            for it in &p.items {
                let path = it.node.path();
                if let (ItemKind::Rect(rect), 5) = (&it.kind, path.len()) {
                    let s = slices
                        .entry(path[3])
                        .or_default()
                        .entry(pi)
                        .or_insert((i64::MAX, i64::MIN));
                    s.0 = s.0.min(it.y.raw());
                    s.1 = s.1.max(it.y.raw() + rect.h.raw());
                }
            }
        }
        let mut by_row: BTreeMap<u32, Vec<(usize, &Item, &LineItem)>> = BTreeMap::new();
        for (pi, it, l) in lines_of(&tree) {
            assert_eq!(it.node.path().len(), 4, "a rule belongs to a row");
            by_row
                .entry(it.node.path()[3])
                .or_default()
                .push((pi, it, l));
        }
        for (ri, row) in table.rows.iter().enumerate() {
            let ri32 = ri as u32;
            let got = by_row.remove(&ri32).unwrap_or_default();
            let Some(s) = slices.get(&ri32) else {
                assert!(got.is_empty());
                continue;
            };
            sliced += usize::from(s.len() > 1);
            let (&first, &last) = (s.keys().next().unwrap(), s.keys().last().unwrap());
            let mut want: Vec<(usize, i64, i64)> = Vec::new();
            if matches!(row.role, RowRole::Subtotal | RowRole::Total) {
                want.push((first, s[&first].1 - single / 2, single));
            }
            if row.role == RowRole::Total {
                let bottom = s[&last].0;
                want.push((last, bottom + double / 2, double));
                want.push((last, bottom + double / 2 + double + gap, double));
            }
            let mut have: Vec<(usize, i64, i64)> = got
                .iter()
                .map(|(pi, it, l)| (*pi, it.y.raw(), l.weight.raw()))
                .collect();
            want.sort_unstable();
            have.sort_unstable();
            assert_eq!(have, want, "seed {seed} row {ri} ({:?})", row.role);
            for (_, it, l) in &got {
                assert_eq!(it.x.raw(), 20 * PT + e[k], "seed {seed} row {ri} left");
                assert_eq!(
                    it.x.raw() + l.w.raw(),
                    20 * PT + 160 * PT,
                    "seed {seed} row {ri} right"
                );
            }
            lines_seen += got.len();
        }
        assert!(by_row.is_empty(), "seed {seed}: a rule belongs to no row");
    }
    assert!(checked >= 200, "only {checked} of 250 documents laid out");
    assert!(sliced > 0, "no row was cut across pages");
    assert!(lines_seen > 300, "{lines_seen} rules checked");
}

// REQ: FOLIO-REQ-118
#[test]
fn laying_out_row_roles_twice_gives_the_same_tree() {
    let a = lay(statement(), &Theme::formal());
    let b = lay(statement(), &Theme::formal());
    assert_eq!(a, b);
    assert_eq!(tool_folio_layout::dump(&a), tool_folio_layout::dump(&b));
    assert!(tool_folio_layout::dump(&a).contains(" line w="));
}

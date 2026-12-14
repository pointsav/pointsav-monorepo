// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Tables: one fragment per row. A row keeps its cells, with prefix heights of their lines, and
//! turns them into items only when it is placed, so cutting a row taller than a page costs time
//! in proportion to the slice that is cut, not to the whole row.

use crate::ctx::{Blk, Ctx, Frag};
use crate::inline::cell_segs;
use crate::text::{layout_lines, Align, Geom};
use crate::theme::Style;
use crate::tree::{FontSlot, Item, ItemKind, LineItem, NodeId, RectItem, StructRole};
use std::rc::Rc;
use tool_folio_core::{Emu, FolioError, Ink, Result};
use tool_folio_ir::{cell_align, column_edges, Align as CellAlign, Cell, RowRole, Table};

/// One laid-out cell: its lines (items relative to each line's top-left; x is from the
/// content-box left) and the heights of the first `i` lines for every `i`.
#[derive(Clone, Debug)]
pub(crate) struct CellBox {
    x: Emu,
    w: Emu,
    node: NodeId,
    fill: Option<Ink>,
    lines: Vec<Frag>,
    cum: Vec<Emu>,
}

impl CellBox {
    fn new(x: Emu, w: Emu, node: NodeId, fill: Option<Ink>, lines: Vec<Frag>) -> Result<Self> {
        let mut cum = Vec::with_capacity(lines.len().saturating_add(1));
        let mut h = Emu::ZERO;
        cum.push(h);
        for l in &lines {
            h = h.checked_add(l.height)?;
            cum.push(h);
        }
        Ok(Self {
            x,
            w,
            node,
            fill,
            lines,
            cum,
        })
    }

    fn at(&self, i: usize) -> Emu {
        self.cum.get(i).copied().unwrap_or(Emu::ZERO)
    }

    /// Height of the lines from `from` on.
    fn remaining(&self, from: usize) -> Result<Emu> {
        self.at(self.lines.len()).checked_sub(self.at(from))
    }

    /// Height of `n` lines starting at `from`.
    fn span(&self, from: usize, n: usize) -> Result<Emu> {
        self.at(from.saturating_add(n)).checked_sub(self.at(from))
    }

    /// How many lines from `from` fit in `avail` (binary search over the prefix heights).
    fn fit(&self, from: usize, avail: Emu) -> Result<usize> {
        let limit = self.at(from).checked_add(avail)?;
        let tail = self.cum.get(from..).unwrap_or(&[]);
        Ok(tail.partition_point(|c| *c <= limit).saturating_sub(1))
    }
}

/// A row that has not been turned into items: its cells (shared by every slice of the row) and
/// how many lines of each are already placed.
#[derive(Clone, Debug)]
pub(crate) struct RowSrc {
    cells: Rc<Vec<CellBox>>,
    from: Vec<usize>,
    pad: Emu,
    /// Colour and width of the cell border, and whether it is drawn.
    rule: (Ink, Emu, bool),
    /// The rules of a subtotal or total row.
    rules: Option<RowRules>,
}

/// The rules of a subtotal or total row: a single one above (first slice of the row), and for a
/// total a double one below (last slice). They span `w` from `x0`, in the table's rule colour.
#[derive(Clone, Copy, Debug)]
struct RowRules {
    node: NodeId,
    x0: Emu,
    w: Emu,
    below: bool,
    single: Emu,
    double: Emu,
    gap: Emu,
    ink: Ink,
}

impl RowSrc {
    /// Height of the part of the row not placed yet.
    fn height(&self) -> Result<Emu> {
        let mut inner = Emu::ZERO;
        for (c, f) in self.cells.iter().zip(&self.from) {
            inner = inner.max(c.remaining(*f)?);
        }
        inner.checked_add(self.pad.checked_mul(2)?)
    }

    fn done(&self) -> bool {
        self.cells
            .iter()
            .zip(&self.from)
            .all(|(c, f)| *f >= c.lines.len())
    }

    fn frag(self) -> Result<Frag> {
        Ok(Frag {
            height: self.height()?,
            row: Some(self),
            ..Frag::default()
        })
    }
}

/// Where the columns of a table start: from its column specs when it has them, else equal shares
/// of the width (the last cell of a row takes the remainder).
struct Grid {
    edges: Vec<Emu>,
    col_w: Emu,
    width: Emu,
    cols: i64,
}

impl Grid {
    fn new(t: &Table, width: Emu) -> Result<Self> {
        let cols = i64::from(t.columns);
        Ok(Self {
            edges: column_edges(t, width)?,
            col_w: Emu::from_raw(width.raw().checked_div(cols).unwrap_or(0)),
            width,
            cols,
        })
    }

    /// The left edge of column `i`; column `cols` is the right edge of the table.
    fn at(&self, i: i64) -> Result<Emu> {
        if self.edges.is_empty() {
            return if i >= self.cols {
                Ok(self.width)
            } else {
                self.col_w.checked_mul(i)
            };
        }
        usize::try_from(i)
            .ok()
            .and_then(|i| self.edges.get(i))
            .copied()
            .ok_or(FolioError::Invalid("cell column is outside the table"))
    }

    /// The narrowest column.
    fn narrowest(&self) -> Result<Emu> {
        if self.edges.is_empty() {
            return Ok(self.col_w);
        }
        let mut min = self.width;
        for pair in self.edges.windows(2) {
            if let [a, b] = pair {
                min = min.min(b.checked_sub(*a)?);
            }
        }
        Ok(min)
    }
}

/// The resolved width and requested alignment of every column of a table with column specs
/// (both empty for one without).
pub(crate) fn column_info(t: &Table, width: Emu) -> Result<(Vec<Emu>, Vec<Option<CellAlign>>)> {
    let edges = column_edges(t, width)?;
    let mut widths = Vec::with_capacity(t.column_specs.len());
    for pair in edges.windows(2) {
        if let [a, b] = pair {
            widths.push(b.checked_sub(*a)?);
        }
    }
    Ok((widths, t.column_specs.iter().map(|c| c.align).collect()))
}

fn text_align(a: CellAlign) -> Align {
    match a {
        CellAlign::Left | CellAlign::Justify => Align::Left,
        CellAlign::Right => Align::Right,
        CellAlign::Center => Align::Center,
    }
}

/// Build the pagination block for a table. `base` is the text style of ordinary cells.
pub(crate) fn table_blk(
    ctx: &Ctx<'_>,
    t: &Table,
    node: NodeId,
    width: Emu,
    (role, base): (StructRole, Style),
) -> Result<Blk> {
    let pad = ctx.theme.cell_padding;
    let grid = Grid::new(t, width)?;
    let min_w = pad.checked_mul(2)?.checked_add(base.size)?;
    if grid.narrowest()? < min_w {
        return Err(FolioError::Unsupported("table columns too narrow"));
    }
    let hdr = usize::try_from(t.repeat_header_rows).unwrap_or(usize::MAX);
    check_rule_room(ctx, t)?;
    let mut frags = Vec::new();
    for ri in 0..t.rows.len() {
        let cells = row_cells(ctx, (t, &grid), (ri, ri < hdr), node, (role, base))?;
        frags.push(
            RowSrc {
                from: vec![0; cells.len()],
                cells: Rc::new(cells),
                pad,
                rule: (
                    ctx.theme.rule_ink,
                    ctx.theme.rule_width,
                    ctx.theme.table.grid,
                ),
                rules: row_rules(ctx, (t, &grid), ri, node.child(ri))?,
            }
            .frag()?,
        );
    }
    let repeat = if frags.len() > hdr { hdr } else { 0 };
    Ok(Blk {
        after: ctx.theme.para_after,
        min_head: hdr.saturating_add(1).min(frags.len()),
        repeat,
        frags,
        ..Blk::default()
    })
}

/// The rules of a ruled table have to fit in the cell padding they are drawn into.
fn check_rule_room(ctx: &Ctx<'_>, t: &Table) -> Result<()> {
    let ruled = t
        .rows
        .iter()
        .any(|r| matches!(r.role, RowRole::Subtotal | RowRole::Total));
    ctx.theme.check_rule_room(ruled)
}

/// The laid-out cells of row `ri` (`header`: it is a repeated header row, set bold).
fn row_cells(
    ctx: &Ctx<'_>,
    (t, grid): (&Table, &Grid),
    (ri, header): (usize, bool),
    node: NodeId,
    (role, base): (StructRole, Style),
) -> Result<Vec<CellBox>> {
    let Some(row) = t.rows.get(ri) else {
        return Ok(Vec::new());
    };
    let mut cells = Vec::new();
    let mut col = 0_i64;
    for (ci, cell) in row.cells.iter().enumerate() {
        let x = grid.at(col)?;
        let end = col.saturating_add(i64::from(cell.span));
        let w = grid.at(end)?.checked_sub(x)?;
        let align = text_align(cell_align(t, usize::try_from(col).unwrap_or(0), cell));
        let st = Style {
            slot: FontSlot {
                bold: header,
                ..base.slot.upright()
            },
            ..base
        };
        let st = ctx.theme.apply_row(row.role, st);
        let n = node.child(ri).child(ci);
        cells.push(cell_box(ctx, cell, (x, w), n, (header, role, st), align)?);
        col = end;
    }
    Ok(cells)
}

/// The rules of row `ri`: for a subtotal or a total, from the first rule column to the right
/// edge of the table.
fn row_rules(
    ctx: &Ctx<'_>,
    (t, grid): (&Table, &Grid),
    ri: usize,
    node: NodeId,
) -> Result<Option<RowRules>> {
    let Some(role) = t.rows.get(ri).map(|r| r.role) else {
        return Ok(None);
    };
    if !matches!(role, RowRole::Subtotal | RowRole::Total) {
        return Ok(None);
    }
    let from = match t.rules_from_col {
        Some(k) => grid.at(i64::from(k))?,
        None => Emu::ZERO,
    };
    let rules = ctx.theme.table;
    Ok(Some(RowRules {
        node,
        x0: from,
        w: grid.at(i64::from(t.columns))?.checked_sub(from)?,
        below: role == RowRole::Total,
        single: rules.single,
        double: rules.double,
        gap: rules.double_gap,
        ink: rules.ink,
    }))
}

fn cell_box(
    ctx: &Ctx<'_>,
    cell: &Cell,
    (x, w): (Emu, Emu),
    node: NodeId,
    (header, role, base): (bool, StructRole, Style),
    align: Align,
) -> Result<CellBox> {
    let pad = ctx.theme.cell_padding;
    let base = ctx.theme.apply(&cell.role, base);
    let indent = ctx
        .theme
        .cell_indent_step
        .checked_mul(i64::from(cell.indent))?;
    let width = w.checked_sub(pad.checked_mul(2)?)?.checked_sub(indent)?;
    if width <= Emu::ZERO {
        return Err(FolioError::Unsupported(
            "cell indent leaves no room for text",
        ));
    }
    let g = Geom::new(x.checked_add(pad)?.checked_add(indent)?, width, align);
    let segs = cell_segs(&cell.value, base, node, role);
    let lines = layout_lines(ctx, &segs, g, base)?;
    let shade = header && ctx.theme.table.header_shade;
    CellBox::new(x, w, node, shade.then_some(ctx.theme.header_fill), lines)
}

/// Turn the part of `src` not placed yet into items, at most `budget` high when given. Returns
/// the fragment (`row` is `None`) and the line counts after it.
///
/// # Errors
/// `Unsupported` when not even one line fits in `budget`.
fn assemble(src: &RowSrc, budget: Option<Emu>) -> Result<(Frag, Vec<usize>)> {
    let avail = match budget {
        Some(b) => Some(b.checked_sub(src.pad.checked_mul(2)?)?),
        None => None,
    };
    let mut takes = Vec::new();
    let mut inner = Emu::ZERO;
    for (c, from) in src.cells.iter().zip(&src.from) {
        let n = match avail {
            Some(a) => c.fit(*from, a)?,
            None => c.lines.len().saturating_sub(*from),
        };
        inner = inner.max(c.span(*from, n)?);
        takes.push(n);
    }
    if budget.is_some() && !src.done() && takes.iter().all(|n| *n == 0) {
        return Err(FolioError::Unsupported("row line taller than page body"));
    }
    let mut f = Frag {
        height: inner.checked_add(src.pad.checked_mul(2)?)?,
        ..Frag::default()
    };
    let mut next = Vec::new();
    for ((c, from), n) in src.cells.iter().zip(&src.from).zip(&takes) {
        cell_items(&mut f, c, (*from, *n), (src.pad, src.rule))?;
        next.push(from.saturating_add(*n));
    }
    if let Some(r) = &src.rules {
        let top = src.from.iter().all(|f| *f == 0);
        let bottom = src
            .cells
            .iter()
            .zip(&next)
            .all(|(c, n)| *n >= c.lines.len());
        rule_items(&mut f, r, (top, bottom))?;
    }
    Ok((f, next))
}

/// One horizontal rule: a stroke of `weight` whose top edge is `top` below the row's top.
fn rule_item(r: &RowRules, top: Emu, weight: Emu) -> Result<Item> {
    let half = Emu::from_raw(weight.raw().checked_div(2).unwrap_or(0));
    Ok(Item {
        node: r.node,
        role: StructRole::Artifact,
        x: r.x0,
        y: top.checked_add(half)?,
        kind: ItemKind::Line(LineItem {
            w: r.w,
            weight,
            ink: r.ink,
        }),
        repeated: false,
    })
}

/// The rules of a subtotal or total row, inside its fragment: the single rule hugs the top edge
/// of the first slice, the double rule hugs the bottom edge of the last slice of a total.
fn rule_items(f: &mut Frag, r: &RowRules, (top, bottom): (bool, bool)) -> Result<()> {
    if top {
        f.items.push(rule_item(r, Emu::ZERO, r.single)?);
    }
    if bottom && r.below {
        let outer = f.height.checked_sub(r.double)?;
        let inner = outer.checked_sub(r.double.checked_add(r.gap)?)?;
        f.items.push(rule_item(r, inner, r.double)?);
        f.items.push(rule_item(r, outer, r.double)?);
    }
    Ok(())
}

/// Add the cell rectangle and `n` lines starting at `from` to `f`. The rectangle is inset by
/// half the rule width so the stroke stays inside the cell.
fn cell_items(
    f: &mut Frag,
    c: &CellBox,
    (from, n): (usize, usize),
    (pad, (ink, rule_w, grid)): (Emu, (Ink, Emu, bool)),
) -> Result<()> {
    let rule = (ink, rule_w);
    let mut half = Emu::from_raw(rule.1.raw().checked_div(2).unwrap_or(0));
    if !grid {
        half = Emu::ZERO;
    }
    let twice = half.checked_mul(2)?;
    if f.height <= twice || c.w <= twice {
        half = Emu::ZERO;
    }
    let twice = half.checked_mul(2)?;
    f.items.push(Item {
        node: c.node,
        role: StructRole::Artifact,
        x: c.x.checked_add(half)?,
        y: half,
        kind: ItemKind::Rect(RectItem {
            w: c.w.checked_sub(twice)?,
            h: f.height.checked_sub(twice)?,
            fill: c.fill,
            stroke: grid.then_some(rule),
        }),
        repeated: false,
    });
    let mut dy = pad;
    for line in c.lines.iter().skip(from).take(n) {
        let base = f.items.len();
        for it in &line.items {
            let mut it = it.clone();
            it.y = it.y.checked_add(dy)?;
            f.items.push(it);
        }
        for l in &line.links {
            let mut l = l.clone();
            l.rect.y = l.rect.y.checked_add(dy)?;
            f.links.push(l);
        }
        for d in &line.dests {
            let mut d = d.clone();
            d.y = d.y.checked_add(dy)?;
            f.dests.push(d);
        }
        f.fields
            .extend(line.fields.iter().map(|i| i.saturating_add(base)));
        f.subst = f.subst.saturating_add(line.subst);
        dy = dy.checked_add(line.height)?;
    }
    Ok(())
}

/// The items of a lazy row fragment (all of its unplaced lines).
pub(crate) fn materialise(src: &RowSrc) -> Result<Frag> {
    Ok(assemble(src, None)?.0)
}

/// Cut the first slice, at most `budget` high, off a row. Returns the slice and the remainder
/// (`None` when the slice used everything). Only the slice is turned into items.
pub(crate) fn split_row(src: &RowSrc, budget: Emu) -> Result<(Frag, Option<Frag>)> {
    let (slice, next) = assemble(src, Some(budget))?;
    let rest = RowSrc {
        from: next,
        ..src.clone()
    };
    if rest.done() {
        return Ok((slice, None));
    }
    Ok((slice, Some(rest.frag()?)))
}

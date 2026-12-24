// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Column widths and cell alignment of a table: the one resolution rule layout, the DOCX writer
//! and validation share, so they cannot disagree.

use crate::model::{Align, Cell, CellValue, ColWidth, Table};
use tool_folio_core::{Emu, FolioError, Result};

/// A whole table width in hundredths of a percent.
const FULL: u64 = 10_000;

/// The narrowest column `validate` accepts, whatever the theme: 3 pt (38100 EMU). Layout asks
/// for more (two cell paddings and the body size, which depend on the theme) and refuses what is
/// narrower with `Unsupported`; this floor is the theme-independent part, so that no writer is
/// handed a column that rounds to nothing (a zero-width DOCX `w:gridCol`).
pub const MIN_COLUMN_EMU: i64 = 38_100;

/// Where each column of `t` starts, measured from the left edge of a table `total` wide: `n + 1`
/// edges for `n` columns, the last being the right edge of the table. Empty when the table has no
/// column specs (the columns then share `total` equally, which callers compute themselves).
///
/// The rule, all in whole EMU:
/// 1. A `Percent` column is that share of `total`, rounded down; a `Fixed` column is as given.
/// 2. What is left of `total` is shared by the `Auto` columns, equally, the last of them taking
///    the remainder. A table that fills the width exactly (percentages that sum to 100 % with no
///    fixed or auto column) gives the rounding remainder to its last column.
/// 3. With no `Auto` column otherwise, the table is narrower than `total`: the right edge is the
///    sum of the widths and the rest of the line stays empty.
///
/// # Errors
/// `Invalid` when the specs do not number `t.columns`, a percentage is zero or the percentages
/// sum to more than 100 %, a fixed width is not positive or is wider than `total`, the widths do
/// not fit in `total`, or the `Auto` columns would get less than one EMU each.
pub fn column_edges(t: &Table, total: Emu) -> Result<Vec<Emu>> {
    let specs = &t.column_specs;
    if specs.is_empty() {
        return Ok(Vec::new());
    }
    if u64::try_from(specs.len()).ok() != Some(u64::from(t.columns)) {
        return Err(FolioError::Invalid(
            "column specs must be empty or one per column",
        ));
    }
    if total <= Emu::ZERO {
        return Err(FolioError::Invalid("table has no width to share"));
    }
    let mut widths: Vec<Option<Emu>> = Vec::with_capacity(specs.len());
    let (mut pct, mut used, mut fixed) = (0_u64, Emu::ZERO, false);
    for spec in specs {
        let w = match spec.width {
            ColWidth::Auto => None,
            ColWidth::Percent(bp) => {
                if bp == 0 {
                    return Err(FolioError::Invalid("column percentage must be positive"));
                }
                pct = pct.saturating_add(u64::from(bp));
                Some(share(total, bp)?)
            }
            ColWidth::Fixed(w) => {
                if w <= Emu::ZERO || w > total {
                    return Err(FolioError::Invalid(
                        "fixed column width must be positive and fit the content width",
                    ));
                }
                fixed = true;
                Some(w)
            }
        };
        if let Some(w) = w {
            used = used.checked_add(w)?;
        }
        widths.push(w);
    }
    if pct > FULL {
        return Err(FolioError::Invalid("column percentages exceed 100 %"));
    }
    if used > total {
        return Err(FolioError::Invalid(
            "column widths are wider than the content width",
        ));
    }
    fill(&mut widths, total.checked_sub(used)?, pct == FULL && !fixed)?;
    let mut edges = Vec::with_capacity(widths.len().saturating_add(1));
    let mut x = Emu::ZERO;
    edges.push(x);
    for w in widths.iter().flatten() {
        x = x.checked_add(*w)?;
        edges.push(x);
    }
    Ok(edges)
}

/// Check that every column of `t` resolved to `edges` (as [`column_edges`] returns it) is at
/// least [`MIN_COLUMN_EMU`] wide.
///
/// # Errors
/// `Invalid` naming the floor for the first column below it; when that column was given as
/// `ColWidth::Percent` the message names the unit, since a whole-percent value is the usual cause.
pub(crate) fn check_floor(t: &Table, edges: &[Emu]) -> Result<()> {
    for (i, pair) in edges.windows(2).enumerate() {
        if let [a, b] = pair {
            if b.checked_sub(*a)?.raw() < MIN_COLUMN_EMU {
                let from_percent = matches!(
                    t.column_specs.get(i).map(|s| s.width),
                    Some(ColWidth::Percent(_))
                );
                return Err(FolioError::Invalid(if from_percent {
                    "column width given as ColWidth::Percent is under the 3 pt minimum; Percent is in hundredths of a percent, so 2500 = 25 % (ColWidth::percent takes whole percent)"
                } else {
                    "table column is narrower than 3 pt"
                }));
            }
        }
    }
    Ok(())
}

/// `bp` hundredths of a percent of `total`, rounded down.
fn share(total: Emu, bp: u32) -> Result<Emu> {
    let v = i128::from(total.raw())
        .checked_mul(i128::from(bp))
        .and_then(|n| n.checked_div(i128::from(FULL)))
        .and_then(|n| i64::try_from(n).ok())
        .ok_or(FolioError::Limit("length overflow"))?;
    Ok(Emu::from_raw(v))
}

/// Give `left` to the `Auto` columns (equal shares, the last taking the remainder) or, when there
/// are none and `exact`, to the last column.
fn fill(widths: &mut [Option<Emu>], left: Emu, exact: bool) -> Result<()> {
    let autos = widths.iter().filter(|w| w.is_none()).count();
    if autos == 0 {
        if exact {
            if let Some(Some(last)) = widths.last_mut() {
                *last = last.checked_add(left)?;
            }
        }
        return Ok(());
    }
    let n = i64::try_from(autos).map_err(|_| FolioError::Limit("columns"))?;
    let each = left.raw().checked_div(n).unwrap_or(0);
    if each < 1 {
        return Err(FolioError::Invalid(
            "no room left for the automatic columns",
        ));
    }
    let tail = left
        .raw()
        .saturating_sub(each.saturating_mul(n.saturating_sub(1)));
    let mut seen = 0_i64;
    for w in widths.iter_mut().filter(|w| w.is_none()) {
        seen = seen.saturating_add(1);
        *w = Some(Emu::from_raw(if seen == n { tail } else { each }));
    }
    Ok(())
}

/// The alignment of `cell` in column `col` (the first column it spans) of `t`: the cell's own,
/// else its column's, else the content's (a number right, anything else left).
#[must_use]
pub fn cell_align(t: &Table, col: usize, cell: &Cell) -> Align {
    cell.align
        .or_else(|| t.column_specs.get(col).and_then(|s| s.align))
        .unwrap_or(if matches!(cell.value, CellValue::Number(_)) {
            Align::Right
        } else {
            Align::Left
        })
}

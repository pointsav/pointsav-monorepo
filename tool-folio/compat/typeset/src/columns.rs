// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Column widths: tool-typeset's `ColWidth::Pct` and `ColWidth::Pt` as IR column specs that fit.
//!
//! tool-typeset lets a table run past the margin (percentages over 100 %, points wider than the
//! text area); the IR refuses a table that does not fit its content width. The adapter therefore
//! scales such a table down, keeping the proportions, and says so in the notes:
//!
//! - Percentages only, summing to more than 100 %: scaled to exactly 100 % by largest remainder
//!   (each column rounded down, the leftover units going to the largest remainders, and any excess
//!   from a column that had to stay at 0.01 % taken off the widest columns).
//! - Anything with points, wider in all than the content width: every column (percent and point)
//!   scaled by the same ratio, each rounded down, so the sum fits.
//! - If the scaling cannot give every column at least one unit (more columns than hundredths of
//!   a percent, or a width that rounds to nothing), the table falls back to equal columns
//!   (`ColWidth::Auto`) with a note, as it was laid out before column specs existed.

use crate::units::pt_to_emu;
use tool_folio_core::{Emu, FolioError, Result, EMU_PER_POINT};
use tool_folio_ir as ir;
use tool_typeset::{Align, ColWidth, Column};

/// A whole table width in hundredths of a percent.
const FULL: u64 = 10_000;

/// Largest percentage accepted for one column (a million per cent: absurd, but it keeps sums finite).
const MAX_BP: f64 = 100_000_000.0;

/// One column before scaling.
#[derive(Clone, Copy)]
enum Raw {
    /// Hundredths of a percent.
    Bp(u64),
    /// EMU.
    Fixed(i128),
}

/// `a * b / c` in 128 bits, rounded down; `None` on overflow or a zero `c`.
fn mul_div(a: i128, b: i128, c: i128) -> Option<i128> {
    a.checked_mul(b)?.checked_div(c)
}

/// Hundredths of a percent for `p` per cent: finite, above 0 (at least one hundredth) and sane.
fn percent_bp(p: f32) -> Result<u64> {
    let bp = (f64::from(p) * 100.0).round();
    if !bp.is_finite() || !(1.0..=MAX_BP).contains(&bp) {
        return Err(FolioError::Invalid(
            "column percentage must be at least 0.01 and at most a million",
        ));
    }
    // In 1..=1e8 by the check above, so the cast cannot truncate or change sign.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok(bp as u64)
}

fn align_of(c: &Column) -> ir::Align {
    match c.align {
        Align::Left => ir::Align::Left,
        Align::Right => ir::Align::Right,
        Align::Center => ir::Align::Center,
    }
}

fn parse(c: &Column) -> Result<Raw> {
    match c.width {
        ColWidth::Pct(p) => Ok(Raw::Bp(percent_bp(p)?)),
        ColWidth::Pt(pt) => {
            let e = pt_to_emu(pt)?;
            if e <= Emu::ZERO {
                return Err(FolioError::Invalid("column width must be above 0 pt"));
            }
            Ok(Raw::Fixed(i128::from(e.raw())))
        }
    }
}

/// Points with two decimals, for notes.
fn pts(e: i128) -> String {
    let hundredths = mul_div(e, 100, i128::from(EMU_PER_POINT)).unwrap_or(0);
    format!(
        "{}.{:02} pt",
        hundredths.checked_div(100).unwrap_or(0),
        hundredths.checked_rem(100).unwrap_or(0)
    )
}

/// Per cent with two decimals, for notes.
fn pct(bp: u64) -> String {
    format!(
        "{}.{:02} %",
        bp.checked_div(100).unwrap_or(0),
        bp.checked_rem(100).unwrap_or(0)
    )
}

/// The IR column specs of a tool-typeset column list over a content width of `content`.
///
/// # Errors
/// `Invalid` for a width that is not finite, not above zero, or a percentage over a million.
pub(crate) fn column_specs(
    cols: &[Column],
    content: Emu,
    notes: &mut Vec<String>,
) -> Result<Vec<ir::ColumnSpec>> {
    let raws = cols.iter().map(parse).collect::<Result<Vec<_>>>()?;
    let widths = fit(&raws, i128::from(content.raw()), notes);
    Ok(cols
        .iter()
        .zip(widths)
        .map(|(c, width)| ir::ColumnSpec {
            width,
            align: Some(align_of(c)),
        })
        .collect())
}

/// The widths, scaled if the table is wider than `content`.
fn fit(raws: &[Raw], content: i128, notes: &mut Vec<String>) -> Vec<ir::ColWidth> {
    let bp_sum: u64 = raws
        .iter()
        .map(|r| if let Raw::Bp(b) = r { *b } else { 0 })
        .fold(0, u64::saturating_add);
    let has_fixed = raws.iter().any(|r| matches!(r, Raw::Fixed(_)));
    let total = total_width(raws, content);
    if (bp_sum <= FULL && total <= content) || content <= 0 {
        return raws.iter().map(plain).collect();
    }
    let scaled = if has_fixed {
        scale_all(raws, content, total)
    } else {
        scale_percent(raws, bp_sum)
    };
    if let Some(w) = scaled {
        let what = if has_fixed {
            format!(
                "column widths come to {} of a {} text width",
                pts(total),
                pts(content)
            )
        } else {
            format!("column percentages sum to {}", pct(bp_sum))
        };
        notes.push(format!("{what}: scaled down together to fit"));
        return w;
    }
    notes.push(
        "column widths cannot be scaled to fit (a column would be under one unit): equal columns"
            .into(),
    );
    raws.iter().map(|_| ir::ColWidth::Auto).collect()
}

fn plain(r: &Raw) -> ir::ColWidth {
    match r {
        Raw::Bp(b) => ir::ColWidth::Percent(u32::try_from(*b).unwrap_or(u32::MAX)),
        Raw::Fixed(e) => ir::ColWidth::Fixed(Emu::from_raw(i64::try_from(*e).unwrap_or(i64::MAX))),
    }
}

/// Width of the table as written: percentages of `content`, rounded down, plus points.
fn total_width(raws: &[Raw], content: i128) -> i128 {
    raws.iter().fold(0_i128, |a, r| {
        a.saturating_add(match r {
            Raw::Bp(b) => mul_div(content, i128::from(*b), i128::from(FULL)).unwrap_or(0),
            Raw::Fixed(e) => *e,
        })
    })
}

/// Every column scaled by `content / total`, each rounded down; `None` when one would be empty
/// or the result still does not fit.
fn scale_all(raws: &[Raw], content: i128, total: i128) -> Option<Vec<ir::ColWidth>> {
    let mut out = Vec::with_capacity(raws.len());
    for r in raws {
        out.push(match r {
            Raw::Bp(b) => {
                let bp = mul_div(i128::from(*b), content, total)?;
                ir::ColWidth::Percent(u32::try_from(bp).ok().filter(|v| *v >= 1)?)
            }
            Raw::Fixed(e) => {
                let w = mul_div(*e, content, total)?;
                ir::ColWidth::Fixed(Emu::from_raw(i64::try_from(w).ok().filter(|v| *v >= 1)?))
            }
        });
    }
    let sum = out.iter().fold(0_i128, |a, w| {
        a.saturating_add(match w {
            ir::ColWidth::Percent(b) => {
                mul_div(content, i128::from(*b), i128::from(FULL)).unwrap_or(0)
            }
            ir::ColWidth::Fixed(e) => i128::from(e.raw()),
            ir::ColWidth::Auto => 0,
        })
    });
    (sum <= content).then_some(out)
}

/// Percentages scaled to at most 100 % by largest remainder; `None` with more columns than units.
fn scale_percent(raws: &[Raw], sum: u64) -> Option<Vec<ir::ColWidth>> {
    let bps: Vec<u64> = raws
        .iter()
        .map(|r| if let Raw::Bp(b) = r { *b } else { 0 })
        .collect();
    if u64::try_from(bps.len()).ok()? > FULL {
        return None;
    }
    // Floor each share of 100 % (at least one hundredth), remembering the remainders.
    let mut f: Vec<u64> = Vec::with_capacity(bps.len());
    let mut rem: Vec<u64> = Vec::with_capacity(bps.len());
    for b in &bps {
        let n = b.saturating_mul(FULL);
        f.push(n.checked_div(sum)?.max(1));
        rem.push(n.checked_rem(sum)?);
    }
    let total: u64 = f.iter().fold(0, |a, v| a.saturating_add(*v));
    if total < FULL {
        // Largest remainders first, the lower column on a tie, one extra unit each.
        let mut order: Vec<usize> = (0..f.len()).collect();
        order.sort_by(|a, b| rem.get(*b).cmp(&rem.get(*a)).then(a.cmp(b)));
        let mut left = FULL.saturating_sub(total);
        for i in order {
            if left == 0 {
                break;
            }
            if let Some(v) = f.get_mut(i) {
                *v = v.saturating_add(1);
                left = left.saturating_sub(1);
            }
        }
    } else if total > FULL {
        // Columns held at the 0.01 % minimum overshoot: take the excess off the widest columns.
        let mut order: Vec<usize> = (0..f.len()).collect();
        order.sort_by(|a, b| f.get(*b).cmp(&f.get(*a)).then(a.cmp(b)));
        let mut over = total.saturating_sub(FULL);
        while over > 0 {
            let before = over;
            for i in &order {
                if over == 0 {
                    break;
                }
                if let Some(v) = f.get_mut(*i).filter(|v| **v > 1) {
                    *v = v.saturating_sub(1);
                    over = over.saturating_sub(1);
                }
            }
            if over == before {
                return None;
            }
        }
    }
    Some(
        f.into_iter()
            .map(|v| ir::ColWidth::Percent(u32::try_from(v).unwrap_or(u32::MAX)))
            .collect(),
    )
}

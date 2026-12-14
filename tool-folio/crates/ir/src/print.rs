// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Print setup of a worksheet and the date serial of a date cell (tasks F6.5).
//!
//! Print setup is typed so that an author never writes an `_xlnm.` defined name (REQ-053
//! forbids that prefix): the XLSX writer derives the print-area and print-titles names from the
//! fields here. Margins are in thousandths of an inch, so the IR keeps no float.

use crate::model::Range;
use crate::validate::valid_date;
use tool_folio_core::{FolioError, Result};

/// Page orientation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    /// Taller than wide.
    Portrait,
    /// Wider than tall.
    Landscape,
}

/// Paper size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paper {
    /// US Letter, 8.5 by 11 inches.
    Letter,
    /// ISO A4, 210 by 297 millimetres.
    A4,
}

/// Fit the printed sheet to a number of pages. `0` on a side means as many as needed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FitToPages {
    /// Pages across, 0 to [`MAX_FIT_PAGES`].
    pub width: u16,
    /// Pages down, 0 to [`MAX_FIT_PAGES`].
    pub height: u16,
}

impl Default for FitToPages {
    /// One page wide and one page tall.
    fn default() -> Self {
        Self {
            width: 1,
            height: 1,
        }
    }
}

/// Page margins in thousandths of an inch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageMargins {
    /// Left margin.
    pub left: u32,
    /// Right margin.
    pub right: u32,
    /// Top margin.
    pub top: u32,
    /// Bottom margin.
    pub bottom: u32,
    /// Distance from the top edge to the header.
    pub header: u32,
    /// Distance from the bottom edge to the footer.
    pub footer: u32,
}

impl Default for PageMargins {
    /// The worksheet default: 0.7, 0.7, 0.75, 0.75, 0.3 and 0.3 inches.
    fn default() -> Self {
        Self {
            left: 700,
            right: 700,
            top: 750,
            bottom: 750,
            header: 300,
            footer: 300,
        }
    }
}

/// A run of whole rows, 0-based.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowSpan {
    /// First row.
    pub first: u32,
    /// Rows covered, at least 1.
    pub count: u32,
}

/// How a sheet prints. The default (every field unset) writes nothing beyond the worksheet
/// default page margins, so a sheet that sets none of it renders to the same bytes as before.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrintSetup {
    /// Page orientation; `None` leaves the printer default.
    pub orientation: Option<Orientation>,
    /// Fit to pages; `None` prints at full size. Exclusive with [`crate::Sheet::landscape_fit_width`].
    pub fit: Option<FitToPages>,
    /// The cells that print (written as the sheet's print-area name).
    pub area: Option<Range>,
    /// Rows repeated at the top of every printed page (written as the print-titles name).
    pub title_rows: Option<RowSpan>,
    /// Centre the printed cells between the left and right margins.
    pub centre_horizontally: bool,
    /// Page margins; `None` keeps the worksheet default.
    pub margins: Option<PageMargins>,
    /// Paper size; `None` leaves the printer default.
    pub paper: Option<Paper>,
}

/// The most pages a fit may name on one side.
pub const MAX_FIT_PAGES: u16 = 32_767;
/// The largest single margin or header or footer distance, in thousandths of an inch.
pub const MAX_MARGIN_MILLIINCH: u32 = 4_000;
/// Left plus right margin may not reach this width (the narrowest paper is 8.27 inches wide).
pub const MAX_SIDE_MARGINS_MILLIINCH: u32 = 6_000;
/// Top plus bottom margin may not reach this height (the shortest paper is 11 inches tall).
pub const MAX_VERTICAL_MARGINS_MILLIINCH: u32 = 8_000;

impl PrintSetup {
    /// True when no field is set.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Check the setup against a sheet of `rows` rows and `columns` columns.
    ///
    /// # Errors
    /// `Invalid` for a fit past [`MAX_FIT_PAGES`] or of 0 by 0, a print area or title rows outside
    /// the sheet, or margins past the bounds above.
    pub(crate) fn check(&self, rows: u32, columns: u32) -> Result<()> {
        if let Some(f) = self.fit {
            let bad = f.width > MAX_FIT_PAGES
                || f.height > MAX_FIT_PAGES
                || (f.width == 0 && f.height == 0);
            if bad {
                return Err(FolioError::Invalid("print fit-to-pages is out of range"));
            }
        }
        if let Some(a) = &self.area {
            let fits = a.rows >= 1
                && a.cols >= 1
                && a.row.checked_add(a.rows).is_some_and(|e| e <= rows)
                && a.col.checked_add(a.cols).is_some_and(|e| e <= columns);
            if !fits {
                return Err(FolioError::Invalid("print area is outside the sheet"));
            }
        }
        if let Some(t) = &self.title_rows {
            if t.count < 1 || t.first.checked_add(t.count).is_none_or(|e| e > rows) {
                return Err(FolioError::Invalid(
                    "print title rows are outside the sheet",
                ));
            }
        }
        if let Some(m) = &self.margins {
            check_margins(m)?;
        }
        Ok(())
    }
}

fn check_margins(m: &PageMargins) -> Result<()> {
    let each = [m.left, m.right, m.top, m.bottom, m.header, m.footer]
        .iter()
        .all(|v| *v <= MAX_MARGIN_MILLIINCH);
    // Each term is at most 4000, so the sums cannot overflow.
    let sides = m.left.saturating_add(m.right) <= MAX_SIDE_MARGINS_MILLIINCH;
    let vertical = m.top.saturating_add(m.bottom) <= MAX_VERTICAL_MARGINS_MILLIINCH;
    if each && sides && vertical {
        Ok(())
    } else {
        Err(FolioError::Invalid("page margins are out of range"))
    }
}

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y.saturating_sub(1) } else { y };
    let era = y.div_euclid(400);
    let yoe = y.saturating_sub(era.saturating_mul(400));
    let mp = (m.saturating_add(9)) % 12;
    let doy = (153_i64.saturating_mul(mp).saturating_add(2))
        .div_euclid(5)
        .saturating_add(d.saturating_sub(1));
    let doe = yoe
        .saturating_mul(365)
        .saturating_add(yoe / 4)
        .saturating_sub(yoe / 100)
        .saturating_add(doy);
    era.saturating_mul(146_097)
        .saturating_add(doe)
        .saturating_sub(719_468)
}

/// The Excel serial (1900 date system) of a `YYYY-MM-DD` date from 1900-01-01 to 9999-12-31,
/// or `None` for anything else, including a day that does not exist.
///
/// Serial 1 is 1900-01-01 and 1900-02-28 is 59. Excel counts a 1900-02-29 that never existed
/// (serial 60), which this rejects as a date; 1900-03-01 is 61, so from there a serial is the
/// number of days since 1899-12-30.
#[must_use]
pub fn excel_serial(date: &str) -> Option<u32> {
    if !valid_date(date) {
        return None;
    }
    let year: i64 = date.get(0..4)?.parse().ok()?;
    let month: i64 = date.get(5..7)?.parse().ok()?;
    let day: i64 = date.get(8..10)?.parse().ok()?;
    if year < 1900 {
        return None;
    }
    // 1899-12-30 is serial 0 in Excel's continuous count, which is right from 1900-03-01 on.
    let days = days_from_civil(year, month, day).saturating_sub(days_from_civil(1899, 12, 30));
    let serial = if year == 1900 && month <= 2 {
        days.saturating_sub(1)
    } else {
        days
    };
    u32::try_from(serial).ok().filter(|s| *s >= 1)
}

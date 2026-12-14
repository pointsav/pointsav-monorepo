// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! A column-ordered index over the sheets' rows, and the work budget.

use crate::num::Num;
use crate::parse::Area;
use crate::{CalcError, Value};
use tool_folio_ir::{excel_serial, CellValue, Sheet};

/// Total work of a run, against a ceiling.
#[derive(Debug)]
pub(crate) struct Work {
    used: u64,
    max: u64,
}

impl Work {
    pub(crate) fn new(max: u64) -> Self {
        Self { used: 0, max }
    }

    /// Spend `n` units; an error once the ceiling is passed.
    pub(crate) fn charge(&mut self, n: u64) -> Result<(), CalcError> {
        self.used = self.used.saturating_add(n);
        if self.used > self.max {
            return Err(CalcError::Limit("work"));
        }
        Ok(())
    }
}

/// One stored (non-empty) cell: column and value.
pub(crate) type Entry<'a> = (u32, &'a CellValue);

/// Non-empty cells of every sheet, row by row, each row sorted by column.
pub(crate) struct Grid<'a> {
    sheets: Vec<Vec<Vec<Entry<'a>>>>,
}

impl<'a> Grid<'a> {
    pub(crate) fn build(sheets: &'a [Sheet], work: &mut Work) -> Result<Grid<'a>, CalcError> {
        let mut out = Vec::with_capacity(sheets.len());
        for s in sheets {
            let mut rows = Vec::with_capacity(s.rows.len());
            for r in &s.rows {
                work.charge(
                    u64::try_from(r.cells.len())
                        .unwrap_or(u64::MAX)
                        .saturating_add(1),
                )?;
                let mut col = 0_u32;
                let mut entries = Vec::new();
                for c in &r.cells {
                    if !matches!(c.value, CellValue::Empty | CellValue::Blank(_)) {
                        entries.push((col, &c.value));
                    }
                    col = col.saturating_add(c.span.max(1));
                }
                rows.push(entries);
            }
            out.push(rows);
        }
        Ok(Grid { sheets: out })
    }

    fn row(&self, sheet: usize, row: u32) -> &[Entry<'a>] {
        self.sheets
            .get(sheet)
            .and_then(|s| s.get(usize::try_from(row).ok()?))
            .map_or(&[], Vec::as_slice)
    }

    /// The stored value at a cell, or `None` when it is empty or outside the stored rows.
    pub(crate) fn get(&self, sheet: usize, row: u32, col: u32) -> Option<&'a CellValue> {
        let r = self.row(sheet, row);
        let i = r.binary_search_by_key(&col, |e| e.0).ok()?;
        r.get(i).map(|e| e.1)
    }

    /// Stored cells inside `area`, row-major. Charges one unit per row visited and per cell.
    pub(crate) fn collect(
        &self,
        area: &Area,
        work: &mut Work,
        max_cells: usize,
    ) -> Result<Vec<(u32, u32, &'a CellValue)>, CalcError> {
        let stored_rows = self.sheets.get(area.sheet).map_or(0, Vec::len);
        let last = u32::try_from(stored_rows.saturating_sub(1)).unwrap_or(u32::MAX);
        let mut out = Vec::new();
        if stored_rows == 0 || area.r1 > last {
            return Ok(out);
        }
        for row in area.r1..=area.r2.min(last) {
            work.charge(1)?;
            let r = self.row(area.sheet, row);
            let from = r.partition_point(|e| e.0 < area.c1);
            for e in r.iter().skip(from).take_while(|e| e.0 <= area.c2) {
                work.charge(1)?;
                if out.len() >= max_cells {
                    return Err(CalcError::Limit("range cells"));
                }
                out.push((row, e.0, e.1));
            }
        }
        Ok(out)
    }
}

/// The evaluator's value for a stored cell. Dates are their Excel serial.
pub(crate) fn cell_value(c: &CellValue) -> Result<Value, CalcError> {
    Ok(match c {
        CellValue::Text(t) => Value::Text(t.clone()),
        CellValue::Number(n) => match Num::parse(n)? {
            Some(v) => Value::Number(v),
            None => return Err(CalcError::BadCell("number is not a plain decimal")),
        },
        CellValue::Bool(b) => Value::Bool(*b),
        CellValue::Date(d) => match excel_serial(d) {
            Some(s) => Value::Number(Num::from_i128(i128::from(s))),
            None => return Err(CalcError::BadCell("date outside Excel's range")),
        },
        CellValue::Empty | CellValue::Blank(_) => Value::Empty,
    })
}

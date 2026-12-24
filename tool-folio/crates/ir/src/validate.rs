// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! IR validation. Backends call [`validate`] first and may then assume every invariant here.

use crate::model::{
    Align, Block, Body, Cell, CellValue, Document, EdgeBand, EdgeSide, Heading, Image, Inline,
    Margins, Meta, PageSetup, Row, RowRole, Section, Sheet, Table,
};
use tool_folio_core::{Emu, FolioError, Limits, Result, EMU_PER_INCH, EMU_PER_POINT};

/// Deepest cell indentation level.
pub const MAX_CELL_INDENT: u8 = 8;

/// Tallest spacer block in points: 720, ten inches.
pub const MAX_SPACER_POINTS: i64 = 720;

/// Widest fill-in blank in points: 720, ten inches.
pub const MAX_BLANK_POINTS: i64 = 720;

/// Smallest text area, in points, that per-side margins may leave: 36 (half an inch) in each direction.
pub const MIN_TEXT_POINTS: i64 = 36;

/// Check a document against the IR invariants and the supplied limits.
///
/// # Errors
/// `Invalid` for a broken invariant (message names it), `Limit` when `limits` is exceeded.
pub fn validate(doc: &Document, limits: &Limits) -> Result<()> {
    check_meta(&doc.meta)?;
    let mut cells = 0_usize;
    match &doc.body {
        Body::Flow(sections) => {
            if sections.is_empty() {
                return Err(FolioError::Invalid("flow body has no sections"));
            }
            for s in sections {
                check_section(s, limits, &mut cells)?;
            }
        }
        Body::Workbook(sheets) => {
            if sheets.is_empty() {
                return Err(FolioError::Invalid("workbook has no sheets"));
            }
            if sheets.iter().all(|s| s.hidden) {
                return Err(FolioError::Invalid("workbook has no visible sheet"));
            }
            if sheets.first().is_some_and(|s| s.hidden) {
                return Err(FolioError::Invalid("the first sheet must not be hidden"));
            }
            for (i, s) in sheets.iter().enumerate() {
                check_sheet(s, limits, &mut cells)?;
                let dup = sheets
                    .iter()
                    .take(i)
                    .any(|p| p.name.to_lowercase() == s.name.to_lowercase());
                if dup {
                    return Err(FolioError::Invalid("duplicate sheet name"));
                }
                for n in &s.names {
                    let clash = sheets
                        .iter()
                        .take(i)
                        .flat_map(|p| &p.names)
                        .chain(s.names.iter().take_while(|m| !core::ptr::eq(*m, n)))
                        .any(|m| m.name.to_lowercase() == n.name.to_lowercase());
                    if clash {
                        return Err(FolioError::Invalid("duplicate defined name"));
                    }
                }
            }
        }
    }
    Ok(())
}

fn check_meta(m: &Meta) -> Result<()> {
    let lang_ok = !m.lang.is_empty()
        && m.lang.len() <= 35
        && m.lang
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if !lang_ok {
        return Err(FolioError::Invalid("lang must be a BCP 47 tag"));
    }
    if !valid_date(&m.date) {
        return Err(FolioError::Invalid("date must be YYYY-MM-DD"));
    }
    Ok(())
}

/// True for a calendar date written `YYYY-MM-DD`: a month from 1 to 12 and a day within the
/// month (Gregorian leap years: divisible by 4, except centuries not divisible by 400).
#[must_use]
pub fn valid_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    let shape = bytes.len() == 10
        && bytes.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        });
    if !shape {
        return false;
    }
    let num = |r: core::ops::Range<usize>| -> Option<u32> { text.get(r)?.parse().ok() };
    let (Some(year), Some(month), Some(day)) = (num(0..4), num(5..7), num(8..10)) else {
        return false;
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    year >= 1 && (1..=days).contains(&day)
}

/// Largest page side the writers accept, in EMU (200 inches).
const MAX_PAGE_SIDE: i64 = EMU_PER_INCH * 200;

fn check_page(s: &Section) -> Result<()> {
    let p = &s.page;
    let sides_ok = p.width > Emu::ZERO
        && p.height > Emu::ZERO
        && p.width.raw() <= MAX_PAGE_SIDE
        && p.height.raw() <= MAX_PAGE_SIDE;
    if !sides_ok {
        return Err(FolioError::Invalid("page size or margin out of range"));
    }
    if let Some(m) = &s.margins {
        return check_margins(m, p);
    }
    let twice = p.margin.checked_mul(2)?;
    if p.margin >= Emu::ZERO && twice < p.width && twice < p.height {
        Ok(())
    } else {
        Err(FolioError::Invalid("page size or margin out of range"))
    }
}

/// Per-side margins: each at least zero and no wider than the page, and the text area they leave at
/// least [`MIN_TEXT_POINTS`] wide and high.
fn check_margins(m: &Margins, p: &PageSetup) -> Result<()> {
    let min = Emu::from_raw(MIN_TEXT_POINTS.saturating_mul(EMU_PER_POINT));
    let sides = [m.top, m.right, m.bottom, m.left];
    if sides
        .iter()
        .any(|v| *v < Emu::ZERO || *v > p.width.max(p.height))
    {
        return Err(FolioError::Invalid("page margins out of range"));
    }
    if m.text_width(p.width)? < min || m.text_height(p.height)? < min {
        return Err(FolioError::Invalid(
            "page margins leave less than the minimum text area",
        ));
    }
    Ok(())
}

/// An edge band: a positive width no wider than the margin it sits in (both side margins for the
/// outer edge), a top at or below the top of the page and a positive height that ends on the page.
fn check_edge_band(s: &Section, band: &EdgeBand) -> Result<()> {
    let m = s.margins();
    let room = match band.side {
        EdgeSide::Right => m.right,
        EdgeSide::Left => m.left,
        EdgeSide::Outer => m.left.min(m.right),
    };
    if band.width <= Emu::ZERO || band.height <= Emu::ZERO || band.top < Emu::ZERO {
        return Err(FolioError::Invalid("edge band size out of range"));
    }
    if band.top.checked_add(band.height)? > s.page.height {
        return Err(FolioError::Invalid("edge band runs off the page"));
    }
    if band.width > room {
        return Err(FolioError::Invalid(
            "edge band is wider than the margin it sits in",
        ));
    }
    Ok(())
}

fn check_section(s: &Section, limits: &Limits, cells: &mut usize) -> Result<()> {
    check_page(s)?;
    if let Some(band) = &s.edge_band {
        check_edge_band(s, band)?;
    }
    let content = s.margins().text_width(s.page.width)?;
    for b in s
        .blocks
        .iter()
        .chain(&s.header)
        .chain(&s.footer)
        .chain(&s.first_header)
        .chain(s.first_footer.iter().flatten())
    {
        match b {
            Block::Heading(h) => {
                check_heading(h)?;
                check_inlines(&h.inlines)?;
            }
            Block::Para(p) => check_inlines(&p.inlines)?,
            Block::Slots(sl) => {
                for slot in [&sl.left, &sl.centre, &sl.right] {
                    check_inlines(slot)?;
                }
            }
            Block::Table(t) => check_table(t, limits, cells, content)?,
            Block::Image(i) => check_image(i, limits)?,
            Block::List(l) if l.items.is_empty() => {
                return Err(FolioError::Invalid("list has no items"));
            }
            Block::List(l) => {
                for item in &l.items {
                    check_inlines(item)?;
                }
            }
            Block::Spacer(h)
                if *h < Emu::ZERO || h.raw() > MAX_SPACER_POINTS.saturating_mul(EMU_PER_POINT) =>
            {
                return Err(FolioError::Invalid("spacer height out of range"));
            }
            Block::Field(_) | Block::Break(_) | Block::Spacer(_) | Block::Rule(_) => {}
        }
    }
    Ok(())
}

/// A width a fill-in blank may have: at least one point, at most [`MAX_BLANK_POINTS`].
fn check_blank(w: Emu) -> Result<()> {
    if w >= Emu::from_raw(EMU_PER_POINT)
        && w.raw() <= MAX_BLANK_POINTS.saturating_mul(EMU_PER_POINT)
    {
        Ok(())
    } else {
        Err(FolioError::Invalid("blank width out of range"))
    }
}

fn check_inlines(items: &[Inline]) -> Result<()> {
    for i in items {
        match i {
            Inline::Blank(w) => check_blank(*w)?,
            Inline::PageRef(name) if name.is_empty() => {
                return Err(FolioError::Invalid("page reference names no anchor"));
            }
            _ => {}
        }
    }
    Ok(())
}

fn check_heading(h: &Heading) -> Result<()> {
    if (1..=6).contains(&h.level) {
        Ok(())
    } else {
        Err(FolioError::Invalid("heading level must be 1 to 6"))
    }
}

fn check_image(i: &Image, limits: &Limits) -> Result<()> {
    if !i.decorative && i.alt_text.trim().is_empty() {
        return Err(FolioError::Invalid(
            "image needs alt text (or must be marked decorative)",
        ));
    }
    if i.alt_text.len() > limits.max_name_bytes().saturating_mul(8) {
        return Err(FolioError::Invalid("alt text too long"));
    }
    if i.data.is_empty() {
        return Err(FolioError::Invalid("image data is empty"));
    }
    for side in [i.width, i.height].into_iter().flatten() {
        if side <= Emu::ZERO || side.raw() > MAX_PAGE_SIDE {
            return Err(FolioError::Invalid("image size out of range"));
        }
    }
    if i.data.len() > limits.max_entry_bytes() {
        return Err(FolioError::Limit("image bytes"));
    }
    crate::image::image_info(i, limits).map(|_| ())
}

fn check_table(t: &Table, limits: &Limits, cells: &mut usize, content: Emu) -> Result<()> {
    check_grid(t.columns, &t.rows, limits, cells)?;
    // The widths must resolve against the width between the margins (this is also what layout and
    // the DOCX writer do, so a document that validates never fails to resolve there).
    crate::columns::check_floor(t, &crate::column_edges(t, content)?)?;
    let header = usize::try_from(t.repeat_header_rows).unwrap_or(usize::MAX);
    if header > t.rows.len() {
        return Err(FolioError::Invalid("more header rows than rows"));
    }
    if t.column_specs
        .iter()
        .any(|c| c.align == Some(Align::Justify))
    {
        return Err(FolioError::Invalid("justified text is for paragraphs"));
    }
    check_rules(t)
}

/// The rule columns of a table: `rules_from_col` is inside the grid and no cell of a row that
/// carries rules starts before it and ends after it, so the rule of every writer covers the same
/// cells (a DOCX border belongs to a whole cell).
fn check_rules(t: &Table) -> Result<()> {
    let Some(from) = t.rules_from_col else {
        return Ok(());
    };
    if from >= t.columns {
        return Err(FolioError::Invalid("rules_from_col is outside the table"));
    }
    for r in t
        .rows
        .iter()
        .filter(|r| matches!(r.role, RowRole::Subtotal | RowRole::Total))
    {
        let mut col = 0_u32;
        for c in &r.cells {
            let end = col.saturating_add(c.span);
            if col < from && end > from {
                return Err(FolioError::Invalid(
                    "a ruled row has a cell that spans the first rule column",
                ));
            }
            col = end;
        }
    }
    Ok(())
}

fn check_sheet(s: &Sheet, limits: &Limits, cells: &mut usize) -> Result<()> {
    // Excel counts UTF-16 units, forbids a leading or trailing apostrophe and reserves "History".
    let n = s.name.encode_utf16().count();
    let bad = s
        .name
        .chars()
        .any(|c| "[]:*?/\\".contains(c) || c.is_control())
        || s.name.starts_with('\'')
        || s.name.ends_with('\'')
        || s.name.eq_ignore_ascii_case("history");
    if n == 0 || n > 31 || bad {
        return Err(FolioError::Invalid("sheet name rule violated"));
    }
    check_grid(s.columns, &s.rows, limits, cells)?;
    crate::validate_sheet::check_extras(s, limits)?;
    let freeze = usize::try_from(s.freeze_rows).unwrap_or(usize::MAX);
    if freeze > s.rows.len() {
        return Err(FolioError::Invalid("more frozen rows than rows"));
    }
    Ok(())
}

/// Shared grid rule: spans are at least 1 and each row spans exactly `columns`.
fn check_grid(columns: u32, rows: &[Row], limits: &Limits, cells: &mut usize) -> Result<()> {
    if columns == 0 {
        return Err(FolioError::Invalid("grid has zero columns"));
    }
    for r in rows {
        let mut span_sum = 0_u64;
        for c in &r.cells {
            check_cell(c)?;
            span_sum = span_sum.saturating_add(u64::from(c.span));
        }
        if span_sum != u64::from(columns) {
            return Err(FolioError::Invalid("row spans do not equal column count"));
        }
        *cells = cells.saturating_add(r.cells.len());
        if *cells > limits.max_cells() {
            return Err(FolioError::Limit("cells"));
        }
    }
    Ok(())
}

fn check_cell(c: &Cell) -> Result<()> {
    if c.span == 0 {
        return Err(FolioError::Invalid("cell span is zero"));
    }
    if c.indent > MAX_CELL_INDENT {
        return Err(FolioError::Invalid("cell indent level is above 8"));
    }
    if c.align == Some(Align::Justify) {
        return Err(FolioError::Invalid("justified text is for paragraphs"));
    }
    match &c.value {
        CellValue::Number(n) if n.trim().is_empty() => Err(FolioError::Invalid(
            "number is empty; use CellValue::Empty for a blank cell",
        )),
        CellValue::Number(n) if !is_decimal(n) => {
            Err(FolioError::Invalid("number is not a plain decimal"))
        }
        CellValue::Date(d) if crate::print::excel_serial(d).is_none() => Err(FolioError::Invalid(
            "date is not a calendar date from 1900-01-01 to 9999-12-31",
        )),
        CellValue::Blank(w) => check_blank(*w),
        _ => Ok(()),
    }
}

/// `-?digits(.digits)?` with no exponent, sign other than a leading minus, or separators.
pub(crate) fn is_decimal(s: &str) -> bool {
    let body = s.strip_prefix('-').unwrap_or(s);
    let (int, frac) = match body.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (body, None),
    };
    let digits = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    // Excel keeps 15 significant digits; 40 characters is generous and keeps values finite.
    s.len() <= 40 && digits(int) && frac.is_none_or(digits)
}

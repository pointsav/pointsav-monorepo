// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Table writer (`w:tbl`). Every cell ends with a paragraph, as the schema requires.

use crate::ctx::Ctx;
use crate::direct::{self, Line, Look, ParaDirect};
use crate::format::{cell_borders, indent, run_props};
use crate::xml::escape_into;
use core::fmt::Write;
use tool_folio_core::{Emu, FolioError, Result, EMU_PER_TWIP};
use tool_folio_ir::{
    cell_align, column_edges, Align, Cell, CellValue, Pagination, Row, RowRole, Table,
};

/// Equal column widths over `total` twips; the remainder goes to the last column.
fn grid(total: i64, columns: u32) -> Result<Vec<i64>> {
    let n = i64::from(columns);
    let base = total
        .checked_div(n)
        .ok_or(FolioError::Invalid("zero columns"))?;
    let mut v = vec![base; usize::try_from(columns).map_err(|_| FolioError::Limit("columns"))?];
    let rem = total.saturating_sub(base.saturating_mul(n));
    if let Some(last) = v.last_mut() {
        *last = last.saturating_add(rem);
    }
    Ok(v)
}

/// Column widths in twips: the table's column specs resolved against the content width (each
/// edge rounded to a twip, so the widths add up to the right edge), else equal widths.
fn widths(t: &Table, cx: &Ctx) -> Result<Vec<i64>> {
    let edges = column_edges(t, cx.content_emu)?;
    if edges.is_empty() {
        return grid(cx.content_twips, t.columns);
    }
    let tw = |e: Emu| Emu::from_ratio(e.raw(), 1, EMU_PER_TWIP).map(Emu::raw);
    let mut out = Vec::with_capacity(t.column_specs.len());
    for pair in edges.windows(2) {
        if let [a, b] = pair {
            let w = tw(*b)?.saturating_sub(tw(*a)?);
            if w < 1 {
                return Err(FolioError::Invalid("table column rounds to zero twips"));
            }
            out.push(w);
        }
    }
    Ok(out)
}

pub(crate) fn table(out: &mut String, t: &Table, cx: &mut Ctx) -> Result<()> {
    let widths = widths(t, cx)?;
    let total: i64 = if t.column_specs.is_empty() {
        cx.content_twips
    } else {
        widths.iter().sum()
    };
    out.push_str("<w:tbl><w:tblPr><w:tblW w:w=\"");
    write!(out, "{total}").ok();
    out.push_str("\" w:type=\"dxa\"/><w:tblLayout w:type=\"fixed\"/>");
    // A themed table keeps the theme's padding above and below the text of each cell (the sides keep Word's default).
    if let Some(t) = cx.theme.as_ref() {
        let pad = crate::format::twips(t.cell_padding)?;
        if pad > 0 {
            write!(out, "<w:tblCellMar><w:top w:w=\"{pad}\" w:type=\"dxa\"/><w:bottom w:w=\"{pad}\" w:type=\"dxa\"/></w:tblCellMar>").ok();
        }
    }
    out.push_str("</w:tblPr><w:tblGrid>");
    for w in &widths {
        write!(out, "<w:gridCol w:w=\"{w}\"/>").ok();
    }
    out.push_str("</w:tblGrid>");
    let header = usize::try_from(t.repeat_header_rows).unwrap_or(usize::MAX);
    for (i, r) in t.rows.iter().enumerate() {
        row(out, (t, r), i < header, &widths, cx)?;
    }
    out.push_str("</w:tbl>");
    Ok(())
}

fn row(
    out: &mut String,
    (t, r): (&Table, &Row),
    header: bool,
    widths: &[i64],
    cx: &mut Ctx,
) -> Result<()> {
    let run_rpr = row_run_props(r, header, cx)?;
    let from = usize::try_from(t.rules_from_col.unwrap_or(0)).unwrap_or(0);
    out.push_str("<w:tr>");
    if header || !r.can_split {
        out.push_str("<w:trPr>");
        if !r.can_split {
            out.push_str("<w:cantSplit/>");
        }
        if header {
            out.push_str("<w:tblHeader/>");
        }
        out.push_str("</w:trPr>");
    }
    let mut col = 0_usize;
    for c in &r.cells {
        let span = usize::try_from(c.span).map_err(|_| FolioError::Limit("span"))?;
        let end = col.saturating_add(span);
        let w: i64 = widths.get(col..end).unwrap_or(&[]).iter().sum();
        let ruled = col >= from && matches!(r.role, RowRole::Subtotal | RowRole::Total);
        let look = CellLook {
            ruled: ruled.then_some(r.role == RowRole::Total),
            run_rpr: &run_rpr,
            direct: cell_look(r, header, c, cx),
        };
        cell(out, c, (w, cell_align(t, col, c)), look, cx)?;
        col = end;
    }
    out.push_str("</w:tr>");
    Ok(())
}

/// How the cell of a row with a role looks: whether it carries the rules (`Some(true)` for a total,
/// whose bottom border is double) and the run properties of the row's text style.
#[derive(Clone, Copy)]
struct CellLook<'a> {
    ruled: Option<bool>,
    run_rpr: &'a str,
    /// With direct formatting, the look of the cell's text.
    direct: Option<Look>,
}

/// With direct formatting, the look of a cell's text as layout sets it: the base text upright,
/// bold in a repeated header row, then the row role's style, then the cell role's.
fn cell_look(r: &Row, header: bool, c: &Cell, cx: &Ctx) -> Option<Look> {
    let t = direct::theme(cx)?;
    let base = Look {
        bold: header,
        italic: false,
        ..direct::base(cx)?
    };
    Some(
        base.with(t.row_styles.get(&r.role))
            .with(t.roles.get(&c.role)),
    )
}

/// The run properties of the cells of a row: with a theme, bold for a repeated header row (as
/// layout sets it) over the theme's style for the row's role (empty without a theme).
fn row_run_props(r: &Row, header: bool, cx: &Ctx) -> Result<String> {
    let Some(t) = cx.theme.as_ref() else {
        return Ok(String::new());
    };
    let mut style = t.row_styles.get(&r.role).copied().unwrap_or_default();
    style.bold |= header;
    run_props(&style, t.body_family, t.sans_font.as_deref())
}

fn cell(
    out: &mut String,
    c: &Cell,
    (width, align): (i64, Align),
    look: CellLook<'_>,
    cx: &mut Ctx,
) -> Result<()> {
    write!(out, "<w:tc><w:tcPr><w:tcW w:w=\"{width}\" w:type=\"dxa\"/>").ok();
    if c.span > 1 {
        write!(out, "<w:gridSpan w:val=\"{}\"/>", c.span).ok();
    }
    if let Some(total) = look.ruled {
        out.push_str(&cell_borders(total, &cx.rules())?);
    }
    out.push_str("</w:tcPr><w:p>");
    let style = if c.role.is_empty() {
        String::new()
    } else {
        cx.para_roles.insert(c.role.clone());
        cx.style_id('P', &c.role)
    };
    cell_ppr(out, c, (&style, align, look.direct), cx)?;
    let text = match &c.value {
        CellValue::Text(t) | CellValue::Number(t) | CellValue::Date(t) => t.as_str(),
        CellValue::Bool(true) => "TRUE",
        CellValue::Bool(false) => "FALSE",
        CellValue::Empty | CellValue::Blank(_) => "",
    };
    if let CellValue::Blank(w) = &c.value {
        crate::body::blank_runs(out, *w, cx, look.direct)?;
    } else if !text.is_empty() {
        out.push_str("<w:r>");
        if let Some(l) = look.direct {
            out.push_str(&direct::rpr_el(cx, l)?);
        } else if !look.run_rpr.is_empty() {
            write!(out, "<w:rPr>{}</w:rPr>", look.run_rpr).ok();
        }
        out.push_str("<w:t xml:space=\"preserve\">");
        escape_into(out, text)?;
        out.push_str("</w:t></w:r>");
    }
    out.push_str("</w:p></w:tc>");
    Ok(())
}

/// The `w:pPr` of a cell's paragraph: style, indent by the cell's indent level, alignment; with
/// direct formatting also no space before or after, the theme's line height and the mark's look.
fn cell_ppr(
    out: &mut String,
    c: &Cell,
    (style, align, look): (&str, Align, Option<Look>),
    cx: &Ctx,
) -> Result<()> {
    let step = cx.indent_step().checked_mul(i64::from(c.indent))?;
    if let (Some(l), Some(t)) = (look, direct::theme(cx)) {
        let d = ParaDirect {
            style,
            flow: Pagination::default(),
            keep_lines: false,
            num: None,
            tabs: "",
            before: Emu::ZERO,
            after: Emu::ZERO,
            line: Line::of(t, None, l.size)?,
            ind: (crate::format::twips(step)?, 0),
            align,
            mark: l,
        };
        out.push_str(&direct::ppr(cx, &d)?);
        return Ok(());
    }
    out.push_str("<w:pPr>");
    if !style.is_empty() {
        write!(out, "<w:pStyle w:val=\"{style}\"/>").ok();
    }
    if c.indent > 0 {
        out.push_str(&indent(step, Emu::ZERO)?);
    }
    match align {
        Align::Left | Align::Justify => {}
        Align::Right => out.push_str("<w:jc w:val=\"right\"/>"),
        Align::Center => out.push_str("<w:jc w:val=\"center\"/>"),
    }
    out.push_str("</w:pPr>");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::widths;
    use crate::ctx::Ctx;
    use tool_folio_core::{Emu, FolioError};
    use tool_folio_ir::{ColWidth, ColumnSpec, Table};

    // REQ: FOLIO-REQ-096
    #[test]
    fn a_column_that_rounds_to_zero_twips_is_an_error_even_without_validation() {
        // `render_docx` validates first (so validate's 3 pt floor stops such a table earlier);
        // this reaches the writer's own guard directly.
        let cx = Ctx {
            content_emu: Emu::from_raw(635 * 9360),
            content_twips: 9360,
            ..Ctx::default()
        };
        let spec = |width| ColumnSpec { width, align: None };
        let t = |specs: Vec<ColumnSpec>| Table {
            columns: u32::try_from(specs.len()).unwrap_or(0),
            column_specs: specs,
            repeat_header_rows: 0,
            rows: Vec::new(),
            rules_from_col: None,
        };
        let tiny = t(vec![
            spec(ColWidth::Fixed(Emu::from_raw(100))),
            spec(ColWidth::Auto),
        ]);
        assert_eq!(
            widths(&tiny, &cx),
            Err(FolioError::Invalid("table column rounds to zero twips"))
        );
        let ok = t(vec![
            spec(ColWidth::Fixed(Emu::from_raw(635 * 60))),
            spec(ColWidth::Auto),
        ]);
        assert_eq!(widths(&ok, &cx), Ok(vec![60, 9300]));
    }
}

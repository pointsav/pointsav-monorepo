// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Tables: header rows in `<thead>` (browsers repeat it on each printed page), column widths in
//! `<colgroup>`, column spans, cell alignment.

use crate::blocks::class_attr;
use crate::cx::Cx;
use crate::escape::esc;
use crate::out::Out;
use crate::units::{add, percent, pt};
use tool_folio_core::{Emu, Result};
use tool_folio_ir::{
    cell_align, column_edges, Align, Cell, CellValue, ColWidth, Row, RowRole, Table,
};

/// Write a table.
///
/// # Errors
/// `Invalid` when the column widths do not resolve, `Limit` at the output cap.
pub(crate) fn table(cx: &mut Cx<'_>, out: &mut Out, t: &Table) -> Result<()> {
    let (style, cols) = columns(cx, t)?;
    out.put(&format!("<table{style}>\n"))?;
    out.put(&cols)?;
    let head = usize::try_from(t.repeat_header_rows)
        .unwrap_or(usize::MAX)
        .min(t.rows.len());
    if head > 0 {
        out.put("<thead>\n")?;
        for r in t.rows.iter().take(head) {
            row(cx, out, t, r, true)?;
        }
        out.put("</thead>\n")?;
    }
    if t.rows.len() > head {
        out.put("<tbody>\n")?;
        for r in t.rows.iter().skip(head) {
            row(cx, out, t, r, false)?;
        }
        out.put("</tbody>\n")?;
    }
    out.put("</table>\n")
}

/// The `style` attribute of the table and its `<colgroup>`.
///
/// With no column specs the columns share the width equally (the stylesheet's fixed layout).
/// Percent widths stay percentages and fixed widths become points while there is an automatic
/// column to take up the slack or the percentages fill the table. Otherwise the table is
/// narrower than the text (IR rule 3 of `column_edges`), so every column is written in points
/// from the resolved edges and the table gets the sum as its width.
fn columns(cx: &Cx<'_>, t: &Table) -> Result<(String, String)> {
    if t.column_specs.is_empty() {
        return Ok((String::new(), String::new()));
    }
    let has_auto = t.column_specs.iter().any(|s| s.width == ColWidth::Auto);
    let total: u64 = t
        .column_specs
        .iter()
        .map(|s| match s.width {
            ColWidth::Percent(p) => u64::from(p),
            ColWidth::Auto | ColWidth::Fixed(_) => 0,
        })
        .sum();
    let all_percent = t
        .column_specs
        .iter()
        .all(|s| matches!(s.width, ColWidth::Percent(_)));
    let mut cols = String::from("<colgroup>\n");
    if has_auto || (all_percent && total == 10000) {
        for s in &t.column_specs {
            match s.width {
                ColWidth::Auto => cols.push_str("<col>\n"),
                ColWidth::Percent(p) => {
                    add(
                        &mut cols,
                        format_args!("<col style=\"width:{}\">\n", percent(p)),
                    );
                }
                ColWidth::Fixed(e) => add(
                    &mut cols,
                    format_args!("<col style=\"width:{}\">\n", pt(e)?),
                ),
            }
        }
        cols.push_str("</colgroup>\n");
        return Ok((String::new(), cols));
    }
    let edges = column_edges(t, cx.content)?;
    let mut prev = Emu::ZERO;
    for e in edges.iter().skip(1) {
        add(
            &mut cols,
            format_args!("<col style=\"width:{}\">\n", pt(e.checked_sub(prev)?)?),
        );
        prev = *e;
    }
    cols.push_str("</colgroup>\n");
    let style = format!(" style=\"width:{}\"", pt(prev)?);
    Ok((style, cols))
}

/// The class a row role gets (none for an ordinary row) and the classes of the cells it rules.
fn row_class(role: RowRole) -> Option<&'static str> {
    match role {
        RowRole::Body => None,
        RowRole::Opening => Some("rr-opening"),
        RowRole::Subtotal => Some("rr-subtotal"),
        RowRole::Total => Some("rr-total"),
        RowRole::Banner => Some("rr-banner"),
    }
}

fn row(cx: &mut Cx<'_>, out: &mut Out, t: &Table, r: &Row, header: bool) -> Result<()> {
    let mut classes: Vec<&str> = Vec::new();
    if !r.can_split {
        classes.push("nosplit");
    }
    if let Some(c) = row_class(r.role) {
        cx.used.row_roles.insert(r.role);
        classes.push(c);
    }
    if classes.is_empty() {
        out.put("<tr>")?;
    } else {
        out.put(&format!("<tr class=\"{}\">", classes.join(" ")))?;
    }
    let from = usize::try_from(t.rules_from_col.unwrap_or(0)).unwrap_or(0);
    let mut col = 0_usize;
    for c in &r.cells {
        let ruled = col >= from && matches!(r.role, RowRole::Subtotal | RowRole::Total);
        let look = Look {
            ruled: ruled.then_some(r.role == RowRole::Total),
        };
        cell(cx, out, (t, c), (col, header), look)?;
        col = col.saturating_add(usize::try_from(c.span).unwrap_or(usize::MAX));
    }
    out.put("</tr>\n")
}

/// Whether a cell carries the rules of its row: `Some(true)` for a total (double rule below too).
#[derive(Clone, Copy)]
struct Look {
    ruled: Option<bool>,
}

fn cell(
    cx: &mut Cx<'_>,
    out: &mut Out,
    (t, c): (&Table, &Cell),
    (col, head): (usize, bool),
    look: Look,
) -> Result<()> {
    let mut classes: Vec<String> = Vec::new();
    match cell_align(t, col, c) {
        Align::Left | Align::Justify => {}
        Align::Right => classes.push("right".to_string()),
        Align::Center => classes.push("center".to_string()),
    }
    classes.extend(cx.role_class(&c.role));
    if c.indent > 0 {
        cx.used.indents.insert(c.indent);
        classes.push(format!("ci-{}", c.indent));
    }
    if let Some(total) = look.ruled {
        cx.used.rule_above = true;
        classes.push("ru".to_string());
        if total {
            cx.used.rule_below = true;
            classes.push("rd".to_string());
        }
    }
    let span = if c.span > 1 {
        format!(" colspan=\"{}\"", c.span)
    } else {
        String::new()
    };
    let (tag, scope) = match (head, c.span > 1) {
        (false, _) => ("td", ""),
        (true, false) => ("th", " scope=\"col\""),
        (true, true) => ("th", " scope=\"colgroup\""),
    };
    out.put(&format!("<{tag}{scope}{span}{}>", class_attr(&classes)))?;
    match &c.value {
        CellValue::Text(s) | CellValue::Number(s) | CellValue::Date(s) => out.put(&esc(s))?,
        CellValue::Bool(b) => out.put(if *b { "true" } else { "false" })?,
        CellValue::Empty => {}
        CellValue::Blank(w) => crate::inline::blank(cx, out, *w)?,
    }
    out.put(&format!("</{tag}>"))
}

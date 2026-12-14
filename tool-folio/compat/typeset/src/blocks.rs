// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Block, table and span conversion.

use crate::columns::column_specs;
use crate::units::pt_to_emu;
use tool_folio_core::{Emu, FolioError, Result};
use tool_folio_ir as ir;
use tool_typeset::{Block, Cell, CellContent, RowKind, Span, Table};

fn role_para(role: &str, text: &str) -> ir::Block {
    ir::Block::Para(ir::Para {
        role: role.into(),
        inlines: vec![ir::Inline::Text(text.into())],
        pagination: ir::Pagination::default(),
        align: None,
    })
}

fn spans(s: &[Span]) -> Vec<ir::Inline> {
    s.iter()
        .map(|x| {
            if x.is_bold() {
                ir::Inline::Run {
                    role: "bold".into(),
                    text: x.text().into(),
                }
            } else {
                ir::Inline::Text(x.text().into())
            }
        })
        .collect()
}

/// Convert one block, appending to `out`.
pub(crate) fn convert_block(
    b: &Block,
    out: &mut Vec<ir::Block>,
    notes: &mut Vec<String>,
    content: Emu,
) -> Result<()> {
    match b {
        Block::Masthead {
            entity_name,
            statement_title,
            period_label,
        } => {
            out.push(role_para("masthead-entity", entity_name));
            out.push(role_para("masthead-title", statement_title));
            out.push(role_para("masthead-period", period_label));
        }
        Block::CoverTitle {
            entity_name,
            statement_title,
            period_label,
            currency_label,
        } => {
            out.push(role_para("cover-entity", entity_name));
            out.push(role_para("cover-title", statement_title));
            out.push(role_para("cover-period", period_label));
            out.push(role_para("cover-currency", currency_label));
        }
        Block::Heading { level, text } => out.push(ir::Block::Heading(ir::Heading {
            level: (*level).clamp(1, 6),
            inlines: vec![ir::Inline::Text(text.clone())],
            pagination: ir::Pagination::default(),
        })),
        Block::Para { spans: s, .. } => {
            notes.push("paragraph indent and spacing not carried".into());
            out.push(ir::Block::Para(ir::Para {
                role: "body".into(),
                inlines: spans(s),
                pagination: ir::Pagination::default(),
                align: None,
            }));
        }
        Block::Note(s) => out.push(ir::Block::Para(ir::Para {
            role: "note".into(),
            inlines: spans(s),
            pagination: ir::Pagination::default(),
            align: None,
        })),
        Block::Table(t) => out.push(ir::Block::Table(table(t, content, notes)?)),
        Block::Rule => out.push(role_para("rule", "")),
        Block::Spacer(pt) => out.push(ir::Block::Spacer(pt_to_emu(*pt)?)),
        Block::PageBreak => out.push(ir::Block::Break(ir::BreakKind::Page)),
        Block::Footer(t) => out.push(role_para("footer", t)),
        Block::Placeholder { kind, caption } => {
            out.push(role_para("placeholder", &format!("{kind}: {caption}")));
        }
        Block::Timeline(_) => {
            notes.push("timeline not converted (charts arrive in F8); placeholder emitted".into());
            out.push(role_para("placeholder", "timeline"));
        }
    }
    Ok(())
}

fn cell(c: &Cell, role: &str, notes: &mut Vec<String>) -> ir::Cell {
    let (value, base) = match &c.content {
        CellContent::Text(t) => (ir::CellValue::Text(t.clone()), role),
        CellContent::Figure(t) => (ir::CellValue::Text(t.clone()), "figure"),
        CellContent::Blank => (ir::CellValue::Empty, role),
    };
    let mut r = base.to_string();
    if c.bold {
        r.push_str(" bold");
    }
    if c.indent > ir::MAX_CELL_INDENT {
        notes.push(format!(
            "cell indent level {} capped at {}",
            c.indent,
            ir::MAX_CELL_INDENT
        ));
    }
    ir::Cell {
        value,
        span: u32::from(c.colspan.max(1)),
        role: r.trim().into(),
        align: None,
        indent: c.indent.min(ir::MAX_CELL_INDENT),
    }
}

fn row(
    cells: &[Cell],
    (role, kind): (&str, ir::RowRole),
    columns: u32,
    can_split: bool,
    notes: &mut Vec<String>,
) -> Result<ir::Row> {
    let mut out: Vec<ir::Cell> = cells.iter().map(|c| cell(c, role, notes)).collect();
    let sum = out.iter().fold(0_u32, |a, c| a.saturating_add(c.span));
    if sum > columns {
        return Err(FolioError::Malformed(
            "table row is wider than its column list",
        ));
    }
    for _ in sum..columns {
        out.push(ir::Cell {
            value: ir::CellValue::Empty,
            span: 1,
            role: String::new(),
            align: None,
            indent: 0,
        });
    }
    Ok(ir::Row {
        cells: out,
        can_split,
        role: kind,
    })
}

/// The role name a cell keeps (the theme styles by it) and the IR row role.
fn row_role(k: RowKind) -> (&'static str, ir::RowRole) {
    match k {
        RowKind::Data => ("data", ir::RowRole::Body),
        RowKind::Subtotal => ("subtotal", ir::RowRole::Subtotal),
        RowKind::Total => ("total", ir::RowRole::Total),
        RowKind::SectionBanner => ("banner", ir::RowRole::Banner),
    }
}

/// The IR needs the rules of a subtotal or total row to start at a cell boundary (a border belongs to a
/// whole cell), so a cell of such a row that spans the rule column `from` is split at it: the first
/// part keeps the value, role, alignment and indent and ends where the rules begin, the second is an
/// empty cell from there to the old end. One note per table says so.
fn split_at_rule_column(rows: &mut [ir::Row], from: u32, notes: &mut Vec<String>) {
    let mut split = false;
    for r in rows
        .iter_mut()
        .filter(|r| matches!(r.role, ir::RowRole::Subtotal | ir::RowRole::Total))
    {
        let mut out = Vec::with_capacity(r.cells.len().saturating_add(1));
        let mut col = 0_u32;
        for c in core::mem::take(&mut r.cells) {
            let end = col.saturating_add(c.span);
            if col < from && end > from {
                split = true;
                out.push(ir::Cell {
                    span: from.saturating_sub(col),
                    ..c.clone()
                });
                out.push(ir::Cell {
                    value: ir::CellValue::Empty,
                    span: end.saturating_sub(from),
                    role: String::new(),
                    align: None,
                    indent: 0,
                });
            } else {
                out.push(c);
            }
            col = end;
        }
        r.cells = out;
    }
    if split {
        notes.push("a subtotal or total cell that spanned the rule column was split at it".into());
    }
}

fn table(t: &Table, content: Emu, notes: &mut Vec<String>) -> Result<ir::Table> {
    let columns = u32::try_from(t.columns.len()).map_err(|_| FolioError::Limit("columns"))?;
    let mut rows = Vec::new();
    let mut header = 0_u32;
    for h in [&t.header, &t.subheader].into_iter().flatten() {
        rows.push(row(
            h,
            ("header", ir::RowRole::Body),
            columns,
            false,
            notes,
        )?);
        header = header.saturating_add(1);
    }
    for r in &t.rows {
        rows.push(row(
            &r.cells,
            row_role(r.kind),
            columns,
            !t.keep_together,
            notes,
        )?);
    }
    let rules_from_col = match t.rules_from_col {
        Some(k) => Some(
            u32::try_from(k).map_err(|_| FolioError::Invalid("rules_from_col is out of range"))?,
        ),
        None => None,
    };
    if let Some(from) = rules_from_col {
        split_at_rule_column(&mut rows, from, notes);
    }
    if t.continuation_label.is_some() {
        notes.push("continuation_label not carried".into());
    }
    Ok(ir::Table {
        columns,
        column_specs: column_specs(&t.columns, content, notes)?,
        repeat_header_rows: if t.repeat_header { header } else { 0 },
        rows,
        rules_from_col,
    })
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Canonical text form of an IR document. One line per node, text in `{:?}` escapes, so the
//! output is byte-stable and suits golden files and diffs.

use crate::model::{
    Align, Block, Body, Cell, CellValue, ColWidth, Document, FieldKind, Inline, Pagination, Row,
    RowRole, Section, Sheet, Table,
};
use core::fmt::Write;
use tool_folio_core::Emu;

/// Render a document as canonical text.
#[must_use]
pub fn dump(doc: &Document) -> String {
    let mut o = String::new();
    let m = &doc.meta;
    line(
        &mut o,
        0,
        format_args!(
            "document title={:?} author={:?} date={} lang={}",
            m.title, m.author, m.date, m.lang
        ),
    );
    match &doc.body {
        Body::Flow(sections) => sections.iter().for_each(|s| section(&mut o, s)),
        Body::Workbook(sheets) => sheets.iter().for_each(|s| sheet(&mut o, s)),
    }
    o
}

fn line(o: &mut String, depth: usize, args: core::fmt::Arguments<'_>) {
    for _ in 0..depth {
        o.push_str("  ");
    }
    o.write_fmt(args).ok();
    o.push('\n');
}

fn section(o: &mut String, s: &Section) {
    let p = &s.page;
    line(
        o,
        1,
        format_args!(
            "section width={} height={} margin={}",
            p.width.raw(),
            p.height.raw(),
            p.margin.raw()
        ),
    );
    if let Some(m) = &s.margins {
        line(
            o,
            2,
            format_args!(
                "margins top={} right={} bottom={} left={}",
                m.top.raw(),
                m.right.raw(),
                m.bottom.raw(),
                m.left.raw()
            ),
        );
    }
    edge_band_line(o, s);
    if s.different_first_page {
        line(o, 2, format_args!("different_first_page"));
    }
    if s.restart_page_numbers {
        line(o, 2, format_args!("restart_page_numbers"));
    }
    let first_footer = s.first_footer.clone().unwrap_or_default();
    if s.first_footer.is_some() && first_footer.is_empty() {
        line(o, 2, format_args!("first_footer (none)"));
    }
    for (label, v) in [
        ("header", &s.header),
        ("footer", &s.footer),
        ("first_header", &s.first_header),
        ("first_footer", &first_footer),
    ] {
        if !v.is_empty() {
            line(o, 2, format_args!("{label}"));
            for b in v {
                block(o, b);
            }
        }
    }
    for b in &s.blocks {
        block(o, b);
    }
}

fn block(o: &mut String, b: &Block) {
    match b {
        Block::Para(p) => line(
            o,
            2,
            format_args!(
                "para role={:?}{}{} [{}]",
                p.role,
                p.align
                    .map_or(String::new(), |a| format!(" align={}", align(a))),
                pag(p.pagination),
                inlines(&p.inlines)
            ),
        ),
        Block::Heading(h) => line(
            o,
            2,
            format_args!(
                "heading level={}{} [{}]",
                h.level,
                pag(h.pagination),
                inlines(&h.inlines)
            ),
        ),
        Block::List(l) => {
            line(
                o,
                2,
                format_args!("list numbering={} ordered={}", l.numbering, l.ordered),
            );
            for i in &l.items {
                line(o, 3, format_args!("item [{}]", inlines(i)));
            }
        }
        Block::Table(t) => table(o, t),
        Block::Image(i) => image(o, i),
        Block::Field(k) => line(o, 2, format_args!("field {}", field(*k))),
        Block::Break(k) => line(o, 2, format_args!("break {k:?}")),
        Block::Spacer(h) => line(o, 2, format_args!("spacer {}", h.raw())),
        Block::Rule(w) => line(o, 2, format_args!("rule {w:?}")),
        Block::Slots(s) => slots(o, s),
    }
}

fn image(o: &mut String, i: &crate::model::Image) {
    line(
        o,
        2,
        format_args!(
            "image format={:?} bytes={} width={:?} height={:?} decorative={} alt={:?}",
            i.format,
            i.data.len(),
            i.width.map(Emu::raw),
            i.height.map(Emu::raw),
            i.decorative,
            i.alt_text
        ),
    );
}

fn slots(o: &mut String, s: &crate::model::Slots) {
    line(
        o,
        2,
        format_args!(
            "slots role={:?} left=[{}] centre=[{}] right=[{}]",
            s.role,
            inlines(&s.left),
            inlines(&s.centre),
            inlines(&s.right)
        ),
    );
}

fn table(o: &mut String, t: &Table) {
    line(
        o,
        2,
        format_args!(
            "table columns={} repeat_header_rows={}{}",
            t.columns,
            t.repeat_header_rows,
            t.rules_from_col
                .map_or(String::new(), |k| format!(" rules_from_col={k}"))
        ),
    );
    for (i, c) in t.column_specs.iter().enumerate() {
        let w = match c.width {
            ColWidth::Auto => "auto".to_string(),
            ColWidth::Percent(bp) => format!("percent {bp}"),
            ColWidth::Fixed(e) => format!("fixed {}", e.raw()),
        };
        let a = c.align.map_or("content", align);
        line(o, 3, format_args!("column {i} width={w} align={a}"));
    }
    t.rows.iter().for_each(|r| row(o, 3, r));
}

fn sheet(o: &mut String, s: &Sheet) {
    line(
        o,
        1,
        format_args!(
            "sheet name={:?} columns={} freeze_rows={} freeze_cols={} widths={:?} landscape_fit_width={}",
            s.name, s.columns, s.freeze_rows, s.freeze_cols, s.col_widths, s.landscape_fit_width
        ),
    );
    if s.hidden {
        line(o, 2, format_args!("hidden"));
    }
    if !s.print.is_default() {
        line(o, 2, format_args!("print {:?}", s.print));
    }
    for n in &s.names {
        line(
            o,
            2,
            format_args!(
                "name {} row={} col={} rows={} cols={}",
                n.name, n.row, n.col, n.rows, n.cols
            ),
        );
    }
    for v in &s.validations {
        line(o, 2, format_args!("validation {:?} {:?}", v.range, v.kind));
    }
    for c in &s.cond_formats {
        line(
            o,
            2,
            format_args!(
                "condformat {:?} {:?} {} role={:?}",
                c.range, c.op, c.value, c.role
            ),
        );
    }
    for f in &s.formulas {
        line(
            o,
            2,
            format_args!("formula row={} col={} {:?}", f.row, f.col, f.text),
        );
    }
    for r in &s.rows {
        row(o, 2, r);
    }
}

fn row(o: &mut String, depth: usize, r: &Row) {
    let cells: Vec<String> = r.cells.iter().map(cell).collect();
    let role = match r.role {
        RowRole::Body => "",
        RowRole::Opening => " role=opening",
        RowRole::Subtotal => " role=subtotal",
        RowRole::Total => " role=total",
        RowRole::Banner => " role=banner",
    };
    line(
        o,
        depth,
        format_args!("row split={}{role} | {}", r.can_split, cells.join(" | ")),
    );
}

fn cell(c: &Cell) -> String {
    let v = match &c.value {
        CellValue::Text(t) => format!("text {t:?}"),
        CellValue::Number(n) => format!("num {n}"),
        CellValue::Bool(b) => format!("bool {b}"),
        CellValue::Date(d) => format!("date {d}"),
        CellValue::Empty => "empty".to_string(),
        CellValue::Blank(w) => format!("blank {}", w.raw()),
    };
    let a = c
        .align
        .map_or(String::new(), |a| format!(" align={}", align(a)));
    let ind = if c.indent > 0 {
        format!(" indent={}", c.indent)
    } else {
        String::new()
    };
    format!("{v} span={} role={:?}{a}{ind}", c.span, c.role)
}

fn align(a: Align) -> &'static str {
    match a {
        Align::Left => "left",
        Align::Right => "right",
        Align::Center => "center",
        Align::Justify => "justify",
    }
}

fn pag(p: Pagination) -> String {
    let mut s = String::new();
    if p.keep_with_next {
        s.push_str(" keep_with_next");
    }
    if p.widow_orphan {
        s.push_str(" widow_orphan");
    }
    if p.page_break_before {
        s.push_str(" page_break_before");
    }
    s
}

fn field(k: FieldKind) -> &'static str {
    match k {
        FieldKind::Page => "page",
        FieldKind::NumPages => "numpages",
        FieldKind::PartPages => "partpages",
        FieldKind::Toc => "toc",
    }
}

fn inlines(v: &[Inline]) -> String {
    let parts: Vec<String> = v
        .iter()
        .map(|i| match i {
            Inline::Text(t) => format!("t{t:?}"),
            Inline::Run { role, text } => format!("run({role:?}){text:?}"),
            Inline::Link { target, text } => format!("link({target:?}){text:?}"),
            Inline::Anchor(a) => format!("anchor{a:?}"),
            Inline::Highlight(t) => format!("hl{t:?}"),
            Inline::FieldRef(k) => format!("field:{}", field(*k)),
            Inline::Blank(w) => format!("blank{}", w.raw()),
            Inline::PageRef(a) => format!("pageref{a:?}"),
        })
        .collect();
    parts.join(" ")
}

/// A colour as `gray:<g>`, `rgb:<r>,<g>,<b>` or `cmyk:<c>,<m>,<y>,<k>`.
fn ink_text(ink: tool_folio_core::Ink) -> String {
    match ink {
        tool_folio_core::Ink::Gray(g) => format!("gray:{g}"),
        tool_folio_core::Ink::Rgb(r, g, b) => format!("rgb:{r},{g},{b}"),
        tool_folio_core::Ink::Cmyk(c, m, y, k) => format!("cmyk:{c},{m},{y},{k}"),
    }
}

/// The edge band line, only when the section has one.
fn edge_band_line(o: &mut String, s: &Section) {
    if let Some(b) = &s.edge_band {
        line(
            o,
            2,
            format_args!(
                "edge_band side={:?} width={} top={} height={} ink={}",
                b.side,
                b.width.raw(),
                b.top.raw(),
                b.height.raw(),
                ink_text(b.ink)
            ),
        );
    }
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Shared test helpers: document builders and an independent HTML structure checker.

#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]

use tool_folio_core::Emu;
use tool_folio_html::{render_html, RenderOptions};
use tool_folio_ir::{
    Block, Body, Cell, CellValue, Document, Inline, Meta, PageSetup, Pagination, Para, Row,
    Section, Table,
};
use tool_folio_layout::Theme;

pub(crate) fn meta() -> Meta {
    Meta {
        title: "Report".into(),
        author: "A. Author".into(),
        date: "2026-11-21".into(),
        lang: "en".into(),
    }
}

pub(crate) fn page() -> PageSetup {
    PageSetup {
        width: Emu::from_inches(8).unwrap(),
        height: Emu::from_inches(11).unwrap(),
        margin: Emu::from_inches(1).unwrap(),
    }
}

pub(crate) fn doc(blocks: Vec<Block>) -> Document {
    Document {
        meta: meta(),
        body: Body::Flow(vec![Section::new(page(), blocks)]),
    }
}

pub(crate) fn para(text: &str) -> Block {
    Block::Para(Para {
        role: String::new(),
        inlines: vec![Inline::Text(text.into())],
        pagination: Pagination::default(),
        align: None,
    })
}

pub(crate) fn text_cell(t: &str) -> Cell {
    Cell {
        value: CellValue::Text(t.into()),
        span: 1,
        role: String::new(),
        align: None,
        indent: 0,
    }
}

pub(crate) fn table(columns: u32, rows: Vec<Vec<Cell>>, header: u32) -> Table {
    Table {
        columns,
        column_specs: Vec::new(),
        repeat_header_rows: header,
        rows: rows
            .into_iter()
            .map(|cells| Row {
                cells,
                can_split: true,
                role: tool_folio_ir::RowRole::Body,
            })
            .collect(),
        rules_from_col: None,
    }
}

pub(crate) fn render(d: &Document) -> String {
    render_html(d, &Theme::standard(), &RenderOptions::default()).unwrap()
}

/// The text between `<main class="doc">` and `</main>`.
pub(crate) fn body_of(html: &str) -> &str {
    let start = html.find("<main class=\"doc\">\n").unwrap() + "<main class=\"doc\">\n".len();
    let end = html.find("</main>").unwrap();
    &html[start..end]
}

const CSP: &str = "default-src 'none'; img-src data:; style-src 'unsafe-inline'";
const VOID: [&str; 6] = ["meta", "br", "img", "col", "hr", "link"];

/// Check that tags nest and balance, attributes are double-quoted and hold no raw `<`, no
/// script, no event-handler attribute, and the text holds no stray `<`. An independent,
/// deliberately simple parser (the python `html.parser` check is run by hand as well).
pub(crate) fn check_structure(html: &str) -> Result<(), String> {
    let mut stack: Vec<String> = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find('<') {
        let text = &rest[..i];
        if text.contains('>')
            && !stack.is_empty()
            && stack.last().map(String::as_str) != Some("style")
        {
            return Err(format!("raw > in text: {text:?}"));
        }
        let after = &rest[i + 1..];
        if let Some(r) = after.strip_prefix("!doctype html>") {
            rest = r;
            continue;
        }
        let (tag, tail) = split_tag(after)?;
        rest = tail;
        if let Some(name) = tag.strip_prefix('/') {
            if stack.pop().as_deref() != Some(name) {
                return Err(format!("unbalanced </{name}>"));
            }
            continue;
        }
        let name: String = tag
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        if name.is_empty() {
            return Err(format!("bad tag {tag:?}"));
        }
        if name == "script" {
            return Err("script element".into());
        }
        check_attrs(&tag[name.len()..])?;
        if name == "style" {
            let end = rest.find("</style>").ok_or("unclosed style")?;
            if rest[..end].contains('<') {
                return Err("< in style".into());
            }
            rest = &rest[end + "</style>".len()..];
            continue;
        }
        if !VOID.contains(&name.as_str()) {
            stack.push(name);
        }
    }
    if stack.is_empty() {
        Ok(())
    } else {
        Err(format!("unclosed {stack:?}"))
    }
}

/// Split `name attr="v">tail` at the `>` that is outside quotes.
fn split_tag(after: &str) -> Result<(&str, &str), String> {
    let mut quoted = false;
    for (i, c) in after.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '<' if quoted => return Err("raw < in attribute".into()),
            '>' if !quoted => return Ok((&after[..i], &after[i + 1..])),
            _ => {}
        }
    }
    Err("unterminated tag".into())
}

/// Attributes: `name` or `name="value"`, separated by spaces, none an `on...` handler.
fn check_attrs(mut s: &str) -> Result<(), String> {
    loop {
        s = s.trim_start();
        if s.is_empty() {
            return Ok(());
        }
        let name: String = s
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == ':')
            .collect();
        if name.is_empty() {
            return Err(format!("bad attribute at {s:?}"));
        }
        if name.starts_with("on") || name == "srcdoc" {
            return Err(format!("event or srcdoc attribute {name}"));
        }
        s = &s[name.len()..];
        if let Some(r) = s.strip_prefix("=\"") {
            let end = r.find('"').ok_or("unterminated value")?;
            if r[..end].contains('<') || (r[..end].contains('\'') && &r[..end] != CSP) {
                return Err("unescaped character in value".into());
            }
            s = &r[end + 1..];
            if !(s.is_empty() || s.starts_with(' ')) {
                return Err(format!("no space after attribute {name}"));
            }
        } else if !(s.is_empty() || s.starts_with(' ')) {
            return Err(format!("unquoted value for {name}"));
        }
    }
}

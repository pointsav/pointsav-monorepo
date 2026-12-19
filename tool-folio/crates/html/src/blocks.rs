// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Block-level content: paragraphs, headings, lists, breaks, fields and the contents list.

use crate::cx::Cx;
use crate::escape::esc;
use crate::image::image;
use crate::inline::inlines;
use crate::out::Out;
use crate::table::table;
use tool_folio_core::{Emu, Result};
use tool_folio_ir::{
    Align, Block, BreakKind, FieldKind, Heading, List, Pagination, Para, RuleWeight, Slots,
};

/// Write `items` in order. Paragraphs of a boxed role that follow one another with the same left edge
/// are written inside one `<div class="bx">`, so they share one box as they do in PDF and DOCX.
///
/// # Errors
/// The errors of each block; `Limit` when the output cap is reached.
pub(crate) fn blocks(cx: &mut Cx<'_>, out: &mut Out, items: &[Block]) -> Result<()> {
    let mut skip = 0_usize;
    for (i, b) in items.iter().enumerate() {
        if skip > 0 {
            skip = skip.saturating_sub(1);
            continue;
        }
        let Some(x) = box_edge(cx, b) else {
            block(cx, out, b)?;
            continue;
        };
        let run = items
            .iter()
            .skip(i)
            .enumerate()
            .take_while(|(k, n)| box_edge(cx, n) == Some(x) && (*k == 0 || !breaks_page(n)))
            .count();
        cx.used.boxes.insert(x);
        let class = if x == 0 {
            "bx".to_string()
        } else {
            format!("bx bx-{x}")
        };
        out.put(&format!("<div class=\"{class}\">\n"))?;
        for n in items.iter().skip(i).take(run) {
            block(cx, out, n)?;
        }
        out.put("</div>\n")?;
        skip = run.saturating_sub(1);
    }
    Ok(())
}

/// The left edge, in EMU from the text area, of the box of a paragraph whose role is boxed.
fn box_edge(cx: &Cx<'_>, b: &Block) -> Option<i64> {
    let Block::Para(p) = b else { return None };
    let ps = cx.theme.roles.get(&p.role)?.para;
    ps.boxed.then(|| {
        ps.indent_left
            .raw()
            .saturating_add(ps.first_line.raw().min(0))
    })
}

fn breaks_page(b: &Block) -> bool {
    matches!(b, Block::Para(p) if p.pagination.page_break_before)
}

fn block(cx: &mut Cx<'_>, out: &mut Out, b: &Block) -> Result<()> {
    match b {
        Block::Para(p) => para(cx, out, p),
        Block::Heading(h) => heading(cx, out, h),
        Block::List(l) => list(cx, out, l),
        Block::Table(t) => table(cx, out, t),
        Block::Image(i) => image(cx, out, i),
        Block::Field(FieldKind::Toc) => toc(cx, out),
        Block::Field(FieldKind::Page | FieldKind::NumPages | FieldKind::PartPages) => Ok(()),
        Block::Spacer(h) => spacer(cx, out, *h),
        Block::Rule(w) => rule(cx, out, *w),
        Block::Slots(sl) => slots(cx, out, sl),
        Block::Break(BreakKind::Page) => {
            out.put("<div class=\"page-break\" aria-hidden=\"true\"></div>\n")
        }
        Block::Break(BreakKind::Line) => out.put("<br>\n"),
    }
}

/// The ` class="..."` attribute for `classes`, or nothing.
pub(crate) fn class_attr(classes: &[String]) -> String {
    if classes.is_empty() {
        String::new()
    } else {
        format!(" class=\"{}\"", classes.join(" "))
    }
}

/// The classes for a pagination hint: keep with next, break before.
fn pagination(p: Pagination) -> Vec<String> {
    let mut v = Vec::new();
    if p.keep_with_next {
        v.push("kwn".to_string());
    }
    if p.page_break_before {
        v.push("pbb".to_string());
    }
    v
}

/// A spacer: an empty block of its exact height (class `sp-<emu>`, defined in the stylesheet).
fn spacer(cx: &mut Cx<'_>, out: &mut Out, h: Emu) -> Result<()> {
    cx.used.spacers.insert(h.raw());
    out.put(&format!(
        "<div class=\"sp-{}\" aria-hidden=\"true\"></div>\n",
        h.raw()
    ))
}

/// A rule block: `<hr>` with the class of its weight (`hr-light`, `hr-medium`, `hr-heavy`; the stylesheet
/// gives each used weight its theme length and colour).
fn rule(cx: &mut Cx<'_>, out: &mut Out, w: RuleWeight) -> Result<()> {
    cx.used.hrules.insert(w);
    let name = match w {
        RuleWeight::Light => "light",
        RuleWeight::Medium => "medium",
        RuleWeight::Heavy => "heavy",
    };
    out.put(&format!("<hr class=\"hr-{name}\">\n"))
}

/// A line of slots: a flex row of three equal parts, set left, centred and right. All three parts are
/// written, so an empty one keeps the others where they belong.
fn slots(cx: &mut Cx<'_>, out: &mut Out, sl: &Slots) -> Result<()> {
    cx.used.slots = true;
    let class = cx
        .role_class(&sl.role)
        .map_or("sl".to_string(), |r| format!("sl {r}"));
    out.put(&format!("<div class=\"{class}\">"))?;
    for (part, items) in [("l", &sl.left), ("c", &sl.centre), ("r", &sl.right)] {
        out.put(&format!("<span class=\"sl-{part}\">"))?;
        inlines(cx, out, items)?;
        out.put("</span>")?;
    }
    out.put("</div>\n")
}

/// The class of a paragraph's own alignment (recorded so its CSS is written).
fn align_class(cx: &mut Cx<'_>, a: Align) -> String {
    let name = match a {
        Align::Left => "left",
        Align::Right => "right",
        Align::Center => "center",
        Align::Justify => "justify",
    };
    cx.used.aligns.insert(name);
    format!("al-{name}")
}

fn para(cx: &mut Cx<'_>, out: &mut Out, p: &Para) -> Result<()> {
    let mut classes: Vec<String> = cx.role_class(&p.role).into_iter().collect();
    classes.extend(pagination(p.pagination));
    if let Some(a) = p.align {
        classes.push(align_class(cx, a));
    }
    out.put(&format!("<p{}>", class_attr(&classes)))?;
    inlines(cx, out, &p.inlines)?;
    out.put("</p>\n")
}

/// A heading; one in a section body gets `id="h-N"` (N counts from 1), which the contents list
/// links to.
fn heading(cx: &mut Cx<'_>, out: &mut Out, h: &Heading) -> Result<()> {
    let level = h.level.clamp(1, 6);
    let id = if cx.in_body {
        cx.written = cx.written.saturating_add(1);
        format!(" id=\"h-{}\"", cx.written)
    } else {
        String::new()
    };
    out.put(&format!(
        "<h{level}{id}{}>",
        class_attr(&pagination(h.pagination))
    ))?;
    inlines(cx, out, &h.inlines)?;
    out.put(&format!("</h{level}>\n"))
}

fn list(cx: &mut Cx<'_>, out: &mut Out, l: &List) -> Result<()> {
    let tag = if l.ordered { "ol" } else { "ul" };
    out.put(&format!("<{tag}>\n"))?;
    for item in &l.items {
        out.put("<li>")?;
        inlines(cx, out, item)?;
        out.put("</li>\n")?;
    }
    out.put(&format!("</{tag}>\n"))
}

/// The contents list: a link to every body heading. Page numbers do not exist in HTML, so an
/// entry is its text only. A contents field outside a section body writes nothing.
fn toc(cx: &Cx<'_>, out: &mut Out) -> Result<()> {
    if !cx.in_body || cx.toc.is_empty() {
        return Ok(());
    }
    out.put("<nav class=\"toc\" aria-label=\"Contents\">\n<ol>\n")?;
    for (i, e) in cx.toc.iter().enumerate() {
        out.put(&format!(
            "<li class=\"toc-l{}\"><a href=\"#h-{}\">{}</a></li>\n",
            e.level.clamp(1, 6),
            i.saturating_add(1),
            esc(&e.text)
        ))?;
    }
    out.put("</ol>\n</nav>\n")
}

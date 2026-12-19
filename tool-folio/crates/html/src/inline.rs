// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Inline content: text, styled runs, links, anchors and highlights.

use crate::cx::Cx;
use crate::escape::{esc, href, is_external};
use crate::out::Out;
use tool_folio_core::Result;
use tool_folio_ir::Inline;

/// Write `items` into `out`. A page-number field has no meaning where there are no pages and a
/// table-of-contents field inside a paragraph has no place: both write nothing. A page reference
/// writes nothing either, and the plain text just before it loses its trailing white space, so a
/// lead-in such as `Tab 3 page ` does not end on a dangling space (the words stay: HTML has no
/// page numbers to put after them).
///
/// # Errors
/// `Invalid` for a link target outside the allow-list, `Limit` for output over the cap.
pub(crate) fn inlines(cx: &mut Cx<'_>, out: &mut Out, items: &[Inline]) -> Result<()> {
    for (i, item) in items.iter().enumerate() {
        match (item, items.get(i.saturating_add(1))) {
            (Inline::Text(t), Some(Inline::PageRef(_))) => out.put(&esc(t.trim_end()))?,
            _ => one(cx, out, item)?,
        }
    }
    Ok(())
}

fn one(cx: &mut Cx<'_>, out: &mut Out, item: &Inline) -> Result<()> {
    match item {
        Inline::Text(t) => out.put(&esc(t)),
        Inline::Run { role, text } => run(cx, out, role, text),
        Inline::Link { target, text } => {
            let h = href(target)?;
            let rel = if is_external(&h) {
                " rel=\"noopener noreferrer\""
            } else {
                ""
            };
            out.put(&format!("<a href=\"{}\"{rel}>{}</a>", esc(&h), esc(text)))
        }
        Inline::Anchor(name) => {
            let id = cx.anchor_id(name);
            out.put(&format!("<a id=\"{}\"></a>", esc(&id)))
        }
        Inline::Highlight(t) => out.put(&format!("<mark>{}</mark>", esc(t))),
        Inline::FieldRef(_) | Inline::PageRef(_) => Ok(()),
        Inline::Blank(w) => blank(cx, out, *w),
    }
}

/// A run: `<strong>` when the theme's role is bold, else `<span>`; plain text for a role the
/// theme does not define.
fn run(cx: &mut Cx<'_>, out: &mut Out, role: &str, text: &str) -> Result<()> {
    let bold = cx.theme.roles.get(role).is_some_and(|r| r.bold);
    let Some(class) = cx.role_class(role) else {
        return out.put(&esc(text));
    };
    let tag = if bold { "strong" } else { "span" };
    out.put(&format!("<{tag} class=\"{class}\">{}</{tag}>", esc(text)))
}

/// A fill-in blank: an empty inline box of the exact width with a rule under it (class `bl-<emu>`).
pub(crate) fn blank(cx: &mut Cx<'_>, out: &mut Out, w: tool_folio_core::Emu) -> Result<()> {
    cx.used.blanks.insert(w.raw());
    out.put(&format!("<span class=\"bl-{}\"></span>", w.raw()))
}

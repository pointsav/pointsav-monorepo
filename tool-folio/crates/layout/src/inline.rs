// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! IR inlines and cell values to styled segments.

use crate::ctx::Ctx;
use crate::headings::RESERVED_PREFIX;
use crate::text::Seg;
use crate::theme::Style;
use crate::tree::{NodeId, StructRole};
use tool_folio_core::{FolioError, Result};
use tool_folio_ir::{CellValue, FieldKind, Inline};

/// What the conversion of one paragraph needs besides the inlines.
pub(crate) struct InlineCx<'a> {
    pub(crate) ctx: &'a Ctx<'a>,
    /// Role of ordinary text.
    pub(crate) role: StructRole,
    /// The page number, when it is known now (headers and footers are laid out per page).
    pub(crate) label: Option<u32>,
}

/// Convert `inlines`; the `i`-th inline gets node `node.child(i)`.
///
/// # Errors
/// `Unsupported` for a table-of-contents field, `Invalid` for an empty anchor name.
pub(crate) fn segs_of(
    ic: &InlineCx<'_>,
    inlines: &[Inline],
    base: Style,
    node: NodeId,
) -> Result<Vec<Seg>> {
    let theme = ic.ctx.theme;
    let mut out = Vec::new();
    for (i, inl) in inlines.iter().enumerate() {
        let n = node.child(i);
        let plain = |t: &str, st: Style| Seg::plain(t.to_string(), st, n, ic.role);
        let seg = match inl {
            Inline::Text(t) => plain(t, base),
            Inline::Run { role, text } => plain(text, theme.apply(role, base)),
            Inline::Highlight(t) => Seg {
                highlight: true,
                ..plain(t, base)
            },
            Inline::Link { target, text } => Seg {
                link: Some(target.clone()),
                role: StructRole::Link,
                ..plain(
                    text,
                    Style {
                        ink: theme.link_ink,
                        ..base
                    },
                )
            },
            Inline::Anchor(name) => {
                if name.is_empty() {
                    return Err(FolioError::Invalid("anchor name is empty"));
                }
                if name.starts_with(RESERVED_PREFIX) {
                    return Err(FolioError::Invalid(
                        "anchor name uses the reserved prefix folio-toc-",
                    ));
                }
                Seg {
                    anchor: Some(name.clone()),
                    ..plain("", base)
                }
            }
            Inline::FieldRef(k) => field_seg(ic, *k, base, n)?,
            Inline::Blank(w) => Seg::blank(*w, base, n, StructRole::Artifact),
            Inline::PageRef(name) => page_ref_seg(ic, name, base, n),
        };
        out.push(seg);
    }
    Ok(out)
}

/// A page-number field as a segment.
pub(crate) fn field_seg(
    ic: &InlineCx<'_>,
    kind: FieldKind,
    base: Style,
    node: NodeId,
) -> Result<Seg> {
    let ctx = ic.ctx;
    match kind {
        FieldKind::NumPages => {
            ctx.mark_num_pages();
            Ok(Seg::plain(ctx.num_pages.to_string(), base, node, ic.role))
        }
        FieldKind::PartPages => {
            let section = node
                .path()
                .first()
                .map_or(0, |s| usize::try_from(*s).unwrap_or(usize::MAX));
            let total = ctx.part_pages(section);
            Ok(Seg::plain(total.to_string(), base, node, ic.role))
        }
        FieldKind::Page => {
            if let Some(l) = ic.label {
                return Ok(Seg::plain(l.to_string(), base, node, ic.role));
            }
            ctx.mark_page_field();
            let digits = ctx.num_pages.to_string().len();
            Ok(Seg {
                field_digits: digits,
                ..Seg::plain("0".to_string(), base, node, ic.role)
            })
        }
        FieldKind::Toc => Err(FolioError::Unsupported(
            "table of contents inside a paragraph",
        )),
    }
}

/// A page reference as a segment: the label of the anchor's page as the previous pass found it, or
/// `0` while it is not known yet (a later pass replaces it; an anchor that is never placed is an
/// error once the passes settle). Once the anchor is found the segment is also a link to it
/// (an internal link, in the style of the text around it, not drawn as a link), so a backend can
/// make the label clickable; the text, its width and so the layout are the same either way.
fn page_ref_seg(ic: &InlineCx<'_>, name: &str, base: Style, node: NodeId) -> Seg {
    let found = ic.ctx.anchor_page(name);
    let seg = Seg::plain(found.unwrap_or(0).to_string(), base, node, ic.role);
    if found.is_some() {
        return Seg {
            link: Some(format!("#{name}")),
            role: StructRole::Link,
            ..seg
        };
    }
    seg
}

/// The text of a table cell as one segment.
pub(crate) fn cell_segs(
    value: &CellValue,
    base: Style,
    node: NodeId,
    role: StructRole,
) -> Vec<Seg> {
    let text = match value {
        CellValue::Text(s) | CellValue::Number(s) | CellValue::Date(s) => s.clone(),
        CellValue::Bool(b) => b.to_string(),
        CellValue::Empty => String::new(),
        CellValue::Blank(w) => return vec![Seg::blank(*w, base, node, StructRole::Artifact)],
    };
    vec![Seg::plain(text, base, node, role)]
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Lists: item paragraphs reference `word/numbering.xml` through `w:numPr`.

use crate::body::inlines;
use crate::ctx::Ctx;
use crate::direct::{self, Line, ParaDirect};
use crate::format::twips;
use core::fmt::Write;
use tool_folio_core::{Emu, FolioError, Limits, Result};
use tool_folio_ir::{Align, Inline, List, Pagination};
use tool_folio_layout::{Face, Family, FontSlot, Fonts, Theme};

pub(crate) fn list(out: &mut String, l: &List, cx: &mut Ctx) -> Result<()> {
    let num_id = if let Some(i) = cx.nums.iter().position(|(n, _)| *n == l.numbering) {
        if cx.nums.get(i).is_some_and(|(_, ord)| *ord != l.ordered) {
            return Err(FolioError::Invalid(
                "one numbering id used for both ordered and bulleted lists",
            ));
        }
        i
    } else {
        cx.nums.push((l.numbering, l.ordered));
        cx.nums.len().saturating_sub(1)
    }
    .saturating_add(1);
    cx.used_list = true;
    let style = cx.list_id();
    let last = l.items.len().saturating_sub(1);
    if direct::theme(cx).is_some() && cx.list_faces.is_none() {
        // The bundled faces are trusted input: parsed under the default limits, so a caller's
        // tight limits do not refuse them.
        cx.list_faces = Some(Fonts::tinos(&Limits::default())?);
    }
    let indent = match (direct::theme(cx), direct::base(cx), &cx.list_faces) {
        (Some(t), Some(look), Some(f)) => Some(item_indent(t, f, l, look.size)?),
        _ => None,
    };
    for (i, item) in l.items.iter().enumerate() {
        out.push_str("<w:p>");
        cx.run_look = item_direct(out, item, (&style, num_id, i == last, indent), cx)?;
        if cx.run_look.is_none() {
            write!(
                out,
                "<w:pPr><w:pStyle w:val=\"{style}\"/><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"{num_id}\"/></w:numPr></w:pPr>"
            )
            .ok();
        }
        inlines(out, item, cx)?;
        cx.run_look = None;
        out.push_str("</w:p>");
    }
    Ok(())
}

/// The left indent of the items of `l` as layout sets it: the theme's list indent, widened to the
/// widest marker (`1.`, `2.`, ... or the bullet) plus the theme's marker gap. The markers are
/// measured in the regular face of `fonts` (the bundled Tinos, the metrics of Times New Roman,
/// the face Word is told to use) at `size`, each character rounded to whole EMU as layout rounds
/// it; a layout run with other faces widens only when its markers are wider.
///
/// # Errors
/// `Limit` on arithmetic overflow; the font's error for a malformed face.
fn item_indent(t: &Theme, fonts: &Fonts<'_>, l: &List, size: Emu) -> Result<Emu> {
    let slot = FontSlot {
        family: Family::Serif,
        bold: false,
        italic: false,
    };
    let Face::TrueType(f) = fonts.face(slot) else {
        return Ok(t.list_indent);
    };
    let per_em = i64::from(f.units_per_em());
    let width = |s: &str| -> Result<Emu> {
        s.chars().try_fold(Emu::ZERO, |w, c| {
            let g = f.glyph_for(c).unwrap_or(0);
            w.checked_add(Emu::from_ratio(
                i64::from(f.advance(g)?),
                size.raw(),
                per_em,
            )?)
        })
    };
    let mut widest = Emu::ZERO;
    if l.ordered {
        // One width per item: bounded by the item count the limits allow.
        for n in 1..=l.items.len() {
            widest = widest.max(width(&format!("{n}."))?);
        }
    } else {
        let bullet = if f.glyph_for('\u{2022}').is_some() {
            "\u{2022}"
        } else {
            "-"
        };
        widest = width(bullet)?;
    }
    Ok(t.list_indent.max(widest.checked_add(t.marker_gap)?))
}

/// With direct formatting, the `w:pPr` of a list item: the left indent layout uses (`indent`,
/// [`item_indent`]) with the marker hanging in it, the theme's space after an item (its
/// paragraph space after the last), widow control as layout keeps two lines together; returns
/// the look of its text.
fn item_direct(
    out: &mut String,
    item: &[Inline],
    (style, num_id, last, indent): (&str, usize, bool, Option<Emu>),
    cx: &Ctx,
) -> Result<Option<direct::Look>> {
    let (Some(t), Some(look), Some(indent)) = (direct::theme(cx), direct::base(cx), indent) else {
        return Ok(None);
    };
    let left = twips(indent)?;
    let d = ParaDirect {
        style,
        flow: Pagination {
            widow_orphan: true,
            ..Pagination::default()
        },
        keep_lines: false,
        num: Some(num_id),
        tabs: "",
        before: Emu::ZERO,
        after: if last {
            t.para_after
        } else {
            t.list_item_after
        },
        line: Line::of(t, None, direct::max_size(t, look, item))?,
        ind: (left, left.saturating_neg()),
        align: Align::Left,
        mark: look,
    };
    out.push_str(&direct::ppr(cx, &d)?);
    Ok(Some(look))
}

/// `word/numbering.xml`: abstract 0 is bulleted, abstract 1 is decimal; one `w:num` per list.
pub(crate) fn numbering_xml(nums: &[(u32, bool)]) -> String {
    use crate::package::{DECL, NS_W};
    let mut s = format!("{DECL}<w:numbering xmlns:w=\"{NS_W}\">");
    for (id, fmt, text) in [(0, "bullet", "\u{2022}"), (1, "decimal", "%1.")] {
        write!(
            s,
            "<w:abstractNum w:abstractNumId=\"{id}\"><w:multiLevelType w:val=\"singleLevel\"/><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"{fmt}\"/><w:lvlText w:val=\"{text}\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr></w:lvl></w:abstractNum>"
        )
        .ok();
    }
    for (i, (_, ordered)) in nums.iter().enumerate() {
        let abs = u8::from(*ordered);
        write!(
            s,
            "<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"{abs}\"/><w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"1\"/></w:lvlOverride></w:num>",
            i.saturating_add(1)
        )
        .ok();
    }
    s.push_str("</w:numbering>");
    s
}

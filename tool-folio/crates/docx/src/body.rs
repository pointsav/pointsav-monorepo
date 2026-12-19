// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Block and inline writers.

use crate::ctx::{check_bookmark, check_target, style_id, Ctx};
use crate::format::{border, jc, twips};
use crate::xml::escape_into;
use core::fmt::Write;
use tool_folio_core::{Emu, FolioError, Result, EMU_PER_TWIP};
use tool_folio_ir::{
    Align, Block, BreakKind, FieldKind, Heading, Inline, Pagination, Para, RuleWeight, Slots,
};

/// Write one block. Lists, tables and images are not written yet (F3.3, F3.5).
pub(crate) fn block(out: &mut String, b: &Block, cx: &mut Ctx) -> Result<()> {
    match b {
        Block::Para(p) => para(out, p, cx),
        Block::Heading(h) => heading(out, h, cx),
        Block::Break(BreakKind::Page) => {
            out.push_str("<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>");
            Ok(())
        }
        Block::Break(BreakKind::Line) => {
            out.push_str("<w:p><w:r><w:br/></w:r></w:p>");
            Ok(())
        }
        Block::Field(k) => {
            out.push_str("<w:p>");
            field(out, *k);
            out.push_str("</w:p>");
            Ok(())
        }
        Block::Spacer(h) => spacer(out, *h),
        Block::List(l) => crate::list::list(out, l, cx),
        Block::Table(t) => crate::table::table(out, t, cx),
        Block::Image(i) => crate::image::image(out, i, cx),
        Block::Rule(w) => rule(out, *w, cx),
        Block::Slots(sl) => slots(out, sl, cx),
    }
}

/// A rule: an empty paragraph one point tall whose bottom border is the rule (its weight and colour
/// from the theme), followed by the theme's paragraph space.
fn rule(out: &mut String, w: RuleWeight, cx: &Ctx) -> Result<()> {
    let rules = cx.chrome_rules();
    let edge = border("bottom", "single", rules.weight(w), rules.ink)?;
    write!(
        out,
        "<w:p><w:pPr><w:pBdr>{edge}</w:pBdr><w:spacing w:before=\"0\" w:after=\"{}\" w:line=\"20\" w:lineRule=\"exact\"/><w:rPr><w:sz w:val=\"2\"/></w:rPr></w:pPr></w:p>",
        twips(cx.rule_after())?
    )
    .ok();
    Ok(())
}

/// A line of three slots: one paragraph with a centre tab at half the content width and a right tab at
/// its end, the slots separated by tabs (a tab is written only when something follows it).
fn slots(out: &mut String, sl: &Slots, cx: &mut Ctx) -> Result<()> {
    out.push_str("<w:p><w:pPr>");
    if !sl.role.is_empty() {
        cx.para_roles.insert(sl.role.clone());
        write!(out, "<w:pStyle w:val=\"{}\"/>", style_id('P', &sl.role)).ok();
    }
    let half = cx.content_twips.checked_div(2).unwrap_or(0);
    write!(
        out,
        "<w:tabs><w:tab w:val=\"center\" w:pos=\"{half}\"/><w:tab w:val=\"right\" w:pos=\"{}\"/></w:tabs></w:pPr>",
        cx.content_twips
    )
    .ok();
    inlines(out, &sl.left, cx)?;
    let more_right = !sl.right.is_empty();
    if !sl.centre.is_empty() || more_right {
        out.push_str("<w:r><w:tab/></w:r>");
        inlines(out, &sl.centre, cx)?;
    }
    if more_right {
        out.push_str("<w:r><w:tab/></w:r>");
        inlines(out, &sl.right, cx)?;
    }
    out.push_str("</w:p>");
    Ok(())
}

/// The runs of a fill-in blank `w` wide: non-breaking spaces, underlined and squeezed to a hundredth
/// of their width, each followed by character spacing that makes up the width in whole twips (at most
/// 64 characters, one for every two points or so; the rest of the width in a last one). The
/// natural width left is a hundredth of a space per character.
pub(crate) fn blank_runs(out: &mut String, w: Emu) -> Result<()> {
    let total = twips(w)?.max(1);
    let n = total
        .saturating_add(39)
        .checked_div(40)
        .unwrap_or(2)
        .clamp(2, 64);
    let each = total.checked_div(n).unwrap_or(1).max(1);
    let rest = total.saturating_sub(each.saturating_mul(n)).max(0);
    let run = |out: &mut String, count: i64, spacing: i64| {
        write!(out, "<w:r><w:rPr><w:spacing w:val=\"{spacing}\"/><w:w w:val=\"1\"/><w:u w:val=\"single\"/></w:rPr><w:t xml:space=\"preserve\">").ok();
        for _ in 0..count {
            out.push('\u{a0}');
        }
        out.push_str("</w:t></w:r>");
    };
    run(out, n, each);
    if rest > 0 {
        run(out, 1, rest);
    }
    Ok(())
}

/// A spacer: an empty paragraph whose line is exactly as tall as the spacer, with no spacing of
/// its own (nothing for a zero-height spacer).
fn spacer(out: &mut String, h: Emu) -> Result<()> {
    let twips = Emu::from_ratio(h.raw(), 1, EMU_PER_TWIP)?.raw();
    if twips > 0 {
        write!(
            out,
            "<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"{twips}\" w:lineRule=\"exact\"/></w:pPr></w:p>"
        )
        .ok();
    }
    Ok(())
}

fn ppr(out: &mut String, style: &str, p: Pagination, align: Option<Align>) {
    out.push_str("<w:pPr>");
    if !style.is_empty() {
        out.push_str("<w:pStyle w:val=\"");
        out.push_str(style);
        out.push_str("\"/>");
    }
    if p.keep_with_next {
        out.push_str("<w:keepNext/>");
    }
    if p.page_break_before {
        out.push_str("<w:pageBreakBefore/>");
    }
    // Word's default is widow control on; the IR default (false) means "no preference".
    if p.widow_orphan {
        out.push_str("<w:widowControl/>");
    }
    if let Some(a) = align {
        write!(out, "<w:jc w:val=\"{}\"/>", jc(a)).ok();
    }
    out.push_str("</w:pPr>");
}

fn para(out: &mut String, p: &Para, cx: &mut Ctx) -> Result<()> {
    let style = if p.role.is_empty() {
        String::new()
    } else {
        cx.para_roles.insert(p.role.clone());
        style_id('P', &p.role)
    };
    out.push_str("<w:p>");
    ppr(out, &style, p.pagination, p.align);
    inlines(out, &p.inlines, cx)?;
    out.push_str("</w:p>");
    Ok(())
}

fn heading(out: &mut String, h: &Heading, cx: &mut Ctx) -> Result<()> {
    out.push_str("<w:p>");
    ppr(out, &format!("Heading{}", h.level), h.pagination, None);
    inlines(out, &h.inlines, cx)?;
    out.push_str("</w:p>");
    Ok(())
}

pub(crate) fn inlines(out: &mut String, v: &[Inline], cx: &mut Ctx) -> Result<()> {
    for i in v {
        match i {
            Inline::Text(t) => run(out, "", t)?,
            Inline::Run { role, text } => {
                if role.is_empty() {
                    run(out, "", text)?;
                } else if role == "bold" {
                    run(out, "<w:b/>", text)?;
                } else {
                    cx.char_roles.insert(role.clone());
                    let rpr = format!("<w:rStyle w:val=\"{}\"/>", style_id('C', role));
                    run(out, &rpr, text)?;
                }
            }
            Inline::Highlight(t) => run(out, "<w:highlight w:val=\"yellow\"/>", t)?,
            Inline::Link { target, text } => link(out, target, text, cx)?,
            Inline::Anchor(name) => {
                check_bookmark(name)?;
                if cx.anchors.contains(name) {
                    return Err(FolioError::Invalid("duplicate anchor name"));
                }
                cx.anchors.push(name.clone());
                let id = cx.bookmark_id();
                write!(out, "<w:bookmarkStart w:id=\"{id}\" w:name=\"{name}\"/><w:bookmarkEnd w:id=\"{id}\"/>").ok();
            }
            Inline::FieldRef(k) => field(out, *k),
            Inline::PageRef(name) => page_ref(out, name, cx)?,
            Inline::Blank(w) => blank_runs(out, *w)?,
        }
    }
    Ok(())
}

/// A `PAGEREF` field to a bookmark, with a cached `1` until Word updates it. The bookmark must
/// exist, as for an internal link.
fn page_ref(out: &mut String, name: &str, cx: &mut Ctx) -> Result<()> {
    check_bookmark(name)?;
    cx.anchor_links.push(name.to_string());
    write!(
        out,
        "<w:fldSimple w:instr=\" PAGEREF {name} \\h \"><w:r><w:t>1</w:t></w:r></w:fldSimple>"
    )
    .ok();
    Ok(())
}

fn link(out: &mut String, target: &str, text: &str, cx: &mut Ctx) -> Result<()> {
    if let Some(anchor) = target.strip_prefix('#') {
        check_bookmark(anchor)?;
        cx.anchor_links.push(anchor.to_string());
        write!(out, "<w:hyperlink w:anchor=\"{anchor}\">").ok();
    } else {
        check_target(target)?;
        if cx.in_part {
            return Err(FolioError::Unsupported(
                "external links in headers and footers",
            ));
        }
        let id = cx.link_id(target);
        write!(out, "<w:hyperlink r:id=\"{id}\">").ok();
    }
    run(out, "<w:rStyle w:val=\"Hyperlink\"/>", text)?;
    out.push_str("</w:hyperlink>");
    Ok(())
}

/// One run; `\t` becomes `<w:tab/>` and `\n` becomes `<w:br/>`.
fn run(out: &mut String, rpr: &str, text: &str) -> Result<()> {
    // A bare CR or CRLF is a line break, as XML parsers would normalise it to one anyway.
    let text = &text.replace("\r\n", "\n").replace('\r', "\n");
    out.push_str("<w:r>");
    if !rpr.is_empty() {
        out.push_str("<w:rPr>");
        out.push_str(rpr);
        out.push_str("</w:rPr>");
    }
    let mut first = true;
    for piece in text.split_inclusive(['\t', '\n']) {
        let (body, sep) = match piece.char_indices().last() {
            Some((i, c @ ('\t' | '\n'))) => (piece.get(..i).unwrap_or(""), Some(c)),
            _ => (piece, None),
        };
        if !body.is_empty() {
            out.push_str("<w:t xml:space=\"preserve\">");
            escape_into(out, body)?;
            out.push_str("</w:t>");
        }
        match sep {
            Some('\t') => out.push_str("<w:tab/>"),
            Some(_) => out.push_str("<w:br/>"),
            None => {}
        }
        first = false;
    }
    if first {
        out.push_str("<w:t/>");
    }
    out.push_str("</w:r>");
    Ok(())
}

/// A complex-free simple field with a cached result, so viewers that skip updates show a value.
fn field(out: &mut String, k: FieldKind) {
    let (instr, cached) = match k {
        FieldKind::Page => (" PAGE ", "1"),
        FieldKind::NumPages => (" NUMPAGES ", "1"),
        FieldKind::PartPages => (" SECTIONPAGES ", "1"),
        FieldKind::Toc => (
            " TOC \\o &quot;1-3&quot; \\h ",
            "Update this field to build the table of contents.",
        ),
    };
    write!(
        out,
        "<w:fldSimple w:instr=\"{instr}\"><w:r><w:t>{cached}</w:t></w:r></w:fldSimple>"
    )
    .ok();
}

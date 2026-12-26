// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Block and inline writers.

use crate::ctx::{check_bookmark, check_target, Ctx};
use crate::direct::{self, Extra, Line, Look, ParaDirect};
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
        Block::Break(BreakKind::Page) => break_para(out, "<w:br w:type=\"page\"/>", cx),
        Block::Break(BreakKind::Line) => break_para(out, "<w:br/>", cx),
        Block::Field(k) => field_para(out, *k, cx),
        Block::Spacer(h) => spacer(out, *h),
        Block::List(l) => crate::list::list(out, l, cx),
        Block::Table(t) => crate::table::table(out, t, cx),
        Block::Image(i) => crate::image::image(out, i, cx),
        Block::Rule(w) => rule(out, *w, cx),
        Block::Slots(sl) => slots(out, sl, cx),
    }
}

/// A paragraph holding one break run; with direct formatting a plain paragraph of the base look.
fn break_para(out: &mut String, br: &str, cx: &Ctx) -> Result<()> {
    out.push_str("<w:p>");
    if let Some(look) = direct::base(cx) {
        out.push_str(&direct::plain_ppr(cx, look, Emu::ZERO)?);
        write!(out, "<w:r>{}{br}</w:r>", direct::rpr_el(cx, look)?).ok();
    } else {
        write!(out, "<w:r>{br}</w:r>").ok();
    }
    out.push_str("</w:p>");
    Ok(())
}

/// A paragraph holding one field; with direct formatting followed by the theme's paragraph space.
fn field_para(out: &mut String, k: FieldKind, cx: &Ctx) -> Result<()> {
    out.push_str("<w:p>");
    let mut rpr = String::new();
    if let (Some(look), Some(t)) = (direct::base(cx), direct::theme(cx)) {
        out.push_str(&direct::plain_ppr(cx, look, t.para_after)?);
        rpr = direct::rpr_el(cx, look)?;
    }
    field(out, k, &rpr, cx);
    out.push_str("</w:p>");
    Ok(())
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
    let style = if sl.role.is_empty() {
        String::new()
    } else {
        cx.para_roles.insert(sl.role.clone());
        cx.style_id('P', &sl.role)
    };
    let half = cx.content_twips.checked_div(2).unwrap_or(0);
    let tabs = format!(
        "<w:tabs><w:tab w:val=\"center\" w:pos=\"{half}\"/><w:tab w:val=\"right\" w:pos=\"{}\"/></w:tabs>",
        cx.content_twips
    );
    out.push_str("<w:p>");
    let look = slots_ppr(out, sl, (&style, &tabs), cx)?;
    let tab = match look {
        Some(l) => format!("<w:r>{}<w:tab/></w:r>", direct::rpr_el(cx, l)?),
        None => "<w:r><w:tab/></w:r>".to_string(),
    };
    cx.run_look = look;
    inlines(out, &sl.left, cx)?;
    let more_right = !sl.right.is_empty();
    if !sl.centre.is_empty() || more_right {
        out.push_str(&tab);
        inlines(out, &sl.centre, cx)?;
    }
    if more_right {
        out.push_str(&tab);
        inlines(out, &sl.right, cx)?;
    }
    cx.run_look = None;
    out.push_str("</w:p>");
    Ok(())
}

/// The `w:pPr` of a slots line; with direct formatting the role's spacing and line height and
/// the look of its runs, which is returned.
fn slots_ppr(
    out: &mut String,
    sl: &Slots,
    (style, tabs): (&str, &str),
    cx: &Ctx,
) -> Result<Option<Look>> {
    let (Some(t), Some(look)) = (direct::theme(cx), direct::role_look(cx, &sl.role)) else {
        out.push_str("<w:pPr>");
        if !style.is_empty() {
            write!(out, "<w:pStyle w:val=\"{style}\"/>").ok();
        }
        write!(out, "{tabs}</w:pPr>").ok();
        return Ok(None);
    };
    let ps = t.roles.get(&sl.role).map(|r| r.para).unwrap_or_default();
    let all = [&sl.left[..], &sl.centre[..], &sl.right[..]].concat();
    let d = ParaDirect {
        style,
        flow: Pagination {
            keep_with_next: ps.keep_with_next,
            ..Pagination::default()
        },
        keep_lines: false,
        num: None,
        tabs,
        before: ps.space_before.unwrap_or(Emu::ZERO),
        after: ps.space_after.unwrap_or(t.para_after),
        line: Line::of(t, ps.leading, direct::max_size(t, look, &all))?,
        ind: (0, 0),
        align: Align::Left,
        mark: look,
    };
    out.push_str(&direct::ppr(cx, &d)?);
    Ok(Some(look))
}

/// The runs of a fill-in blank `w` wide: non-breaking spaces, underlined and squeezed to a hundredth
/// of their width, each followed by character spacing that makes up the width in whole twips (at most
/// 64 characters, one for every two points or so; the rest of the width in a last one). The
/// natural width left is a hundredth of a space per character.
pub(crate) fn blank_runs(out: &mut String, w: Emu, cx: &Ctx, look: Option<Look>) -> Result<()> {
    let total = twips(w)?.max(1);
    let n = total
        .saturating_add(39)
        .checked_div(40)
        .unwrap_or(2)
        .clamp(2, 64);
    let each = total.checked_div(n).unwrap_or(1).max(1);
    let rest = total.saturating_sub(each.saturating_mul(n)).max(0);
    let run = |out: &mut String, count: i64, spacing: i64| -> Result<()> {
        match look {
            Some(l) => {
                let x = Extra {
                    blank: Some(spacing),
                    ..Extra::default()
                };
                write!(
                    out,
                    "<w:r><w:rPr>{}</w:rPr><w:t xml:space=\"preserve\">",
                    direct::rpr(cx, l, x)?
                )
                .ok();
            }
            None => {
                write!(out, "<w:r><w:rPr><w:spacing w:val=\"{spacing}\"/><w:w w:val=\"1\"/><w:u w:val=\"single\"/></w:rPr><w:t xml:space=\"preserve\">").ok();
            }
        }
        for _ in 0..count {
            out.push('\u{a0}');
        }
        out.push_str("</w:t></w:r>");
        Ok(())
    };
    run(out, n, each)?;
    if rest > 0 {
        run(out, 1, rest)?;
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
        cx.style_id('P', &p.role)
    };
    out.push_str("<w:p>");
    cx.run_look = para_direct(out, p, &style, cx)?;
    if cx.run_look.is_none() {
        ppr(out, &style, p.pagination, p.align);
    }
    inlines(out, &p.inlines, cx)?;
    cx.run_look = None;
    out.push_str("</w:p>");
    Ok(())
}

/// With direct formatting, the `w:pPr` of a paragraph as layout sets it (the role's alignment
/// unless the paragraph has its own, indents, spaces, line height, keep rules); returns the look
/// of its text, or `None` (nothing written) without direct formatting.
fn para_direct(out: &mut String, p: &Para, style: &str, cx: &Ctx) -> Result<Option<Look>> {
    let (Some(t), Some(look)) = (direct::theme(cx), direct::role_look(cx, &p.role)) else {
        return Ok(None);
    };
    let ps = t.roles.get(&p.role).map(|r| r.para).unwrap_or_default();
    let d = ParaDirect {
        style,
        flow: Pagination {
            keep_with_next: p.pagination.keep_with_next || ps.keep_with_next,
            ..p.pagination
        },
        keep_lines: ps.keep_lines,
        num: None,
        tabs: "",
        before: ps.space_before.unwrap_or(Emu::ZERO),
        after: ps.space_after.unwrap_or(t.para_after),
        line: Line::of(t, ps.leading, direct::max_size(t, look, &p.inlines))?,
        ind: (twips(ps.indent_left)?, twips(ps.first_line)?),
        align: p.align.or(ps.align).unwrap_or(Align::Left),
        mark: look,
    };
    out.push_str(&direct::ppr(cx, &d)?);
    Ok(Some(look))
}

fn heading(out: &mut String, h: &Heading, cx: &mut Ctx) -> Result<()> {
    let level = h.level.clamp(1, 6);
    cx.heading_levels |= 1_u8
        .checked_shl(u32::from(level.saturating_sub(1)))
        .unwrap_or(0);
    let style = if cx.opts.ts_only {
        cx.heading_id(level)
    } else {
        format!("Heading{}", h.level)
    };
    out.push_str("<w:p>");
    cx.run_look = heading_direct(out, h, &style, cx)?;
    if cx.run_look.is_none() {
        ppr(out, &style, h.pagination, None);
    }
    inlines(out, &h.inlines, cx)?;
    cx.run_look = None;
    out.push_str("</w:p>");
    Ok(())
}

/// With direct formatting, the `w:pPr` of a heading as layout sets it: bold at the level's size,
/// the theme's heading spaces, kept with the next block and kept together, left aligned.
fn heading_direct(out: &mut String, h: &Heading, style: &str, cx: &Ctx) -> Result<Option<Look>> {
    let (Some(t), Some(base)) = (direct::theme(cx), direct::base(cx)) else {
        return Ok(None);
    };
    let level = usize::from(h.level.clamp(1, 6));
    let size = t
        .heading_sizes
        .get(level.saturating_sub(1))
        .copied()
        .unwrap_or(t.body_size);
    let look = Look {
        bold: true,
        size,
        ..base
    };
    let d = ParaDirect {
        style,
        flow: Pagination {
            keep_with_next: true,
            ..h.pagination
        },
        keep_lines: true,
        num: None,
        tabs: "",
        before: t.heading_before,
        after: t.heading_after,
        line: Line::of(t, None, direct::max_size(t, look, &h.inlines))?,
        ind: (0, 0),
        align: Align::Left,
        mark: look,
    };
    out.push_str(&direct::ppr(cx, &d)?);
    Ok(Some(look))
}

/// The run properties (without `w:rPr`) of inline `i`: with direct formatting its look on top of
/// the paragraph's, with `style` and `highlight` beside it; otherwise `plain`.
fn run_props(cx: &Ctx, i: &Inline, x: Extra<'_>, plain: &str) -> Result<String> {
    match (cx.run_look, direct::theme(cx)) {
        (Some(base), Some(t)) => direct::rpr(cx, direct::inline_look(t, base, i), x),
        _ => Ok(plain.to_string()),
    }
}

pub(crate) fn inlines(out: &mut String, v: &[Inline], cx: &mut Ctx) -> Result<()> {
    for i in v {
        match i {
            Inline::Text(t) => run(out, &run_props(cx, i, Extra::default(), "")?, t)?,
            Inline::Run { role, text } => {
                if role.is_empty() {
                    run(out, &run_props(cx, i, Extra::default(), "")?, text)?;
                } else if role == "bold" {
                    run(out, &run_props(cx, i, Extra::default(), "<w:b/>")?, text)?;
                } else {
                    cx.char_roles.insert(role.clone());
                    let id = cx.style_id('C', role);
                    let plain = format!("<w:rStyle w:val=\"{id}\"/>");
                    let x = Extra {
                        style: Some(&id),
                        ..Extra::default()
                    };
                    run(out, &run_props(cx, i, x, &plain)?, text)?;
                }
            }
            Inline::Highlight(t) => {
                let x = Extra {
                    highlight: true,
                    ..Extra::default()
                };
                let rpr = run_props(cx, i, x, "<w:highlight w:val=\"yellow\"/>")?;
                run(out, &rpr, t)?;
            }
            Inline::Link { target, text } => link(out, (target, text), i, cx)?,
            Inline::Anchor(name) => {
                check_bookmark(name)?;
                if cx.anchors.contains(name) {
                    return Err(FolioError::Invalid("duplicate anchor name"));
                }
                cx.anchors.push(name.clone());
                let id = cx.bookmark_id();
                write!(out, "<w:bookmarkStart w:id=\"{id}\" w:name=\"{name}\"/><w:bookmarkEnd w:id=\"{id}\"/>").ok();
            }
            Inline::FieldRef(k) => {
                let rpr = cached_rpr(cx)?;
                field(out, *k, &rpr, cx);
            }
            Inline::PageRef(name) => page_ref(out, name, cx)?,
            Inline::Blank(w) => blank_runs(out, *w, cx, cx.run_look)?,
        }
    }
    Ok(())
}

/// A `PAGEREF` field to a bookmark, with a cached `1` until Word updates it. The bookmark must
/// exist, as for an internal link.
fn page_ref(out: &mut String, name: &str, cx: &mut Ctx) -> Result<()> {
    check_bookmark(name)?;
    cx.anchor_links.push(name.to_string());
    let rpr = cached_rpr(cx)?;
    write!(
        out,
        "<w:fldSimple w:instr=\" PAGEREF {name} \\h \"><w:r>{rpr}<w:t>1</w:t></w:r></w:fldSimple>"
    )
    .ok();
    Ok(())
}

/// The `w:rPr` of the cached result run of a field: the paragraph's look with direct
/// formatting, else nothing.
fn cached_rpr(cx: &Ctx) -> Result<String> {
    match cx.run_look {
        Some(l) if cx.opts.direct => direct::rpr_el(cx, l),
        _ => Ok(String::new()),
    }
}

fn link(out: &mut String, (target, text): (&str, &str), i: &Inline, cx: &mut Ctx) -> Result<()> {
    cx.used_link = true;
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
    let id = cx.link_style_id();
    let plain = format!("<w:rStyle w:val=\"{id}\"/>");
    let x = Extra {
        style: Some(&id),
        link: true,
        ..Extra::default()
    };
    run(out, &run_props(cx, i, x, &plain)?, text)?;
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
fn field(out: &mut String, k: FieldKind, rpr: &str, cx: &Ctx) {
    let (instr, cached) = match k {
        FieldKind::Page => (" PAGE ", "1"),
        FieldKind::NumPages => (" NUMPAGES ", "1"),
        FieldKind::PartPages => (" SECTIONPAGES ", "1"),
        // With only prefixed styles there are no built-in heading styles for `\o` to find, so `\u`
        // builds the contents from the outline levels the heading styles carry.
        FieldKind::Toc if cx.opts.ts_only => (
            " TOC \\o &quot;1-3&quot; \\h \\u ",
            "Update this field to build the table of contents.",
        ),
        FieldKind::Toc => (
            " TOC \\o &quot;1-3&quot; \\h ",
            "Update this field to build the table of contents.",
        ),
    };
    write!(
        out,
        "<w:fldSimple w:instr=\"{instr}\"><w:r>{rpr}<w:t>{cached}</w:t></w:r></w:fldSimple>"
    )
    .ok();
}

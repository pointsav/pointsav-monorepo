// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Direct formatting (`DocxOptions::direct_formatting`): the paragraph and run properties the
//! layout engine uses, written on every text paragraph and run beside the style reference, so a
//! reader that ignores styles shows the same alignment, indent, spacing, fonts and sizes.

use crate::ctx::Ctx;
use crate::format::{family_name, half_points, hex, jc, rfonts, twips};
use crate::xml::escape_attr_into;
use core::fmt::Write;
use tool_folio_core::{Emu, Ink, Result};
use tool_folio_ir::{Align, Inline, Pagination};
use tool_folio_layout::{Family, RoleStyle, Theme};

/// The text style of a run, as layout resolves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Look {
    pub(crate) family: Family,
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) size: Emu,
    pub(crate) ink: Ink,
    pub(crate) underline: bool,
}

impl Look {
    /// The base text of the theme: body family, regular, body size (header and footer size in a
    /// header or footer part), text colour.
    pub(crate) fn base(t: &Theme, in_part: bool) -> Self {
        Self {
            family: t.body_family,
            bold: false,
            italic: false,
            size: if in_part { t.chrome_size } else { t.body_size },
            ink: t.text_ink,
            underline: false,
        }
    }

    /// This look with a role style on top (as layout applies it: bold, italic and underline add,
    /// family, size and colour replace).
    pub(crate) fn with(self, r: Option<&RoleStyle>) -> Self {
        let Some(r) = r else {
            return self;
        };
        Self {
            family: r.family.unwrap_or(self.family),
            bold: self.bold || r.bold,
            italic: self.italic || r.italic,
            size: r.size.unwrap_or(self.size),
            ink: r.ink.unwrap_or(self.ink),
            underline: self.underline || r.underline,
        }
    }
}

/// The theme, when direct formatting is on.
pub(crate) fn theme(cx: &Ctx) -> Option<&Theme> {
    if cx.opts.direct {
        cx.theme.as_ref()
    } else {
        None
    }
}

/// The base look of the current part, when direct formatting is on.
pub(crate) fn base(cx: &Ctx) -> Option<Look> {
    theme(cx).map(|t| Look::base(t, cx.in_part))
}

/// The base look with the role `role` on top, when direct formatting is on.
pub(crate) fn role_look(cx: &Ctx, role: &str) -> Option<Look> {
    theme(cx).map(|t| Look::base(t, cx.in_part).with(t.roles.get(role)))
}

/// Run property extras beside the look: a style reference, a highlight, the squeeze of a blank.
#[derive(Clone, Copy, Default)]
pub(crate) struct Extra<'a> {
    pub(crate) style: Option<&'a str>,
    pub(crate) highlight: bool,
    /// Character spacing in twips of a blank's non-breaking spaces (with `w:w` 1 and underline).
    pub(crate) blank: Option<i64>,
    /// A link run: its style underlines it, layout does not, so `w:u` `none` is written unless
    /// the look itself is underlined.
    pub(crate) link: bool,
}

/// The run properties (without `w:rPr`) of a run with look `l`, in the child order of ECMA-376:
/// style, fonts, bold, italic, colour, spacing, width, size, highlight, underline, language.
pub(crate) fn rpr(cx: &Ctx, l: Look, x: Extra<'_>) -> Result<String> {
    let sans = cx.theme.as_ref().and_then(|t| t.sans_font.as_deref());
    let mut s = String::new();
    if let Some(id) = x.style {
        write!(s, "<w:rStyle w:val=\"{id}\"/>").ok();
    }
    let name = family_name(l.family, sans);
    let mut fonts = String::new();
    escape_attr_into(&mut fonts, &name)?;
    s.push_str(&rfonts(&fonts));
    s.push_str(if l.bold {
        "<w:b/>"
    } else {
        "<w:b w:val=\"0\"/>"
    });
    s.push_str(if l.italic {
        "<w:i/>"
    } else {
        "<w:i w:val=\"0\"/>"
    });
    write!(s, "<w:color w:val=\"{}\"/>", hex(l.ink)).ok();
    if let Some(sp) = x.blank {
        write!(s, "<w:spacing w:val=\"{sp}\"/><w:w w:val=\"1\"/>").ok();
    }
    let hp = half_points(l.size)?;
    write!(s, "<w:sz w:val=\"{hp}\"/><w:szCs w:val=\"{hp}\"/>").ok();
    if x.highlight {
        s.push_str("<w:highlight w:val=\"yellow\"/>");
    }
    if l.underline || x.blank.is_some() {
        s.push_str("<w:u w:val=\"single\"/>");
    } else if x.link {
        s.push_str("<w:u w:val=\"none\"/>");
    }
    s.push_str(&lang(cx));
    Ok(s)
}

/// `<w:rPr>` of a run with look `l` and no extras.
pub(crate) fn rpr_el(cx: &Ctx, l: Look) -> Result<String> {
    Ok(format!("<w:rPr>{}</w:rPr>", rpr(cx, l, Extra::default())?))
}

/// `<w:lang>` of the document, or nothing.
pub(crate) fn lang(cx: &Ctx) -> String {
    cx.opts
        .lang
        .as_deref()
        .map_or_else(String::new, |l| format!("<w:lang w:val=\"{l}\"/>"))
}

/// A line height: exactly this (a fixed leading), or at least this (the theme's percentage of the
/// largest size, which Word raises to the fonts' own line height as layout does).
#[derive(Clone, Copy)]
pub(crate) enum Line {
    Exact(Emu),
    AtLeast(Emu),
}

impl Line {
    /// A fixed `leading` when set, else the theme's percentage of `size`.
    pub(crate) fn of(t: &Theme, leading: Option<Emu>, size: Emu) -> Result<Self> {
        match leading {
            Some(l) => Ok(Self::Exact(l)),
            None => Ok(Self::AtLeast(Emu::from_ratio(
                size.raw(),
                t.leading_percent,
                100,
            )?)),
        }
    }
}

/// Everything direct formatting writes in a paragraph's `w:pPr`.
pub(crate) struct ParaDirect<'a> {
    /// Style id (empty for none).
    pub(crate) style: &'a str,
    /// Keep with next, widow control and page break before.
    pub(crate) flow: Pagination,
    pub(crate) keep_lines: bool,
    /// `w:numPr` of a list item (numbering id).
    pub(crate) num: Option<usize>,
    /// `w:tabs` (already written) or empty.
    pub(crate) tabs: &'a str,
    pub(crate) before: Emu,
    pub(crate) after: Emu,
    pub(crate) line: Line,
    /// Left indent and first-line offset in twips (negative: hanging).
    pub(crate) ind: (i64, i64),
    pub(crate) align: Align,
    /// The look of the paragraph mark.
    pub(crate) mark: Look,
}

/// `<w:pPr>` of `d`, in the child order of ECMA-376.
pub(crate) fn ppr(cx: &Ctx, d: &ParaDirect<'_>) -> Result<String> {
    let mut s = String::from("<w:pPr>");
    if !d.style.is_empty() {
        write!(s, "<w:pStyle w:val=\"{}\"/>", d.style).ok();
    }
    for (on, el) in [
        (d.flow.keep_with_next, "<w:keepNext/>"),
        (d.keep_lines, "<w:keepLines/>"),
        (d.flow.page_break_before, "<w:pageBreakBefore/>"),
        (d.flow.widow_orphan, "<w:widowControl/>"),
    ] {
        if on {
            s.push_str(el);
        }
    }
    if let Some(n) = d.num {
        write!(
            s,
            "<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"{n}\"/></w:numPr>"
        )
        .ok();
    }
    s.push_str(d.tabs);
    let (rule, line) = match d.line {
        Line::Exact(l) => ("exact", l),
        Line::AtLeast(l) => ("atLeast", l),
    };
    write!(
        s,
        "<w:spacing w:before=\"{}\" w:after=\"{}\" w:line=\"{}\" w:lineRule=\"{rule}\"/>",
        twips(d.before)?.max(0),
        twips(d.after)?.max(0),
        twips(line)?.max(1)
    )
    .ok();
    let (left, first) = d.ind;
    if first < 0 {
        write!(
            s,
            "<w:ind w:left=\"{left}\" w:hanging=\"{}\"/>",
            first.saturating_neg()
        )
        .ok();
    } else {
        write!(s, "<w:ind w:left=\"{left}\" w:firstLine=\"{first}\"/>").ok();
    }
    write!(s, "<w:jc w:val=\"{}\"/>", jc(d.align)).ok();
    s.push_str(&rpr_el(cx, d.mark)?);
    s.push_str("</w:pPr>");
    Ok(s)
}

/// A plain paragraph of the base look: no style, no space, left aligned (a break, a field block).
pub(crate) fn plain_ppr(cx: &Ctx, look: Look, after: Emu) -> Result<String> {
    let Some(t) = theme(cx) else {
        return Ok(String::new());
    };
    ppr(
        cx,
        &ParaDirect {
            style: "",
            flow: Pagination::default(),
            keep_lines: false,
            num: None,
            tabs: "",
            before: Emu::ZERO,
            after,
            line: Line::of(t, None, look.size)?,
            ind: (0, 0),
            align: Align::Left,
            mark: look,
        },
    )
}

/// The look of one inline on top of `base`, as layout sets it (a `bold` run is bold whatever the
/// theme says, as the DOCX writer has always written it).
pub(crate) fn inline_look(t: &Theme, base: Look, i: &Inline) -> Look {
    match i {
        Inline::Run { role, .. } if !role.is_empty() => {
            let l = base.with(t.roles.get(role));
            Look {
                bold: l.bold || role == "bold",
                ..l
            }
        }
        Inline::Link { .. } => Look {
            ink: t.link_ink,
            ..base
        },
        _ => base,
    }
}

/// The largest size among `base` and the runs of `v`.
pub(crate) fn max_size(t: &Theme, base: Look, v: &[Inline]) -> Emu {
    v.iter()
        .map(|i| inline_look(t, base, i).size)
        .fold(base.size, Emu::max)
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Theme formatting as `WordprocessingML` properties: run properties (fonts, bold, italic, colour,
//! size, underline), paragraph properties (keep rules, spacing, indent, alignment) and cell
//! borders, each in the child order of ECMA-376 so that Word and `LibreOffice` accept them.

use core::fmt::Write;
use tool_folio_core::{Emu, Ink, Result, EMU_PER_POINT, EMU_PER_TWIP};
use tool_folio_fonts_tinos as tinos;
use tool_folio_ir::Align;
use tool_folio_layout::{Family, ParaStyle, RoleStyle, TableRules};

/// The sans family a serif document names when a role asks for sans: the metric-compatible
/// stand-in for Helvetica that Word has.
pub(crate) const SANS_NAME: &str = "Arial";

/// The font name a family is written as: the serif role names `Times New Roman` (the PDF embeds
/// its metric-compatible stand-in Tinos; see `tool-folio-fonts-tinos`).
pub(crate) fn font_name(f: Family) -> &'static str {
    match f {
        Family::Serif => tinos::SUBSTITUTE_FOR,
        Family::Sans => SANS_NAME,
    }
}

/// The font name a family is written as in a themed document: the theme's own sans name when it sets one.
pub(crate) fn family_name(f: Family, sans: Option<&str>) -> String {
    match (f, sans) {
        (Family::Sans, Some(n)) => n.to_string(),
        _ => font_name(f).to_string(),
    }
}

/// `<w:rFonts>` for `name` (ascii, high ANSI and complex script).
pub(crate) fn rfonts(name: &str) -> String {
    format!("<w:rFonts w:ascii=\"{name}\" w:hAnsi=\"{name}\" w:cs=\"{name}\"/>")
}

/// A length in whole twips.
pub(crate) fn twips(e: Emu) -> Result<i64> {
    Emu::from_ratio(e.raw(), 1, EMU_PER_TWIP).map(Emu::raw)
}

/// A font size in whole half-points (`w:sz`), at least 1.
pub(crate) fn half_points(e: Emu) -> Result<i64> {
    Ok(Emu::from_ratio(e.raw(), 2, EMU_PER_POINT)?.raw().max(1))
}

/// A colour as six hex digits (CMYK by the plain device formula, as the HTML writer does).
pub(crate) fn hex(ink: Ink) -> String {
    let from = |c: u8, k: u8| {
        let v =
            u32::from(255_u8.saturating_sub(c)).saturating_mul(u32::from(255_u8.saturating_sub(k)));
        u8::try_from(v.checked_div(255).unwrap_or(0)).unwrap_or(255)
    };
    let (r, g, b) = match ink {
        Ink::Gray(v) => (v, v, v),
        Ink::Rgb(r, g, b) => (r, g, b),
        Ink::Cmyk(c, m, y, k) => (from(c, k), from(m, k), from(y, k)),
    };
    format!("{r:02X}{g:02X}{b:02X}")
}

/// The run properties of a role style, without the `w:rPr` wrapper: fonts (when the role's
/// family is not the document's own), bold, italic, colour, size, underline. Empty for a role
/// that changes nothing.
pub(crate) fn run_props(r: &RoleStyle, body: Family, sans: Option<&str>) -> Result<String> {
    let mut s = String::new();
    if let Some(f) = r.family.filter(|f| *f != body) {
        s.push_str(&rfonts(&family_name(f, sans)));
    }
    if r.bold {
        s.push_str("<w:b/>");
    }
    if r.italic {
        s.push_str("<w:i/>");
    }
    if let Some(c) = r.ink {
        write!(s, "<w:color w:val=\"{}\"/>", hex(c)).ok();
    }
    if let Some(size) = r.size {
        write!(s, "<w:sz w:val=\"{}\"/>", half_points(size)?).ok();
    }
    if r.underline {
        s.push_str("<w:u w:val=\"single\"/>");
    }
    Ok(s)
}

/// `w:jc` value of an alignment (justified text is `both`).
pub(crate) fn jc(a: Align) -> &'static str {
    match a {
        Align::Left => "left",
        Align::Right => "right",
        Align::Center => "center",
        Align::Justify => "both",
    }
}

/// The paragraph properties of a paragraph style, in schema order: keep with next, keep lines,
/// spacing (before, after, and an exact line height for a fixed leading), indent, alignment.
pub(crate) fn para_props(p: &ParaStyle, rules: &TableRules) -> Result<String> {
    let mut s = String::new();
    if p.keep_with_next {
        s.push_str("<w:keepNext/>");
    }
    if p.keep_lines {
        s.push_str("<w:keepLines/>");
    }
    if p.boxed {
        // One rule weight and colour for the boxes as for the table rules; `w:sz` is in eighths of a point.
        let eighths = (rules.single.raw() / (EMU_PER_POINT / 8)).max(2);
        let edge = |side: &str| {
            format!(
                "<w:{side} w:val=\"single\" w:sz=\"{eighths}\" w:space=\"4\" w:color=\"{}\"/>",
                hex(rules.ink)
            )
        };
        write!(
            s,
            "<w:pBdr>{}{}{}{}</w:pBdr>",
            edge("top"),
            edge("left"),
            edge("bottom"),
            edge("right")
        )
        .ok();
    }
    let mut spacing = String::new();
    if let Some(b) = p.space_before {
        write!(spacing, " w:before=\"{}\"", twips(b)?).ok();
    }
    if let Some(a) = p.space_after {
        write!(spacing, " w:after=\"{}\"", twips(a)?).ok();
    }
    if let Some(l) = p.leading {
        write!(
            spacing,
            " w:line=\"{}\" w:lineRule=\"exact\"",
            twips(l)?.max(1)
        )
        .ok();
    }
    if !spacing.is_empty() {
        write!(s, "<w:spacing{spacing}/>").ok();
    }
    s.push_str(&indent(p.indent_left, p.first_line)?);
    if let Some(a) = p.align {
        write!(s, "<w:jc w:val=\"{}\"/>", jc(a)).ok();
    }
    Ok(s)
}

/// `w:ind` for a left indent and a first-line (positive) or hanging (negative) offset; nothing
/// when both are zero.
pub(crate) fn indent(left: Emu, first: Emu) -> Result<String> {
    if left == Emu::ZERO && first == Emu::ZERO {
        return Ok(String::new());
    }
    let mut s = format!("<w:ind w:left=\"{}\"", twips(left)?);
    match first.raw().cmp(&0) {
        core::cmp::Ordering::Greater => write!(s, " w:firstLine=\"{}\"", twips(first)?).ok(),
        core::cmp::Ordering::Less => write!(
            s,
            " w:hanging=\"{}\"",
            twips(Emu::from_raw(first.raw().saturating_neg()))?
        )
        .ok(),
        core::cmp::Ordering::Equal => None,
    };
    s.push_str("/>");
    Ok(s)
}

/// One cell border: `w:sz` is in eighths of a point, between 2 and 96.
pub(crate) fn border(side: &str, kind: &str, weight: Emu, ink: Ink) -> Result<String> {
    let sz = Emu::from_ratio(weight.raw(), 8, EMU_PER_POINT)?
        .raw()
        .clamp(2, 96);
    Ok(format!(
        "<w:{side} w:val=\"{kind}\" w:sz=\"{sz}\" w:space=\"0\" w:color=\"{}\"/>",
        hex(ink)
    ))
}

/// The `w:tcBorders` of a cell of a subtotal row (a single rule above) or a total row (a single
/// rule above and a double rule below).
pub(crate) fn cell_borders(total: bool, rules: &TableRules) -> Result<String> {
    let mut s = String::from("<w:tcBorders>");
    s.push_str(&border("top", "single", rules.single, rules.ink)?);
    if total {
        s.push_str(&border("bottom", "double", rules.double, rules.ink)?);
    }
    s.push_str("</w:tcBorders>");
    Ok(s)
}

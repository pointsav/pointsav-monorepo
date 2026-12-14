// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The CSS of the F5.10 formatting: role declarations (italic, underline, family, paragraph
//! settings), row-role rules, cell indents, spacers and paragraph alignments. Only the classes a
//! document actually uses get a rule, so a document without the features has the stylesheet it
//! always had. Every value is an integer length or a colour from the theme; font family names are
//! written without quotes (a name of several words is legal CSS), because the output policy bans
//! the quote character in a stylesheet.

use crate::cx::Used;
use crate::units::{add, ink, pt};
use tool_folio_core::{Emu, Result};
use tool_folio_ir::{Align, RowRole, RuleWeight};
use tool_folio_layout::{Family, ParaStyle, RoleStyle, Theme};

/// The `font-family` list of a family.
pub(crate) fn family(f: Family) -> &'static str {
    match f {
        Family::Sans => "Helvetica,Arial,sans-serif",
        Family::Serif => "Times New Roman,Times,serif",
    }
}

fn text_align(a: Align) -> &'static str {
    match a {
        Align::Left => "left",
        Align::Right => "right",
        Align::Center => "center",
        Align::Justify => "justify",
    }
}

/// The declarations of a role style: bold, size and colour first (as ever), then italic,
/// underline, family and, with `para`, the paragraph settings.
///
/// # Errors
/// `Limit` when a length does not fit.
pub(crate) fn declarations(r: &RoleStyle, para: bool) -> Result<String> {
    let mut decl = String::new();
    if r.bold {
        decl.push_str("font-weight:bold;");
    }
    if let Some(size) = r.size {
        add(&mut decl, format_args!("font-size:{};", pt(size)?));
    }
    if let Some(c) = r.ink {
        add(&mut decl, format_args!("color:{};", ink(c)));
    }
    if r.italic {
        decl.push_str("font-style:italic;");
    }
    if r.underline {
        decl.push_str("text-decoration:underline;");
    }
    if let Some(f) = r.family {
        add(&mut decl, format_args!("font-family:{};", family(f)));
    }
    if para {
        decl.push_str(&para_declarations(&r.para)?);
    }
    Ok(decl)
}

pub(crate) fn para_declarations(p: &ParaStyle) -> Result<String> {
    let mut d = String::new();
    if let Some(a) = p.align {
        add(&mut d, format_args!("text-align:{};", text_align(a)));
    }
    // A boxed paragraph sits inside a box that starts at the paragraph's left edge (a hanging first
    // line included), so only what lies right of that edge is left to indent.
    let edge = if p.boxed {
        p.indent_left.checked_add(p.first_line.min(Emu::ZERO))?
    } else {
        Emu::ZERO
    };
    let indent = p.indent_left.checked_sub(edge)?;
    if indent != Emu::ZERO {
        add(&mut d, format_args!("margin-left:{};", pt(indent)?));
    }
    if p.first_line != Emu::ZERO {
        add(&mut d, format_args!("text-indent:{};", pt(p.first_line)?));
    }
    if let Some(b) = p.space_before {
        add(&mut d, format_args!("margin-top:{};", pt(b)?));
    }
    if let Some(a) = p.space_after {
        add(&mut d, format_args!("margin-bottom:{};", pt(a)?));
    }
    if let Some(l) = p.leading {
        add(&mut d, format_args!("line-height:{};", pt(l)?));
    }
    if p.keep_with_next {
        d.push_str("break-after:avoid;page-break-after:avoid;");
    }
    if p.keep_lines {
        d.push_str("break-inside:avoid;page-break-inside:avoid;");
    }
    Ok(d)
}

fn role_name(r: RowRole) -> Option<&'static str> {
    match r {
        RowRole::Body => None,
        RowRole::Opening => Some("opening"),
        RowRole::Subtotal => Some("subtotal"),
        RowRole::Total => Some("total"),
        RowRole::Banner => Some("banner"),
    }
}

/// The rules for the classes the document used: row roles, rules, cell indents, paragraph
/// alignments and spacers.
///
/// # Errors
/// `Limit` when a length does not fit.
pub(crate) fn rules(t: &Theme, used: &Used) -> Result<String> {
    let mut s = String::new();
    for role in &used.row_roles {
        let Some(name) = role_name(*role) else {
            continue;
        };
        let Some(style) = t.row_styles.get(role) else {
            continue;
        };
        let decl = declarations(style, false)?;
        if !decl.is_empty() {
            add(
                &mut s,
                format_args!(":where(tr.rr-{name}) td,:where(tr.rr-{name}) th{{{decl}}}\n"),
            );
        }
    }
    let r = &t.table;
    let colour = ink(r.ink);
    if used.rule_above {
        add(
            &mut s,
            format_args!(".ru{{border-top:{} solid {colour}}}\n", pt(r.single)?),
        );
    }
    if used.rule_below {
        let both = r.double.checked_mul(2)?.checked_add(r.double_gap)?;
        add(
            &mut s,
            format_args!(".rd{{border-bottom:{} double {colour}}}\n", pt(both)?),
        );
    }
    for level in &used.indents {
        let pad = t
            .cell_indent_step
            .checked_mul(i64::from(*level))?
            .checked_add(t.cell_padding)?;
        add(
            &mut s,
            format_args!(".ci-{level}{{padding-left:{}}}\n", pt(pad)?),
        );
    }
    for name in &used.aligns {
        add(&mut s, format_args!(".al-{name}{{text-align:{name}}}\n"));
    }
    s.push_str(&box_rules(t, used)?);
    s.push_str(&form_rules(t, used)?);
    for emu in &used.spacers {
        add(
            &mut s,
            format_args!(".sp-{emu}{{height:{}}}\n", pt(Emu::from_raw(*emu))?),
        );
    }
    Ok(s)
}

/// The rules for the paragraph boxes the document used: the rule and the padding inside it (the theme's
/// [`Theme::para_box`]), the space after the box, no space before the first paragraph or after the last
/// inside it, and a left margin for each box edge that is not the text area's.
///
/// # Errors
/// `Limit` when a length does not fit.
fn box_rules(t: &Theme, used: &Used) -> Result<String> {
    let mut s = String::new();
    if used.boxes.is_empty() {
        return Ok(s);
    }
    let b = t.para_box();
    add(
        &mut s,
        format_args!(
            ".bx{{border:{} solid {};padding:{};margin:0 0 {}}}\n\
             .bx>:first-child{{margin-top:0}}\n.bx>:last-child{{margin-bottom:0}}\n",
            pt(b.weight)?,
            ink(b.ink),
            pt(b.padding)?,
            pt(t.para_after)?
        ),
    );
    for edge in used.boxes.iter().filter(|e| **e != 0) {
        add(
            &mut s,
            format_args!(".bx-{edge}{{margin-left:{}}}\n", pt(Emu::from_raw(*edge))?),
        );
    }
    Ok(s)
}

/// The rules for the page-chrome and form classes the document used: rule blocks, slots and blanks.
///
/// # Errors
/// `Limit` when a length does not fit.
fn form_rules(t: &Theme, used: &Used) -> Result<String> {
    let mut s = String::new();
    for w in &used.hrules {
        let (name, weight) = match w {
            RuleWeight::Light => ("light", t.chrome_rules.light),
            RuleWeight::Medium => ("medium", t.chrome_rules.medium),
            RuleWeight::Heavy => ("heavy", t.chrome_rules.heavy),
        };
        add(
            &mut s,
            format_args!(
                "hr.hr-{name}{{border:0;border-top:{} solid {};height:0;margin:0 0 {}}}\n",
                pt(weight)?,
                ink(t.chrome_rules.ink),
                pt(t.para_after)?
            ),
        );
    }
    if used.slots {
        add(
            &mut s,
            format_args!(
                ".sl{{display:flex;margin:0 0 {}}}\n.sl>span{{flex:1 1 0}}\n.sl-c{{text-align:center}}\n.sl-r{{text-align:right}}\n",
                pt(t.para_after)?
            ),
        );
    }
    for emu in &used.blanks {
        add(
            &mut s,
            format_args!(
                ".bl-{emu}{{display:inline-block;width:{};border-bottom:{} solid var(--text)}}\n",
                pt(Emu::from_raw(*emu))?,
                pt(t.table.single)?
            ),
        );
    }
    Ok(s)
}

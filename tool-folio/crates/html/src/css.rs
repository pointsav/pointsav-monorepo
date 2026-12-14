// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The embedded stylesheet. Every size, space and colour comes from the [`Theme`]; the one
//! colour scheme is light, whatever the reader's setting. Class names the old engine used
//! (`right`, `center`, `page-break`) are kept.

use crate::cx::Used;
use crate::escape::token;
use crate::format_css::{declarations, family, para_declarations, rules};
use crate::units::{add, ink, pt};
use std::collections::BTreeSet;
use tool_folio_core::{Emu, Result};
use tool_folio_ir::Section;
use tool_folio_layout::Theme;

/// The whole stylesheet for `theme`, the roles the document uses and its sections' pages.
///
/// # Errors
/// `Limit` when a length does not fit.
pub(crate) fn stylesheet(
    theme: &Theme,
    roles: &BTreeSet<String>,
    sections: &[Section],
    used: &Used,
) -> Result<String> {
    let mut s = String::new();
    s.push_str(&base(theme, sections)?);
    s.push_str(&text(theme)?);
    s.push_str(&tables(theme)?);
    s.push_str(&role_rules(theme, roles)?);
    s.push_str(&rules(theme, used)?);
    s.push_str(&print(sections)?);
    Ok(s)
}

fn content_width(s: &Section) -> Result<Emu> {
    s.margins().text_width(s.page.width)
}

fn base(t: &Theme, sections: &[Section]) -> Result<String> {
    let max = match sections.first() {
        Some(s) => pt(content_width(s)?)?,
        None => "468pt".to_string(),
    };
    Ok(format!(
        ":root{{color-scheme:light;--text:{};--link:{};--rule:{};--head-fill:{};--mark:{}}}\n\
         body{{margin:0 auto;padding:12pt;background:#ffffff;color:var(--text);\
         font-family:{};font-size:{};line-height:{}%}}\n\
         .sec{{max-width:{max};margin:0 auto}}\n",
        ink(t.text_ink),
        ink(t.link_ink),
        ink(t.rule_ink),
        ink(t.header_fill),
        ink(t.highlight_ink),
        family(t.body_family),
        pt(t.body_size)?,
        t.leading_percent,
    ))
}

fn text(t: &Theme) -> Result<String> {
    let mut s = format!("p{{margin:0 0 {}}}\n", pt(t.para_after)?);
    for (i, size) in t.heading_sizes.iter().enumerate() {
        add(
            &mut s,
            format_args!(
                "h{}{{font-size:{};margin:{} 0 {}}}\n",
                i.saturating_add(1),
                pt(*size)?,
                pt(t.heading_before)?,
                pt(t.heading_after)?
            ),
        );
    }
    add(
        &mut s,
        format_args!(
            "ul,ol{{margin:0 0 {};padding-left:{}}}\nli{{margin:0 0 {}}}\n",
            pt(t.para_after)?,
            pt(t.list_indent)?,
            pt(t.list_item_after)?
        ),
    );
    add(
        &mut s,
        format_args!(
            "a{{color:var(--link)}}\nmark{{background:{};color:inherit}}\n\
         header.chrome,footer.chrome{{font-size:{}}}\n\
         header.chrome{{margin-bottom:{}}}\nfooter.chrome{{margin-top:{}}}\n",
            if t.draw_highlight {
                "var(--mark)"
            } else {
                "none"
            },
            pt(t.chrome_size)?,
            pt(t.chrome_gap)?,
            pt(t.chrome_gap)?
        ),
    );
    add(
        &mut s,
        format_args!(
            "figure.img{{margin:0 0 {}}}\nimg{{max-width:100%;height:auto}}\n",
            pt(t.para_after)?
        ),
    );
    s.push_str(&toc_rules(t)?);
    Ok(s)
}

fn toc_rules(t: &Theme) -> Result<String> {
    let mut s = format!(
        "nav.toc ol{{list-style:none;margin:0 0 {};padding:0}}\nnav.toc li{{margin:0 0 {}}}\n",
        pt(t.para_after)?,
        pt(t.toc_entry_after)?
    );
    for level in 2_i64..=6 {
        let indent = t.toc_indent.checked_mul(level.saturating_sub(1))?;
        add(
            &mut s,
            format_args!(".toc-l{level}{{padding-left:{}}}\n", pt(indent)?),
        );
    }
    Ok(s)
}

fn tables(t: &Theme) -> Result<String> {
    let border = if t.table.grid {
        format!("border:{} solid var(--rule);", pt(t.rule_width)?)
    } else {
        String::new()
    };
    let head = if t.table.header_shade {
        "th{background:var(--head-fill);font-weight:bold}"
    } else {
        "th{font-weight:bold}"
    };
    Ok(format!(
        "table{{border-collapse:collapse;width:100%;max-width:100%;table-layout:fixed;margin:0 0 {}}}\n\
         th,td{{padding:{};{border}vertical-align:top;text-align:left;\
         overflow-wrap:anywhere}}\n\
         {head}\n\
         .right{{text-align:right}}\n.center{{text-align:center}}\n",
        pt(t.para_after)?,
        pt(t.cell_padding)?,
    ))
}

/// One rule per role the document uses: bold, size and colour from the theme, then italic,
/// underline and family; the paragraph settings in a second rule for `p`.
fn role_rules(t: &Theme, roles: &BTreeSet<String>) -> Result<String> {
    let mut s = String::new();
    for name in roles {
        let Some(r) = t.roles.get(name) else { continue };
        // Text declarations apply wherever the class is (a paragraph, a run, a cell); the paragraph
        // settings (indent, spacing, leading, alignment, keep rules) only to a paragraph, as in layout, PDF
        // and DOCX, which ignore them for a run or a cell.
        let decl = declarations(r, false)?;
        if !decl.is_empty() {
            add(&mut s, format_args!(".r-{}{{{decl}}}\n", token(name)));
        }
        let para = para_declarations(&r.para)?;
        if !para.is_empty() {
            add(&mut s, format_args!("p.r-{}{{{para}}}\n", token(name)));
        }
    }
    Ok(s)
}

/// The `@page` declarations of a section: its size and margin (one length when all four sides are
/// equal, else top, right, bottom and left in CSS order).
fn page_rule(s: &Section) -> Result<String> {
    let (p, m) = (&s.page, s.margins());
    let margin = if m.is_uniform() {
        pt(m.top)?
    } else {
        format!(
            "{} {} {} {}",
            pt(m.top)?,
            pt(m.right)?,
            pt(m.bottom)?,
            pt(m.left)?
        )
    };
    Ok(format!(
        "size:{} {};margin:{margin}",
        pt(p.width)?,
        pt(p.height)?
    ))
}

/// Print rules: the first section's page, a named page for each section whose page differs, and
/// the break rules for headings, table rows, header rows and images.
fn print(sections: &[Section]) -> Result<String> {
    let mut s = String::new();
    let first = sections.first();
    if let Some(f) = first {
        add(&mut s, format_args!("@page{{{}}}\n", page_rule(f)?));
    }
    for (i, sec) in sections.iter().enumerate() {
        if first.is_none_or(|f| (f.page, f.margins()) != (sec.page, sec.margins())) {
            add(&mut s, format_args!("@page s{i}{{{}}}\n", page_rule(sec)?));
            add(
                &mut s,
                format_args!(
                    "section.s{i}{{page:s{i};max-width:{}}}\n",
                    pt(content_width(sec)?)?
                ),
            );
        }
    }
    s.push_str(
        "h1,h2,h3,h4,h5,h6{break-after:avoid;page-break-after:avoid}\n\
         .kwn{break-after:avoid;page-break-after:avoid}\n\
         .pbb{break-before:page;page-break-before:always}\n\
         thead{display:table-header-group}\n\
         tr.nosplit,figure.img{break-inside:avoid;page-break-inside:avoid}\n\
         @media print{body{padding:0}\nsection.sec{max-width:none}\n\
         .page-break{break-after:page;page-break-after:always}\n\
         a{color:inherit}}\n",
    );
    Ok(s)
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The capability-matrix features that come from the theme and not from the document alone:
//! italic text, a font family, paragraph formatting of a role.

use crate::theme::{RoleStyle, Theme};
use tool_folio_core::{FolioError, Result};
use tool_folio_ir::{
    check_target, support, Block, Body, Document, Feature, Inline, RowRole, Support, Target,
};

/// The styles one block names: its role (paragraphs and slots), the roles of its runs, the roles of its
/// cells and the styles of its row roles.
fn block_styles<'t>(b: &Block, theme: &'t Theme, out: &mut Vec<&'t RoleStyle>) {
    let add = |out: &mut Vec<&'t RoleStyle>, role: &str| {
        if let Some(r) = theme.roles.get(role) {
            out.push(r);
        }
    };
    let runs = |out: &mut Vec<&'t RoleStyle>, inlines: &[Inline]| {
        for i in inlines {
            if let Inline::Run { role, .. } = i {
                add(out, role);
            }
        }
    };
    match b {
        Block::Para(p) => {
            add(out, &p.role);
            runs(out, &p.inlines);
        }
        Block::Heading(h) => runs(out, &h.inlines),
        Block::List(l) => l.items.iter().for_each(|i| runs(out, i)),
        Block::Slots(sl) => {
            add(out, &sl.role);
            for slot in [&sl.left, &sl.centre, &sl.right] {
                runs(out, slot);
            }
        }
        Block::Table(t) => {
            for r in &t.rows {
                if let Some(s) = theme.row_styles.get(&r.role) {
                    out.push(s);
                }
                for c in &r.cells {
                    add(out, &c.role);
                }
            }
        }
        Block::Image(_) | Block::Field(_) | Block::Break(_) | Block::Spacer(_) | Block::Rule(_) => {
        }
    }
}

/// The roles the document names: paragraph roles, run roles, cell roles (the first word of a
/// cell role is what the theme styles by, as written) and the roles of its rows.
fn used_styles<'t>(doc: &Document, theme: &'t Theme) -> Vec<&'t RoleStyle> {
    let mut out: Vec<&RoleStyle> = Vec::new();
    let Body::Flow(sections) = &doc.body else {
        return out;
    };
    for b in sections.iter().flat_map(|s| {
        s.blocks
            .iter()
            .chain(&s.header)
            .chain(&s.footer)
            .chain(&s.first_header)
            .chain(s.first_footer.iter().flatten())
    }) {
        block_styles(b, theme, &mut out);
    }
    out
}

/// The features `doc` uses through `theme`: `Italic` for a used role (or row role) that is italic,
/// `FontFamily` for one that picks a family or a serif body, `ParaFormat` for a paragraph role
/// with paragraph formatting.
#[must_use]
pub fn theme_features(doc: &Document, theme: &Theme) -> Vec<Feature> {
    let mut out = Vec::new();
    let mut add = |f: Feature| {
        if !out.contains(&f) {
            out.push(f);
        }
    };
    let styles = used_styles(doc, theme);
    if styles.iter().any(|r| r.italic) {
        add(Feature::Italic);
    }
    if styles.iter().any(|r| r.family.is_some()) || theme.body_family == crate::Family::Serif {
        add(Feature::FontFamily);
    }
    if styles.iter().any(|r| r.para != crate::ParaStyle::default()) {
        add(Feature::ParaFormat);
    }
    if styles.iter().any(|r| r.para.boxed) {
        add(Feature::ParaBox);
    }
    out
}

/// The rule-room check layout makes for every table, made on the whole document, so that DOCX and HTML
/// refuse a theme whose subtotal and total rules are thicker than its cell padding as PDF does.
fn check_rule_room(doc: &Document, theme: &Theme) -> Result<()> {
    let Body::Flow(sections) = &doc.body else {
        return Ok(());
    };
    let ruled = sections
        .iter()
        .flat_map(|s| {
            s.blocks
                .iter()
                .chain(&s.header)
                .chain(&s.footer)
                .chain(&s.first_header)
                .chain(s.first_footer.iter().flatten())
        })
        .any(|b| match b {
            Block::Table(t) => t
                .rows
                .iter()
                .any(|r| matches!(r.role, RowRole::Subtotal | RowRole::Total)),
            _ => false,
        });
    theme.check_rule_room(ruled)
}

/// [`check_target`] and the theme's features: the degradation notes for everything the document
/// and its theme use.
///
/// # Errors
/// `Unsupported` when a used feature is rejected for `target`.
pub fn check_target_themed(
    doc: &Document,
    theme: &Theme,
    target: Target,
) -> Result<Vec<&'static str>> {
    let mut notes = check_target(doc, target)?;
    check_rule_room(doc, theme)?;
    for f in theme_features(doc, theme) {
        match support(f, target) {
            Support::Native => {}
            Support::Degraded(why) => {
                if !notes.contains(&why) {
                    notes.push(why);
                }
            }
            Support::Rejected(why) => return Err(FolioError::Unsupported(why)),
        }
    }
    Ok(notes)
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The state one render carries: the theme, the width tables resolve against, the headings (for
//! the table of contents and their `id`s) and the style roles the document actually uses.

use crate::escape::token;
use std::collections::{BTreeMap, BTreeSet};
use tool_folio_core::{Emu, Limits};
use tool_folio_ir::{Block, Inline, RowRole, RuleWeight, Section};
use tool_folio_layout::Theme;

/// A heading as the table of contents lists it.
pub(crate) struct TocEntry {
    /// Level 1 to 6.
    pub(crate) level: u8,
    /// Plain text.
    pub(crate) text: String,
}

/// Render state.
pub(crate) struct Cx<'a> {
    pub(crate) theme: &'a Theme,
    pub(crate) limits: &'a Limits,
    /// Width between the margins of the section being written.
    pub(crate) content: Emu,
    /// True while writing a section body (headings there get ids and enter the contents list).
    pub(crate) in_body: bool,
    /// Headings of every section body, in document order.
    pub(crate) toc: Vec<TocEntry>,
    /// How many body headings have been written.
    pub(crate) written: usize,
    /// Roles the document uses that the theme defines (their CSS is written).
    pub(crate) roles: BTreeSet<String>,
    /// How many anchors of each name have been written (later ones get a numbered id).
    pub(crate) anchors: BTreeMap<String, usize>,
    /// The formatting the document uses; only that gets CSS.
    pub(crate) used: Used,
}

/// The formatting classes a document uses, so the stylesheet defines exactly those.
#[derive(Default)]
pub(crate) struct Used {
    /// Spacer heights in EMU (class `sp-<emu>`).
    pub(crate) spacers: BTreeSet<i64>,
    /// Cell indent levels (class `ci-<level>`).
    pub(crate) indents: BTreeSet<u8>,
    /// Row roles other than body (class `rr-<role>`).
    pub(crate) row_roles: BTreeSet<RowRole>,
    /// Paragraph alignments (class `al-<name>`).
    pub(crate) aligns: BTreeSet<&'static str>,
    /// Cells with a single rule above (`ru`).
    pub(crate) rule_above: bool,
    /// Cells with a double rule below (`rd`).
    pub(crate) rule_below: bool,
    /// Weights of the rule blocks written (class `hr-<weight>`).
    pub(crate) hrules: BTreeSet<RuleWeight>,
    /// A line of slots was written (classes `sl`, `sl-l`, `sl-c`, `sl-r`).
    pub(crate) slots: bool,
    /// Widths in EMU of the fill-in blanks written (class `bl-<emu>`).
    pub(crate) blanks: BTreeSet<i64>,
    /// Left edges in EMU of the paragraph boxes written (class `bx`, and `bx-<emu>` for an edge that is not 0).
    pub(crate) boxes: BTreeSet<i64>,
}

impl<'a> Cx<'a> {
    /// A fresh state with the contents list collected from `sections`.
    pub(crate) fn new(theme: &'a Theme, limits: &'a Limits, sections: &[Section]) -> Self {
        let mut toc = Vec::new();
        for b in sections.iter().flat_map(|s| &s.blocks) {
            if let Block::Heading(h) = b {
                toc.push(TocEntry {
                    level: h.level,
                    text: plain(&h.inlines),
                });
            }
        }
        Self {
            theme,
            limits,
            content: Emu::ZERO,
            in_body: false,
            toc,
            written: 0,
            roles: BTreeSet::new(),
            anchors: BTreeMap::new(),
            used: Used::default(),
        }
    }

    /// The `id` for the next anchor called `name`: the first is `a-<name>` (what links resolve
    /// to); a repeat is `a-<name>~2`, `~3`, and so on. `~` is never produced by the name encoding,
    /// so a suffixed id cannot equal the id of another name.
    pub(crate) fn anchor_id(&mut self, name: &str) -> String {
        let n = self.anchors.entry(name.to_string()).or_insert(0);
        *n = n.saturating_add(1);
        let base = crate::escape::anchor_id(name);
        if *n == 1 {
            base
        } else {
            format!("{base}~{n}")
        }
    }

    /// The class of style role `role` when the theme defines it (recorded so its CSS is written).
    pub(crate) fn role_class(&mut self, role: &str) -> Option<String> {
        if self.theme.roles.contains_key(role) {
            self.roles.insert(role.to_string());
            Some(format!("r-{}", token(role)))
        } else {
            None
        }
    }
}

/// The visible text of some inlines, without markup.
pub(crate) fn plain(inlines: &[Inline]) -> String {
    let mut s = String::new();
    for i in inlines {
        match i {
            Inline::Text(t) | Inline::Highlight(t) => s.push_str(t),
            Inline::Run { text, .. } | Inline::Link { text, .. } => s.push_str(text),
            Inline::Anchor(_) | Inline::FieldRef(_) | Inline::PageRef(_) | Inline::Blank(_) => {}
        }
    }
    s
}

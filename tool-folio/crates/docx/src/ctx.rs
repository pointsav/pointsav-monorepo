// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! State gathered while writing the body: style roles, external links, bookmark ids.

use core::fmt::Write;
use std::collections::BTreeSet;
use tool_folio_core::{Emu, FolioError, Limits, Result, EMU_PER_POINT};
use tool_folio_ir::ImageFormat;
use tool_folio_layout::{ChromeRules, Fonts, TableRules, Theme};

use crate::direct::Look;
use crate::options::Resolved;

/// A header or footer part.
pub(crate) struct Part {
    /// Path inside the package, e.g. `word/header1.xml`.
    pub(crate) name: String,
    /// Relationship id used by `w:sectPr`.
    pub(crate) rel_id: String,
    /// True for a footer, false for a header.
    pub(crate) footer: bool,
    /// The XML.
    pub(crate) xml: String,
}

/// An image file written as a media part.
pub(crate) struct Media {
    /// Path inside the package, e.g. `word/media/image1.png`.
    pub(crate) name: String,
    /// SHA-256 of the file, which equal images share one part by.
    pub(crate) hash: [u8; 32],
    /// The encoding (which decides the extension and the content type).
    pub(crate) format: ImageFormat,
    /// The file bytes.
    pub(crate) data: Vec<u8>,
}

impl Media {
    /// Relationship id of the part: `rIdI` and its 1-based number.
    pub(crate) fn rel_id(index: usize) -> String {
        format!("rIdI{}", index.saturating_add(1))
    }
}

/// Things the body writer discovers that other parts must declare.
#[derive(Default)]
pub(crate) struct Ctx {
    /// Roles used by paragraphs, in sorted order.
    pub(crate) para_roles: BTreeSet<String>,
    /// Roles used by runs, in sorted order.
    pub(crate) char_roles: BTreeSet<String>,
    /// External link targets; link `i` has relationship id `rId{i + 2}` (`rId1` is styles).
    pub(crate) links: Vec<String>,
    /// Next bookmark id.
    pub(crate) next_bookmark: u32,
    /// Bookmark names defined so far.
    pub(crate) anchors: Vec<String>,
    /// Internal link targets used (without the `#`).
    pub(crate) anchor_links: Vec<String>,
    /// Width between the margins of the current section, in twips.
    pub(crate) content_twips: i64,
    /// The same width in EMU, which column specs are resolved against (as layout does).
    pub(crate) content_emu: Emu,
    /// List numbering ids in first-use order with their ordered flag; `numId` is index + 1.
    pub(crate) nums: Vec<(u32, bool)>,
    /// Header and footer parts, in section order.
    pub(crate) parts: Vec<Part>,
    /// True while writing a header or footer part (which has no relationships of its own).
    pub(crate) in_part: bool,
    /// The theme whose role styles go into `styles.xml`; `None` writes empty role styles.
    pub(crate) theme: Option<Theme>,
    /// Height between the margins of the current section, which an image is scaled to fit.
    pub(crate) content_height: Emu,
    /// Limits the image headers are read under.
    pub(crate) limits: Limits,
    /// Image files in order of first use.
    pub(crate) media: Vec<Media>,
    /// Next `wp:docPr` id (unique among the drawings of the document).
    pub(crate) next_drawing: u32,
    /// The writer options.
    pub(crate) opts: Resolved,
    /// Heading levels used (bit `n - 1` for level `n`), for the styles of `ts_only`.
    pub(crate) heading_levels: u8,
    /// True once a list item is written.
    pub(crate) used_list: bool,
    /// True once a link is written.
    pub(crate) used_link: bool,
    /// With direct formatting, the look of the text of the paragraph being written.
    pub(crate) run_look: Option<Look>,
    /// With direct formatting, the faces list markers are measured in (parsed once, at the first
    /// list).
    pub(crate) list_faces: Option<Fonts<'static>>,
}

/// Left indent of one cell indent level when there is no theme: nine points, as the standard
/// theme has it.
const DEFAULT_INDENT_STEP: i64 = 9 * EMU_PER_POINT;

impl Ctx {
    /// Left indent of one cell indent level.
    pub(crate) fn indent_step(&self) -> Emu {
        self.theme
            .as_ref()
            .map_or(Emu::from_raw(DEFAULT_INDENT_STEP), |t| t.cell_indent_step)
    }

    /// The rule weights and colour of subtotal and total rows (the standard theme's without a
    /// theme).
    pub(crate) fn rules(&self) -> TableRules {
        self.theme
            .as_ref()
            .map_or_else(|| Theme::standard().table, |t| t.table)
    }

    /// The weights and colour of rule blocks (the standard theme's without a theme).
    pub(crate) fn chrome_rules(&self) -> ChromeRules {
        self.theme
            .as_ref()
            .map_or_else(|| Theme::standard().chrome_rules, |t| t.chrome_rules)
    }

    /// The space after a rule block (the standard theme's without a theme).
    pub(crate) fn rule_after(&self) -> Emu {
        self.theme
            .as_ref()
            .map_or_else(|| Theme::standard().para_after, |t| t.para_after)
    }

    /// Relationship id for an external target, registering it on first use.
    pub(crate) fn link_id(&mut self, target: &str) -> String {
        let idx = if let Some(i) = self.links.iter().position(|t| t == target) {
            i
        } else {
            self.links.push(target.to_string());
            self.links.len().saturating_sub(1)
        };
        format!("rId{}", idx.saturating_add(2))
    }
    /// Style id of role `role` of kind `kind` under the options' id prefix.
    pub(crate) fn style_id(&self, kind: char, role: &str) -> String {
        style_id_with(&self.opts.id_prefix, kind, role)
    }

    /// Style id of heading level `level`: Word's `HeadingN`, or with `ts_only` a prefixed id.
    pub(crate) fn heading_id(&self, level: u8) -> String {
        if self.opts.ts_only {
            format!("{}H_{level}", self.opts.id_prefix)
        } else {
            format!("Heading{level}")
        }
    }

    /// Style id of list item paragraphs: Word's `ListParagraph`, or with `ts_only` a prefixed id.
    pub(crate) fn list_id(&self) -> String {
        if self.opts.ts_only {
            format!("{}L_", self.opts.id_prefix)
        } else {
            "ListParagraph".to_string()
        }
    }

    /// Style id of link runs: Word's `Hyperlink`, or with `ts_only` a prefixed id.
    pub(crate) fn link_style_id(&self) -> String {
        if self.opts.ts_only {
            format!("{}K_", self.opts.id_prefix)
        } else {
            "Hyperlink".to_string()
        }
    }

    /// Next bookmark id.
    pub(crate) fn bookmark_id(&mut self) -> u32 {
        let id = self.next_bookmark;
        self.next_bookmark = id.saturating_add(1);
        id
    }
}

/// Injective style id for a role: the id prefix (`TS` by default), `P_` (paragraph) or `C_`
/// (character), then the role with every byte outside `[A-Za-z0-9]` written as `_XX` (hex).
/// Distinct roles, and the same role used as paragraph and as run style, never share an id; the
/// kind letter after the fixed prefix keeps them apart from the heading (`H_`), list (`L_`) and
/// link (`K_`) ids of `ts_only`, and the `_` from Word's built-in ids.
#[must_use]
pub(crate) fn style_id_with(prefix: &str, kind: char, role: &str) -> String {
    let mut s = format!("{prefix}{kind}_");
    for b in role.bytes() {
        if b.is_ascii_alphanumeric() {
            s.push(char::from(b));
        } else {
            write!(s, "_{b:02X}").ok();
        }
    }
    s
}

/// Only these URI schemes may leave the document through a hyperlink.
///
/// # Errors
/// `Invalid` for any other scheme.
pub(crate) fn check_target(t: &str) -> Result<()> {
    let ok = ["http://", "https://", "mailto:"]
        .iter()
        .any(|p| t.get(..p.len()).is_some_and(|h| h.eq_ignore_ascii_case(p)));
    if ok {
        Ok(())
    } else {
        Err(FolioError::Invalid(
            "link target must be http, https, mailto or #anchor",
        ))
    }
}

/// Bookmark names: a letter, then up to 39 of `[A-Za-z0-9_]`, as Word requires.
///
/// # Errors
/// `Invalid` otherwise.
pub(crate) fn check_bookmark(n: &str) -> Result<()> {
    let ok = n.bytes().next().is_some_and(|b| b.is_ascii_alphabetic())
        && n.len() <= 40
        && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    if ok {
        Ok(())
    } else {
        Err(FolioError::Invalid(
            "anchor name must start with a letter and use only A-Z a-z 0-9 _ (40 at most)",
        ))
    }
}

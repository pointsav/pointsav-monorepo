// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Binder assembly (task F7.2): sections that `tool-folio-pdf` already rendered, joined into one
//! navigable file with a slip sheet before each section.
//!
//! What [`assemble_binder`] writes, in page order: the first slip sheet, the pages of the first
//! section, the second slip sheet, the pages of the second section, and so on. A section made with
//! [`BinderSection::front_matter`] (a cover or a contents page) has no slip sheet: its pages are
//! placed as they are, where the section stands.
//!
//! - **Slip sheets** are made by the layout engine from an IR document of one portrait Letter
//!   section per slip sheet: a level-1 heading with the binder title (then, when asked, up to two
//!   masthead lines and a rule), then the slip list. Without a list of its own ([`Binder::with_slip_list`])
//!   the list is every section with a slip sheet, as up to three lines (title, an optional second
//!   label line, an optional subtitle). A caller's list may add group headers (a label, a rule, or
//!   both; a group is kept with its rows and the list spills by whole group), title-only lines with
//!   a note, an indent, a label column and a page-number column whose text the caller supplies, and a
//!   row may link to a page inside a section or to a front-matter page instead of a slip sheet. The
//!   section the sheet belongs to is marked (highlighted text led by `> `, or a box, bold text or a
//!   tint when asked); every other section's row is a link to its own slip sheet. The slip sheets
//!   are one part of the merge (so the font is embedded once and the links are ordinary named
//!   destinations under the part prefix, `part1:slip-N`), whose pages are interleaved with the
//!   sections' pages.
//! - **INDEX button**: stamped on every page of every section with a slip sheet (not on slip sheets,
//!   not on front matter unless asked). It is added at assembly, to the finished parts, as a second
//!   content stream per page that draws one shared Form `XObject`, plus one link annotation with a
//!   `GoTo` to the first page (or the first slip sheet, or a named section). Why not a reserved zone
//!   in the part's own render: parts are finished files (often rendered and cached on their own), the
//!   merge already holds every page object, and the button needs only the page box and `/Rotate`,
//!   which are in the file; asking the part to reserve a zone would tie every part to its binder.
//!   The cost is that the assembler cannot see a part's footer: the button occupies the band between
//!   `inset` and `inset + height` points from the visual bottom edge (inset 24 points, 28 on a page
//!   shown rotated a quarter turn; height 20), at the visual lower-right corner, so the part's bottom
//!   margin must be at least that deep. The rule is in `CONSUMING.md`. Size, insets, corner radius,
//!   label size, target and the side of the page (right, left, a fixed x, off) are options.
//! - **Outline**: one parent entry (the binder title), under it one entry per section leading to its
//!   slip sheet (or, for a front-matter section that asks for one, to its first page), under that the
//!   section's own outline. A labelled group of the slip list is a parent entry over its sections.
//! - **Viewer settings** (binders only): `/OpenAction [first-page /Fit]`, `/PageMode /UseOutlines`,
//!   `/PageLayout /SinglePage`, `/ViewerPreferences << /DisplayDocTitle true >>`.
//! - **Tagged parts**: every slip sheet keeps its `Sect` element and the sections keep theirs (as
//!   `Part` elements), in page order; each INDEX link is a `Link` element holding an `OBJR` of its
//!   annotation, appended to its section's `Part`. The button itself is an artifact.
//! - **PDF/A and PDF/UA**: supported on the same terms as [`crate::merge_pdfs`]: every section must
//!   be written as PDF/A and tagged, and the faces must be embedded (the button label too), or the
//!   call is refused with a typed error. No PDF/A or PDF/UA validator has been run on the output, so
//!   no conformance is claimed.
//!
//! Output is a pure function of the inputs; dates come from [`Info`]. With the default options the
//! bytes are those the binder wrote before the options existed.

use crate::merge::{
    analyse, assemble, check_parts, remap_items, start, Item, MergeOptions, MergePart, Merger,
    Part, FOREIGN_REF,
};
use crate::nav::Info;
use crate::objects::Objects;
use crate::pdfa::PdfA;
use crate::reader::{get, write_val, Val};
use crate::render::{render_pdf, RenderOptions};
use crate::stamp::{
    annotation, page_content, page_rotation, page_size, Geometry, PageStamp, Side, StampSpec,
};
use crate::syntax::{emu_to_milli, text_string};
use crate::trees::Entry;
use std::collections::{BTreeMap, BTreeSet};
use tool_folio_core::{Emu, FolioError, Ink, Limits, Result, EMU_PER_POINT};
use tool_folio_ir::{
    Block, Body, Document, Heading, Inline, Meta, PageSetup, Pagination, Para, RuleWeight, Section,
    Slots,
};
use tool_folio_layout::{Fonts, ParaStyle, RoleStyle, Theme};

/// Most sections in one binder. Every slip sheet lists every section, so the links grow with the
/// square of this number.
const MAX_SECTIONS: usize = 128;
/// Most rows in a caller's slip list (sections, group headers and lines together).
const MAX_ROWS: usize = 512;
/// Most masthead lines under the binder title.
const MAX_MAST_LINES: usize = 2;
/// Most bytes of text on all the slip sheets together (see `slip_text`): 4 MiB. 128 sections with
/// short titles are about 0.3 MB; the check runs before any layout.
const MAX_SLIP_TEXT: usize = 4 * 1024 * 1024;
/// The default button label and the default text of its link.
const INDEX_LABEL: &str = "INDEX";
const INDEX_ALT: &str = "Go to the first page";
/// Longest button label in bytes.
const MAX_LABEL: usize = 32;
/// The date of the slip sheet document when the caller gave none; it never reaches the output (the
/// slip file's own information dictionary is dropped by the merge).
const SLIP_DATE: &str = "2000-01-01";
/// The slip sheet page: portrait Letter with a one inch margin, in points.
const SLIP_WIDTH: i64 = 612;
const SLIP_HEIGHT: i64 = 792;
const SLIP_MARGIN: i64 = 72;
/// Indent of a row with the indent flag, in points.
const INDENT_PT: i64 = 20;
/// The default lead of the active row.
const LEAD: &str = "> ";
/// Prefix of the theme roles the slip sheets use (a caller's role of the same name is replaced on
/// the slip sheets only).
const ROLE: &str = "folio-slip-";

const BAD_SLIP: FolioError = FolioError::Malformed("slip sheets are not as written");
const BAD_BOX: FolioError = FolioError::Malformed("page box is not as written");

fn pt(p: i64) -> Emu {
    Emu::from_raw(p.saturating_mul(EMU_PER_POINT))
}

/// Where the INDEX button sits on the pages of one section. `non_exhaustive`: match with a
/// wildcard arm.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexPlacement {
    /// The visual lower-right corner, the inset from the right edge (the default for a section
    /// with a slip sheet).
    Right,
    /// The visual lower-left corner, the inset from the left edge.
    Left,
    /// The button's left edge this far from the visual left edge (0 to 2000 points; the button
    /// must fit the page).
    FixedX(Emu),
    /// No button on this section's pages (the default for front matter).
    Off,
}

/// What the INDEX button links to. `non_exhaustive`: match with a wildcard arm.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexTarget {
    /// The first page of the binder (the default).
    FirstPage,
    /// The first page of the first slip sheet.
    FirstSlipSheet,
    /// The first page of section `k` (a front-matter contents page, for example).
    Section(usize),
}

/// The size of the INDEX button. `non_exhaustive`: start from [`IndexStyle::default`] (64 by 20
/// points, a 4 point corner radius, an 8 point label, the bottom inset equal to the side inset)
/// and use the `with_*` methods.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IndexStyle {
    /// Width (16 to 400 points); wider when the label needs it.
    pub width: Emu,
    /// Height (8 to 200 points).
    pub height: Emu,
    /// Inset from the visual bottom edge; `None` is [`BinderOptions::index_inset`].
    pub inset_bottom: Option<Emu>,
    /// Corner radius (0 to half the smaller side).
    pub radius: Emu,
    /// Label size (4 to 72 points, not more than the height).
    pub label_size: Emu,
}

impl Default for IndexStyle {
    fn default() -> Self {
        Self {
            width: pt(64),
            height: pt(20),
            inset_bottom: None,
            radius: pt(4),
            label_size: pt(8),
        }
    }
}

impl IndexStyle {
    /// The same style with another width and height.
    #[must_use]
    pub fn with_size(mut self, width: Emu, height: Emu) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    /// The same style with its own bottom inset.
    #[must_use]
    pub fn with_inset_bottom(mut self, inset: Emu) -> Self {
        self.inset_bottom = Some(inset);
        self
    }

    /// The same style with another corner radius.
    #[must_use]
    pub fn with_radius(mut self, radius: Emu) -> Self {
        self.radius = radius;
        self
    }

    /// The same style with another label size.
    #[must_use]
    pub fn with_label_size(mut self, size: Emu) -> Self {
        self.label_size = size;
        self
    }
}

/// Where a section's outline entry leads. `non_exhaustive`: match with a wildcard arm.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum OutlineTarget {
    /// The first page of the section's slip sheet (the default).
    #[default]
    SlipSheet,
    /// The page of the section's slip sheet that carries its own (marked) row: the same page
    /// unless the list runs over one page.
    RowPage,
}

/// How the active row (the section a slip sheet belongs to) is marked. `non_exhaustive`: start
/// from [`ActiveRow::default`] (highlighted text led by `> `) and use the `with_*` methods.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveRow {
    /// Text before the first line; `None` for none.
    pub lead: Option<String>,
    /// Fill the text's box with the theme's highlight colour (or `tint`).
    pub highlight: bool,
    /// Draw a box (the theme's paragraph box rule) round the row's lines. Not drawn round a row
    /// with a page-number column, which is one line of slots.
    pub boxed: bool,
    /// Set the row in the bold face.
    pub bold: bool,
    /// The highlight colour on the slip sheets, over the theme's.
    pub tint: Option<Ink>,
}

impl Default for ActiveRow {
    fn default() -> Self {
        Self {
            lead: Some(LEAD.to_string()),
            highlight: true,
            boxed: false,
            bold: false,
            tint: None,
        }
    }
}

impl ActiveRow {
    /// The same mark with another lead, or none.
    #[must_use]
    pub fn with_lead(mut self, lead: Option<&str>) -> Self {
        self.lead = lead.map(str::to_string);
        self
    }

    /// The same mark with the highlight on or off.
    #[must_use]
    pub fn with_highlight(mut self, on: bool) -> Self {
        self.highlight = on;
        self
    }

    /// The same mark with a box round the row or not.
    #[must_use]
    pub fn with_box(mut self, on: bool) -> Self {
        self.boxed = on;
        self
    }

    /// The same mark in bold or not.
    #[must_use]
    pub fn with_bold(mut self, on: bool) -> Self {
        self.bold = on;
        self
    }

    /// The same mark with a highlight colour of its own.
    #[must_use]
    pub fn with_tint(mut self, tint: Ink) -> Self {
        self.tint = Some(tint);
        self
    }
}

/// What every slip sheet shows besides the list. `non_exhaustive`: start from
/// [`SlipStyle::default`] (the binder title as a heading, nothing else) and use the `with_*`
/// methods.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct SlipStyle {
    /// Up to two lines under the binder title (an entity, a date).
    pub sub_lines: Vec<String>,
    /// A heavy rule under the masthead.
    pub rule: bool,
    /// A sentence at the foot of every slip page.
    pub footer: Option<String>,
    /// How the sheet's own section is marked.
    pub active: ActiveRow,
}

impl SlipStyle {
    /// The same style with one more masthead line (at most two).
    #[must_use]
    pub fn with_sub_line(mut self, line: &str) -> Self {
        self.sub_lines.push(line.to_string());
        self
    }

    /// The same style with the masthead rule on or off.
    #[must_use]
    pub fn with_rule(mut self, on: bool) -> Self {
        self.rule = on;
        self
    }

    /// The same style with a footer sentence.
    #[must_use]
    pub fn with_footer(mut self, text: &str) -> Self {
        self.footer = Some(text.to_string());
        self
    }

    /// The same style with another mark for the active row.
    #[must_use]
    pub fn with_active(mut self, active: ActiveRow) -> Self {
        self.active = active;
        self
    }
}

/// Where a slip-list row links. `non_exhaustive`: match with a wildcard arm.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlipTarget {
    /// The first page of section `k`'s slip sheet (`k` must have one).
    SlipSheet(usize),
    /// Page `page` (counted from 0) of section `section`: a page inside a section, or a
    /// front-matter page.
    Page {
        /// The section.
        section: usize,
        /// The page within the section, from 0.
        page: usize,
    },
}

/// What a slip-list row is. `non_exhaustive`: match with a wildcard arm.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlipKind<'a> {
    /// Section `k`: its title, second label line and subtitle, linked to its slip sheet (or to
    /// its first page when it is front matter), marked on its own sheet.
    Section(usize),
    /// A group header: a label in bold, a rule under it, or both. Kept on one page with the rows
    /// that follow it, up to the next header.
    Group {
        /// The label.
        label: Option<&'a str>,
        /// A rule under the label.
        rule: bool,
    },
    /// A title-only line in grey: no link (unless a target is given), no slip sheet, no outline
    /// entry.
    Line(&'a str),
}

/// One row of a caller's slip list. `non_exhaustive`: build it with [`SlipEntry::section`],
/// [`SlipEntry::group`], [`SlipEntry::rule`] or [`SlipEntry::line`] and the `with_*` methods.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlipEntry<'a> {
    /// What the row is.
    pub kind: SlipKind<'a>,
    /// Indent the row by 20 points.
    pub indent: bool,
    /// A label column before the title (a number, a letter).
    pub label: Option<&'a str>,
    /// A page-number column at the right edge of the row; the text is the caller's.
    pub page: Option<&'a str>,
    /// A note after the title, in a smaller grey type.
    pub note: Option<&'a str>,
    /// Where the row links; `None` is the row's own target (a section's slip sheet or first page;
    /// a line has none).
    pub target: Option<SlipTarget>,
}

impl<'a> SlipEntry<'a> {
    fn of(kind: SlipKind<'a>) -> Self {
        Self {
            kind,
            indent: false,
            label: None,
            page: None,
            note: None,
            target: None,
        }
    }

    /// A row for section `k`.
    #[must_use]
    pub fn section(k: usize) -> Self {
        Self::of(SlipKind::Section(k))
    }

    /// A group header with a label and no rule.
    #[must_use]
    pub fn group(label: &'a str) -> Self {
        Self::of(SlipKind::Group {
            label: Some(label),
            rule: false,
        })
    }

    /// A group header that is a rule alone.
    #[must_use]
    pub fn rule() -> Self {
        Self::of(SlipKind::Group {
            label: None,
            rule: true,
        })
    }

    /// A title-only line.
    #[must_use]
    pub fn line(text: &'a str) -> Self {
        Self::of(SlipKind::Line(text))
    }

    /// The same header with a rule under its label.
    #[must_use]
    pub fn with_rule(mut self) -> Self {
        if let SlipKind::Group { rule, .. } = &mut self.kind {
            *rule = true;
        }
        self
    }

    /// The same row, indented.
    #[must_use]
    pub fn with_indent(mut self) -> Self {
        self.indent = true;
        self
    }

    /// The same row with a label column.
    #[must_use]
    pub fn with_label(mut self, label: &'a str) -> Self {
        self.label = Some(label);
        self
    }

    /// The same row with a page-number column.
    #[must_use]
    pub fn with_page(mut self, page: &'a str) -> Self {
        self.page = Some(page);
        self
    }

    /// The same row with a note after the title.
    #[must_use]
    pub fn with_note(mut self, note: &'a str) -> Self {
        self.note = Some(note);
        self
    }

    /// The same row linked to `target`.
    #[must_use]
    pub fn with_target(mut self, target: SlipTarget) -> Self {
        self.target = Some(target);
        self
    }
}

/// One section of a binder: a PDF that `tool-folio-pdf` wrote, and the words that describe it on
/// its slip sheet and in the outline. `non_exhaustive`: build it with [`BinderSection::new`] or
/// [`BinderSection::front_matter`].
#[non_exhaustive]
#[derive(Clone, Copy, Debug)]
pub struct BinderSection<'a> {
    /// The title: first line of the section's entry on the slip sheets, and the start of its
    /// outline entry.
    pub title: &'a str,
    /// An optional second label line (shown under the title, and appended to the outline entry).
    pub label: Option<&'a str>,
    /// An optional subtitle line.
    pub subtitle: Option<&'a str>,
    /// The section, as [`crate::render_pdf`] or [`crate::PdfDoc::build`] wrote it.
    pub part: &'a [u8],
    /// A slip sheet before the section (false for front matter: a cover, a contents page).
    pub slip: bool,
    /// An entry in the binder outline (true for a section with a slip sheet, false for front
    /// matter unless asked).
    pub outline: bool,
    /// Where the INDEX button sits on this section's pages; `None` is the default for its kind
    /// (the right corner with a slip sheet, off for front matter).
    pub index: Option<IndexPlacement>,
}

impl<'a> BinderSection<'a> {
    /// A section with a title and no second line or subtitle.
    #[must_use]
    pub fn new(title: &'a str, part: &'a [u8]) -> Self {
        Self {
            title,
            label: None,
            subtitle: None,
            part,
            slip: true,
            outline: true,
            index: None,
        }
    }

    /// Front matter (a cover, a contents page): placed as it is, with no slip sheet before it,
    /// no outline entry and no INDEX button unless asked, and in no slip list unless a row names
    /// it. The title is its outline entry when one is asked for.
    #[must_use]
    pub fn front_matter(title: &'a str, part: &'a [u8]) -> Self {
        Self {
            slip: false,
            outline: false,
            ..Self::new(title, part)
        }
    }

    /// The same section with a second label line.
    #[must_use]
    pub fn with_label(mut self, label: &'a str) -> Self {
        self.label = Some(label);
        self
    }

    /// The same section with a subtitle line.
    #[must_use]
    pub fn with_subtitle(mut self, subtitle: &'a str) -> Self {
        self.subtitle = Some(subtitle);
        self
    }

    /// The same section with an outline entry or without one.
    #[must_use]
    pub fn with_outline_entry(mut self, on: bool) -> Self {
        self.outline = on;
        self
    }

    /// The same section with the INDEX button placed as given on its pages.
    #[must_use]
    pub fn with_index(mut self, placement: IndexPlacement) -> Self {
        self.index = Some(placement);
        self
    }

    /// Where the button sits on this section's pages.
    fn placement(&self) -> IndexPlacement {
        self.index.unwrap_or(if self.slip {
            IndexPlacement::Right
        } else {
            IndexPlacement::Off
        })
    }
}

/// Options for [`assemble_binder`]. Nothing here is read from a clock or the environment.
/// `non_exhaustive`: start from [`BinderOptions::default`] and use the `with_*` methods.
#[non_exhaustive]
#[derive(Clone, Debug)]
pub struct BinderOptions {
    /// Limits for reading the sections and writing the binder.
    pub limits: Limits,
    /// The information dictionary of the binder. A missing title is the binder's own title.
    pub info: Info,
    /// Write PDF/A structure; every section must then have been written as PDF/A.
    pub pdfa: Option<PdfA>,
    /// Make the PDF/UA checks (every section tagged, a title and a language).
    pub pdfua: bool,
    /// The button label (default `INDEX`), at most 32 bytes, in characters the bold sans face has.
    pub index_label: String,
    /// The text of the button's link, for assistive technology (default `Go to the first page`).
    pub index_alt: String,
    /// Distance of the button from the side edge, and from the bottom edge unless
    /// [`IndexStyle::inset_bottom`] is set (default 24 points; 4 points more on a page shown
    /// rotated a quarter turn).
    pub index_inset: Emu,
    /// The size of the button.
    pub index_style: IndexStyle,
    /// What the button links to.
    pub index_target: IndexTarget,
    /// What every slip sheet shows besides the list, and how the active row is marked.
    pub slip: SlipStyle,
    /// Where a section's outline entry leads.
    pub outline_target: OutlineTarget,
}

impl Default for BinderOptions {
    fn default() -> Self {
        Self {
            limits: Limits::default(),
            info: Info::default(),
            pdfa: None,
            pdfua: false,
            index_label: INDEX_LABEL.to_string(),
            index_alt: INDEX_ALT.to_string(),
            index_inset: pt(24),
            index_style: IndexStyle::default(),
            index_target: IndexTarget::FirstPage,
            slip: SlipStyle::default(),
            outline_target: OutlineTarget::SlipSheet,
        }
    }
}

impl BinderOptions {
    /// The same options with other limits.
    #[must_use]
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// The same options with an information dictionary.
    #[must_use]
    pub fn with_info(mut self, info: Info) -> Self {
        self.info = info;
        self
    }

    /// The same options with PDF/A structure.
    #[must_use]
    pub fn with_pdfa(mut self, level: PdfA) -> Self {
        self.pdfa = Some(level);
        self
    }

    /// The same options with the PDF/UA checks on or off.
    #[must_use]
    pub fn with_pdfua(mut self, on: bool) -> Self {
        self.pdfua = on;
        self
    }

    /// The same options with another button label and link text.
    #[must_use]
    pub fn with_index_texts(mut self, label: &str, alt: &str) -> Self {
        self.index_label = label.to_string();
        self.index_alt = alt.to_string();
        self
    }

    /// The same options with another button inset.
    #[must_use]
    pub fn with_index_inset(mut self, inset: Emu) -> Self {
        self.index_inset = inset;
        self
    }

    /// The same options with another button size.
    #[must_use]
    pub fn with_index_style(mut self, style: IndexStyle) -> Self {
        self.index_style = style;
        self
    }

    /// The same options with another button target.
    #[must_use]
    pub fn with_index_target(mut self, target: IndexTarget) -> Self {
        self.index_target = target;
        self
    }

    /// The same options with another slip sheet style.
    #[must_use]
    pub fn with_slip_style(mut self, style: SlipStyle) -> Self {
        self.slip = style;
        self
    }

    /// The same options with another outline target.
    #[must_use]
    pub fn with_outline_target(mut self, target: OutlineTarget) -> Self {
        self.outline_target = target;
        self
    }
}

/// A binder: a title, its sections in order and its options. `non_exhaustive`: build it with
/// [`Binder::new`].
#[non_exhaustive]
#[derive(Clone, Debug)]
pub struct Binder<'a> {
    /// The binder title: heading of every slip sheet, the parent outline entry and, unless the
    /// options carry one, the document title.
    pub title: &'a str,
    /// The sections, in order.
    pub sections: &'a [BinderSection<'a>],
    /// The options.
    pub options: BinderOptions,
    /// The slip list; `None` lists every section with a slip sheet, in order.
    pub list: Option<&'a [SlipEntry<'a>]>,
}

impl<'a> Binder<'a> {
    /// A binder with default options.
    #[must_use]
    pub fn new(title: &'a str, sections: &'a [BinderSection<'a>]) -> Self {
        Self {
            title,
            sections,
            options: BinderOptions::default(),
            list: None,
        }
    }

    /// The same binder with other options.
    #[must_use]
    pub fn with_options(mut self, options: BinderOptions) -> Self {
        self.options = options;
        self
    }

    /// The same binder with a slip list of its own. Every section with a slip sheet must be in
    /// it exactly once; front matter at most once.
    #[must_use]
    pub fn with_slip_list(mut self, list: &'a [SlipEntry<'a>]) -> Self {
        self.list = Some(list);
        self
    }

    /// The rows of the slip list: the caller's, or one per section with a slip sheet.
    fn rows(&self) -> Vec<SlipEntry<'a>> {
        match self.list {
            Some(l) => l.to_vec(),
            None => self
                .sections
                .iter()
                .enumerate()
                .filter(|(_, s)| s.slip)
                .map(|(k, _)| SlipEntry::section(k))
                .collect(),
        }
    }

    /// Per section, the index of its slip sheet.
    fn sheet_of(&self) -> Vec<Option<usize>> {
        let mut next = 0_usize;
        self.sections
            .iter()
            .map(|s| {
                s.slip.then(|| {
                    let at = next;
                    next = next.saturating_add(1);
                    at
                })
            })
            .collect()
    }
}

/// A character that is not shown as text: a control character (a line feed or tab among them), a
/// bidirectional override or isolate, a zero-width or other invisible format character, a line or
/// paragraph separator, a soft hyphen, the combining grapheme joiner or a byte-order mark. Such a
/// character would reach the outline and the slip sheets as it is, and can reorder or hide the
/// text around it.
fn unshown(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{061C}'
                | '\u{180E}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{FEFF}'
                | '\u{FFF9}'..='\u{FFFB}'
        )
}

/// The messages of one text: empty (or only white space), too long, with an unshown character.
type Words = (&'static str, &'static str, &'static str);

fn text_ok(s: &str, max: usize, (empty, long, bad): Words) -> Result<()> {
    if s.trim().is_empty() {
        return Err(FolioError::Invalid(empty));
    }
    if s.len() > max {
        return Err(FolioError::Limit(long));
    }
    if s.chars().any(unshown) {
        return Err(FolioError::Invalid(bad));
    }
    Ok(())
}

fn opt_ok(s: Option<&str>, max: usize, words: Words) -> Result<()> {
    s.map_or(Ok(()), |t| text_ok(t, max, words))
}

/// The bytes of text one row puts on a slip sheet.
fn row_text(b: &Binder<'_>, r: &SlipEntry<'_>) -> usize {
    let own = match r.kind {
        SlipKind::Section(k) => b.sections.get(k).map_or(0, |s| {
            [Some(s.title), s.label, s.subtitle]
                .into_iter()
                .flatten()
                .fold(0_usize, |n, line| n.saturating_add(line.len()))
        }),
        SlipKind::Group { label, .. } => label.map_or(0, str::len),
        SlipKind::Line(text) => text.len(),
    };
    [r.label, r.page, r.note]
        .into_iter()
        .flatten()
        .fold(own, |n, t| n.saturating_add(t.len()))
}

/// The text of one binder: every slip sheet repeats the whole list, so the slip text is the
/// binder title, the masthead, the footer, the active row's lead (set once on each sheet) and
/// every row's lines, times the sheet count. Over [`MAX_SLIP_TEXT`] the layout would run for a
/// long time before the page limit stopped it, so it is refused first.
fn slip_text(b: &Binder<'_>) -> usize {
    let style = &b.options.slip;
    let fixed = style
        .sub_lines
        .iter()
        .map(String::len)
        .chain(style.footer.iter().map(String::len))
        .chain(style.active.lead.iter().map(String::len))
        .fold(b.title.len(), usize::saturating_add);
    let per_sheet = b
        .rows()
        .iter()
        .fold(fixed, |n, r| n.saturating_add(row_text(b, r)));
    let sheets = b.sections.iter().filter(|s| s.slip).count();
    per_sheet.saturating_mul(sheets)
}

const BINDER_TITLE: Words = (
    "empty binder title",
    "binder title length",
    "binder title has a control or invisible character",
);
const INDEX_LABEL_WORDS: Words = (
    "empty index label",
    "index label length",
    "index label has a control or invisible character",
);
const INDEX_ALT_WORDS: Words = (
    "empty index link text",
    "index link text length",
    "index link text has a control or invisible character",
);
const SECTION_TITLE: Words = (
    "empty section title",
    "section title length",
    "section title has a control or invisible character",
);
const SECTION_LABEL: Words = (
    "empty section label",
    "section label length",
    "section label has a control or invisible character",
);
const SECTION_SUBTITLE: Words = (
    "empty section subtitle",
    "section subtitle length",
    "section subtitle has a control or invisible character",
);
const MAST_LINE: Words = (
    "empty masthead line",
    "masthead line length",
    "masthead line has a control or invisible character",
);
const FOOTER: Words = (
    "empty slip footer",
    "slip footer length",
    "slip footer has a control or invisible character",
);
const LEAD_WORDS: Words = (
    "empty active row lead",
    "active row lead length",
    "active row lead has a control or invisible character",
);
const GROUP_LABEL: Words = (
    "empty group label",
    "group label length",
    "group label has a control or invisible character",
);
const ROW_TEXT: Words = (
    "empty slip line",
    "slip line length",
    "slip line has a control or invisible character",
);
const ROW_LABEL: Words = (
    "empty slip row label",
    "slip row label length",
    "slip row label has a control or invisible character",
);
const ROW_PAGE: Words = (
    "empty slip row page number",
    "slip row page number length",
    "slip row page number has a control or invisible character",
);
const ROW_NOTE: Words = (
    "empty slip row note",
    "slip row note length",
    "slip row note has a control or invisible character",
);

fn check_section(s: &BinderSection<'_>, max: usize) -> Result<()> {
    text_ok(s.title, max, SECTION_TITLE)?;
    opt_ok(s.label, max, SECTION_LABEL)?;
    opt_ok(s.subtitle, max, SECTION_SUBTITLE)?;
    if let Some(IndexPlacement::FixedX(x)) = s.index {
        const FIXED: &str = "index fixed x must be 0 to 2000 points";
        if !(0..=2_000_000).contains(&milli_or(x, FIXED)?) {
            return Err(FolioError::Invalid(FIXED));
        }
    }
    Ok(())
}

fn check_style(style: &SlipStyle, max: usize) -> Result<()> {
    if style.sub_lines.len() > MAX_MAST_LINES {
        return Err(FolioError::Invalid("more than two masthead lines"));
    }
    for line in &style.sub_lines {
        text_ok(line, max, MAST_LINE)?;
    }
    opt_ok(style.footer.as_deref(), max, FOOTER)?;
    opt_ok(style.active.lead.as_deref(), max, LEAD_WORDS)
}

/// A target names a section that exists; a slip-sheet target names one with a slip sheet. The
/// page of a page target is checked against the section once it is read.
fn check_target(b: &Binder<'_>, t: SlipTarget) -> Result<()> {
    let section = match t {
        SlipTarget::SlipSheet(k) | SlipTarget::Page { section: k, .. } => k,
    };
    let Some(s) = b.sections.get(section) else {
        return Err(FolioError::Invalid("slip target names no section"));
    };
    if matches!(t, SlipTarget::SlipSheet(_)) && !s.slip {
        return Err(FolioError::Invalid(
            "slip target names a section without a slip sheet",
        ));
    }
    Ok(())
}

fn check_row(b: &Binder<'_>, r: &SlipEntry<'_>, max: usize) -> Result<()> {
    match r.kind {
        SlipKind::Section(k) => {
            if k >= b.sections.len() {
                return Err(FolioError::Invalid("slip row names no section"));
            }
        }
        SlipKind::Group { label, rule } => {
            match label {
                Some(l) => text_ok(l, max, GROUP_LABEL)?,
                None if !rule => return Err(FolioError::Invalid("empty group header")),
                None => {}
            }
            if r.indent
                || r.label.is_some()
                || r.page.is_some()
                || r.note.is_some()
                || r.target.is_some()
            {
                return Err(FolioError::Invalid(
                    "a group header takes no indent, label, page, note or link",
                ));
            }
        }
        SlipKind::Line(text) => text_ok(text, max, ROW_TEXT)?,
    }
    opt_ok(r.label, max, ROW_LABEL)?;
    opt_ok(r.page, max, ROW_PAGE)?;
    opt_ok(r.note, max, ROW_NOTE)?;
    r.target.map_or(Ok(()), |t| check_target(b, t))
}

/// The rows are within their limits and every section with a slip sheet is listed exactly once
/// (front matter at most once).
fn check_rows(b: &Binder<'_>, rows: &[SlipEntry<'_>], max: usize) -> Result<()> {
    if rows.is_empty() {
        return Err(FolioError::Invalid("slip list is empty"));
    }
    if rows.len() > MAX_ROWS {
        return Err(FolioError::Limit("slip list rows"));
    }
    let mut seen: BTreeMap<usize, usize> = BTreeMap::new();
    for r in rows {
        check_row(b, r, max)?;
        if let SlipKind::Section(k) = r.kind {
            seen.entry(k)
                .and_modify(|n| *n = n.saturating_add(1))
                .or_insert(1);
        }
    }
    for (k, s) in b.sections.iter().enumerate() {
        match (s.slip, seen.get(&k).copied().unwrap_or(0)) {
            (true, 0) => {
                return Err(FolioError::Invalid(
                    "a section with a slip sheet is not in the slip list",
                ))
            }
            (_, n) if n > 1 => return Err(FolioError::Invalid("a section is listed twice")),
            _ => {}
        }
    }
    Ok(())
}

fn check_binder(b: &Binder<'_>) -> Result<()> {
    let o = &b.options;
    let max = o.limits.max_name_bytes().saturating_mul(8);
    if b.sections.is_empty() {
        return Err(FolioError::Invalid("binder has no sections"));
    }
    if b.sections.len() > MAX_SECTIONS || b.sections.len() >= o.limits.max_zip_entries() {
        return Err(FolioError::Limit("section count"));
    }
    text_ok(b.title, max, BINDER_TITLE)?;
    text_ok(&o.index_label, MAX_LABEL, INDEX_LABEL_WORDS)?;
    text_ok(&o.index_alt, max, INDEX_ALT_WORDS)?;
    for s in b.sections {
        check_section(s, max)?;
    }
    if !b.sections.iter().any(|s| s.slip) {
        return Err(FolioError::Invalid(
            "binder has no section with a slip sheet",
        ));
    }
    if let IndexTarget::Section(k) = o.index_target {
        if k >= b.sections.len() {
            return Err(FolioError::Invalid("index target names no section"));
        }
    }
    check_style(&o.slip, max)?;
    check_rows(b, &b.rows(), max)?;
    if slip_text(b) > MAX_SLIP_TEXT {
        return Err(FolioError::Limit("slip sheet text"));
    }
    Ok(())
}

/// `e` in thousandths of a point; a length too large to convert is out of every range, so it is
/// refused with the message of the value it is (`Invalid(what)`), as a value just out of range is.
fn milli_or(e: Emu, what: &'static str) -> Result<i64> {
    emu_to_milli(e).map_err(|_| FolioError::Invalid(what))
}

/// The button geometry of the options, in thousandths of a point (ranges are checked by
/// `StampSpec::new`; a value too large to convert is refused here with the same message, in the
/// order the ranges are checked).
fn geometry(o: &BinderOptions) -> Result<Geometry> {
    const INSET: &str = "index inset must be 0 to 200 points";
    let st = &o.index_style;
    let width = milli_or(st.width, "index width must be 16 to 400 points")?;
    let height = milli_or(st.height, "index height must be 8 to 200 points")?;
    let inset_x = milli_or(o.index_inset, INSET)?;
    let inset_y = match st.inset_bottom {
        Some(e) => milli_or(e, INSET)?,
        None => inset_x,
    };
    Ok(Geometry {
        width,
        height,
        inset_x,
        inset_y,
        radius: milli_or(
            st.radius,
            "index corner radius must be 0 to half the smaller side",
        )?,
        label_size: milli_or(
            st.label_size,
            "index label size must be 4 to 72 points and not more than the height",
        )?,
    })
}

/// The outline text of a section: its title, then its second label line after a space.
fn outline_title(s: &BinderSection<'_>) -> String {
    match s.label {
        Some(l) => format!("{} {l}", s.title),
        None => s.title.to_string(),
    }
}

fn merge_options(b: &Binder<'_>) -> MergeOptions {
    let mut info = b.options.info.clone();
    if info.title.is_none() {
        info.title = Some(b.title.to_string());
    }
    MergeOptions {
        limits: b.options.limits,
        info,
        pdfa: b.options.pdfa,
        pdfua: b.options.pdfua,
    }
}

fn keep(next: bool) -> Pagination {
    Pagination {
        keep_with_next: next,
        ..Pagination::default()
    }
}

/// The look of one list row beyond the base style: bold text, a box, an indent, kept with the
/// next block. All false is the base style (no role). Four independent switches by design: each
/// is one word of the role name and one field of its style.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct RowLook {
    bold: bool,
    boxed: bool,
    indent: bool,
    keep: bool,
}

impl RowLook {
    /// The theme role of the row: none for a plain row, else a name built from its flags (the
    /// roles are put into the slip theme by `slip_theme`).
    fn role(self) -> String {
        if self == Self::default() {
            return String::new();
        }
        format!(
            "{ROLE}row{}{}{}{}",
            if self.bold { "-bold" } else { "" },
            if self.boxed { "-box" } else { "" },
            if self.indent { "-indent" } else { "" },
            if self.keep { "-keep" } else { "" }
        )
    }

    /// Every look there is.
    fn all() -> impl Iterator<Item = Self> {
        (0..16_u8).map(|n| Self {
            bold: n & 8 != 0,
            boxed: n & 4 != 0,
            indent: n & 2 != 0,
            keep: n & 1 != 0,
        })
    }
}

/// A role of a size and a colour (`None` keeps the base), with paragraph settings.
fn styled(size: Option<Emu>, ink: Option<Ink>, para: ParaStyle) -> RoleStyle {
    RoleStyle {
        size,
        ink,
        para,
        ..RoleStyle::default()
    }
}

/// The roles of the masthead, the group headers, the lines, the notes and the footer.
fn fixed_roles(theme: &Theme) -> [(String, RoleStyle); 6] {
    let grey = Some(Ink::Gray(110));
    let plain = ParaStyle::default();
    let kept = |space_before: Option<Emu>, space_after: Option<Emu>| ParaStyle {
        space_before,
        space_after,
        keep_with_next: true,
        ..plain
    };
    // The rule is drawn as a fill-in blank of a small size: a line a quarter point thick (a
    // twentieth of the size) in the theme's rule colour, that a paragraph may keep with the
    // next block (a `Rule` block has no pagination).
    let rows: [(&str, RoleStyle); 6] = [
        ("sub", styled(Some(pt(10)), None, plain)),
        (
            "group",
            RoleStyle {
                bold: true,
                ..styled(Some(pt(13)), None, kept(Some(pt(8)), None))
            },
        ),
        (
            "rule",
            styled(
                Some(pt(5)),
                Some(theme.chrome_rules.ink),
                kept(None, Some(pt(4))),
            ),
        ),
        ("line", styled(None, grey, plain)),
        ("note", styled(Some(theme.chrome_size), grey, plain)),
        ("footer", styled(Some(theme.chrome_size), grey, plain)),
    ];
    rows.map(|(name, r)| (format!("{ROLE}{name}"), r))
}

/// The caller's theme with the roles the slip sheets use added, and the highlight tint applied.
fn slip_theme(theme: &Theme, style: &SlipStyle) -> Theme {
    let mut t = theme.clone();
    if let Some(tint) = style.active.tint {
        t.highlight_ink = tint;
    }
    for (name, r) in fixed_roles(theme) {
        t.roles.insert(name, r);
    }
    for look in RowLook::all() {
        let name = look.role();
        if name.is_empty() {
            continue;
        }
        t.roles.insert(
            name,
            RoleStyle {
                bold: look.bold,
                para: ParaStyle {
                    indent_left: if look.indent {
                        pt(INDENT_PT)
                    } else {
                        Emu::ZERO
                    },
                    keep_with_next: look.keep,
                    boxed: look.boxed,
                    ..ParaStyle::default()
                },
                ..RoleStyle::default()
            },
        );
    }
    t
}

/// The layout of a binder's slip sheets, decided from the sections and the list before any
/// part is read.
struct Shape<'a> {
    rows: Vec<SlipEntry<'a>>,
    /// Per row, whether it keeps with the next (a group header, or a row of a group that is not
    /// its last).
    keeps: Vec<bool>,
    /// Per section, its slip sheet.
    sheet_of: Vec<Option<usize>>,
    /// Per sheet, its section.
    section_of: Vec<usize>,
    /// Per section, where the button sits.
    placements: Vec<IndexPlacement>,
    /// `(row, section, page)` of every row linked to a page: its anchor is `tgt-<row>`.
    retargets: Vec<(usize, usize, usize)>,
    /// The outline, in order.
    outline: Vec<Node>,
}

/// One entry of the binder outline under the title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Node {
    /// Section `k`.
    Section(usize),
    /// A labelled group of the slip list over its sections.
    Group(String, Vec<usize>),
}

/// Per row, whether it keeps with the next row: a header keeps with its first row, and a row of a
/// group keeps with the next row of the same group.
fn keeps(rows: &[SlipEntry<'_>]) -> Vec<bool> {
    let is_group = |r: &SlipEntry<'_>| matches!(r.kind, SlipKind::Group { .. });
    let mut inside = false;
    rows.iter()
        .enumerate()
        .map(|(i, r)| {
            let next_row = rows.get(i.saturating_add(1)).is_some_and(|n| !is_group(n));
            if is_group(r) {
                inside = true;
                next_row
            } else {
                inside && next_row
            }
        })
        .collect()
}

/// The outline nodes: front matter (with an entry) before the first listed section, the list's
/// groups and sections in list order, then the rest.
fn outline_nodes(b: &Binder<'_>, rows: &[SlipEntry<'_>]) -> Vec<Node> {
    let listed: BTreeSet<usize> = rows
        .iter()
        .filter_map(|r| match r.kind {
            SlipKind::Section(k) => Some(k),
            _ => None,
        })
        .collect();
    let first = listed.iter().next().copied();
    let wants = |k: usize| b.sections.get(k).is_some_and(|s| s.outline);
    let unlisted = |before: bool| {
        (0..b.sections.len())
            .filter(|k| !listed.contains(k) && wants(*k))
            .filter(move |k| first.is_none_or(|f| (*k < f) == before))
            .map(Node::Section)
    };
    let mut nodes: Vec<Node> = unlisted(true).collect();
    let mut group: Option<(String, Vec<usize>)> = None;
    let flush = |group: &mut Option<(String, Vec<usize>)>, nodes: &mut Vec<Node>| {
        if let Some((label, members)) = group.take() {
            if !members.is_empty() {
                nodes.push(Node::Group(label, members));
            }
        }
    };
    for r in rows {
        match r.kind {
            SlipKind::Group { label, .. } => {
                flush(&mut group, &mut nodes);
                group = label.map(|l| (l.to_string(), Vec::new()));
            }
            SlipKind::Section(k) if wants(k) => match &mut group {
                Some((_, members)) => members.push(k),
                None => nodes.push(Node::Section(k)),
            },
            SlipKind::Section(_) | SlipKind::Line(_) => {}
        }
    }
    flush(&mut group, &mut nodes);
    nodes.extend(unlisted(false));
    nodes
}

fn shape<'a>(b: &Binder<'a>) -> Shape<'a> {
    let rows = b.rows();
    let sheet_of = b.sheet_of();
    let section_of = sheet_of
        .iter()
        .enumerate()
        .filter_map(|(k, s)| s.map(|_| k))
        .collect();
    let retargets = rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| match r.target {
            Some(SlipTarget::Page { section, page }) => Some((i, section, page)),
            Some(SlipTarget::SlipSheet(_)) => None,
            None => match r.kind {
                // A row of a front-matter section leads to its first page.
                SlipKind::Section(k) if !sheet_of.get(k).is_some_and(Option::is_some) => {
                    Some((i, k, 0))
                }
                _ => None,
            },
        })
        .collect();
    Shape {
        keeps: keeps(&rows),
        outline: outline_nodes(b, &rows),
        placements: b.sections.iter().map(BinderSection::placement).collect(),
        rows,
        sheet_of,
        section_of,
        retargets,
    }
}

/// What one slip sheet needs to lay out its rows.
struct SheetCx<'b, 'a> {
    b: &'b Binder<'a>,
    shape: &'b Shape<'a>,
    /// The sheet's index and its section.
    sheet: usize,
    active: usize,
}

impl SheetCx<'_, '_> {
    /// The link target of row `r` (index `i`), as an IR target: `None` for the row's own section.
    fn href(&self, i: usize, r: &SlipEntry<'_>) -> Option<String> {
        let page = || Some(format!("#tgt-{i}"));
        match r.target {
            Some(SlipTarget::SlipSheet(k)) => self.sheet_href(k),
            Some(SlipTarget::Page { .. }) => page(),
            None => match r.kind {
                SlipKind::Section(k) if k == self.active => None,
                SlipKind::Section(k) => self.sheet_href(k).or_else(page),
                _ => None,
            },
        }
    }

    fn sheet_href(&self, k: usize) -> Option<String> {
        self.shape
            .sheet_of
            .get(k)
            .copied()
            .flatten()
            .map(|s| format!("#slip-{s}"))
    }

    fn para(role: String, inlines: Vec<Inline>, next: bool) -> Block {
        Block::Para(Para {
            role,
            inlines,
            pagination: keep(next),
            align: None,
        })
    }

    /// The look of the lines of row `r`: the active row's bold and box (no box round a row with
    /// a page column, whose first line is one line of slots and draws none), the row's indent.
    fn look(&self, r: &SlipEntry<'_>, active: bool) -> RowLook {
        let style = &self.b.options.slip.active;
        RowLook {
            bold: active && style.bold,
            boxed: active && style.boxed && r.page.is_none(),
            indent: r.indent,
            keep: false,
        }
    }

    /// The first line of a row: a paragraph, or one line of slots when the row has a page
    /// column (the title at the left, the page text at the right, on one baseline; the slots
    /// take their keep from the role).
    fn first_line(r: &SlipEntry<'_>, (inlines, look, next): (Vec<Inline>, RowLook, bool)) -> Block {
        match r.page {
            Some(page) => Block::Slots(Slots {
                role: RowLook { keep: next, ..look }.role(),
                left: inlines,
                centre: Vec::new(),
                right: vec![Inline::Text(page.to_string())],
            }),
            None => Self::para(look.role(), inlines, next),
        }
    }

    /// The blocks of a group header: its label (bold) and its rule, kept with what follows.
    fn group_blocks(label: Option<&str>, rule: bool, next: bool) -> Vec<Block> {
        let mut out = Vec::new();
        if let Some(l) = label {
            out.push(Self::para(
                format!("{ROLE}group"),
                vec![Inline::Text(l.to_string())],
                rule || next,
            ));
        }
        if rule {
            let width = pt(SLIP_WIDTH.saturating_sub(SLIP_MARGIN.saturating_mul(2)));
            out.push(Self::para(
                format!("{ROLE}rule"),
                vec![Inline::Blank(width)],
                next,
            ));
        }
        out
    }

    /// The text of a row's first line before its title: the label column and (active row) the
    /// lead.
    fn prefix(&self, r: &SlipEntry<'_>, active: bool) -> Vec<Inline> {
        let mut out = Vec::new();
        if let Some(l) = r.label {
            out.push(Inline::Text(format!("{l}  ")));
        }
        if active {
            if let Some(lead) = &self.b.options.slip.active.lead {
                out.push(Inline::Text(lead.clone()));
            }
        }
        out
    }

    fn note(r: &SlipEntry<'_>) -> Option<Inline> {
        r.note.map(|n| Inline::Run {
            role: format!("{ROLE}note"),
            text: format!(" {n}"),
        })
    }

    /// A title-only line (grey), linked when a target is given.
    fn line_blocks(&self, i: usize, r: &SlipEntry<'_>, text: &str, next: bool) -> Vec<Block> {
        let mut inlines = self.prefix(r, false);
        inlines.push(match self.href(i, r) {
            Some(target) => Inline::Link {
                target,
                text: text.to_string(),
            },
            None => Inline::Run {
                role: format!("{ROLE}line"),
                text: text.to_string(),
            },
        });
        inlines.extend(Self::note(r));
        vec![Self::first_line(r, (inlines, self.look(r, false), next))]
    }

    /// The lines of section `k` on this sheet: the marked text (its own sheet) or links.
    fn section_blocks(&self, i: usize, r: &SlipEntry<'_>, k: usize, next: bool) -> Vec<Block> {
        let Some(sec) = self.b.sections.get(k) else {
            return Vec::new();
        };
        let active = k == self.active;
        let href = self.href(i, r);
        let style = &self.b.options.slip.active;
        let lines: Vec<&str> = [Some(sec.title), sec.label, sec.subtitle]
            .into_iter()
            .flatten()
            .collect();
        let count = lines.len();
        let look = self.look(r, active);
        lines
            .into_iter()
            .enumerate()
            .map(|(j, line)| {
                let last = j.saturating_add(1) == count;
                let mut inlines = Vec::new();
                if j == 0 {
                    if active && self.b.options.outline_target == OutlineTarget::RowPage {
                        inlines.push(Inline::Anchor(format!("row-{}", self.sheet)));
                    }
                    inlines.extend(self.prefix(r, active));
                }
                // On its own sheet the row is the mark: with the highlight on, it is highlighted
                // and not linked, even when the row has a target of its own (a link would drop
                // the highlight); the target's link is on every other sheet.
                inlines.push(match (&href, active && style.highlight) {
                    (_, true) => Inline::Highlight(line.to_string()),
                    (Some(target), false) => Inline::Link {
                        target: target.clone(),
                        text: line.to_string(),
                    },
                    (None, false) => Inline::Text(line.to_string()),
                });
                if j == 0 {
                    inlines.extend(Self::note(r));
                }
                let keep_next = !last || next;
                if j == 0 {
                    Self::first_line(r, (inlines, look, keep_next))
                } else {
                    Self::para(look.role(), inlines, keep_next)
                }
            })
            .collect()
    }

    /// The blocks of row `i`.
    fn row_blocks(&self, i: usize, r: &SlipEntry<'_>) -> Vec<Block> {
        let next = self.shape.keeps.get(i).copied().unwrap_or(false);
        match r.kind {
            SlipKind::Section(k) => self.section_blocks(i, r, k, next),
            SlipKind::Group { label, rule } => Self::group_blocks(label, rule, next),
            SlipKind::Line(text) => self.line_blocks(i, r, text, next),
        }
    }

    /// The whole sheet: the masthead, then every row.
    fn blocks(&self) -> Vec<Block> {
        let style = &self.b.options.slip;
        let mut inlines = vec![Inline::Anchor(format!("slip-{}", self.sheet))];
        if self.sheet == 0 {
            // The anchors of the page-linked rows live on the first sheet; the merge points
            // their destinations at the pages they name.
            inlines.extend(
                self.shape
                    .retargets
                    .iter()
                    .map(|(i, _, _)| Inline::Anchor(format!("tgt-{i}"))),
            );
        }
        inlines.push(Inline::Text(self.b.title.to_string()));
        let mut blocks = vec![Block::Heading(Heading {
            level: 1,
            inlines,
            pagination: Pagination::default(),
        })];
        for line in &style.sub_lines {
            blocks.push(Self::para(
                format!("{ROLE}sub"),
                vec![Inline::Text(line.clone())],
                false,
            ));
        }
        if style.rule {
            blocks.push(Block::Rule(RuleWeight::Heavy));
        }
        for (i, r) in self.shape.rows.iter().enumerate() {
            blocks.extend(self.row_blocks(i, r));
        }
        blocks
    }
}

/// The IR document of the slip sheets: one portrait Letter section each.
fn slip_document(b: &Binder<'_>, shape: &Shape<'_>, meta: Meta) -> Result<Document> {
    let page = PageSetup {
        width: Emu::from_points(SLIP_WIDTH)?,
        height: Emu::from_points(SLIP_HEIGHT)?,
        margin: Emu::from_points(SLIP_MARGIN)?,
    };
    let mut sections = Vec::new();
    for (sheet, active) in shape.section_of.iter().copied().enumerate() {
        let cx = SheetCx {
            b,
            shape,
            sheet,
            active,
        };
        let mut section = Section::new(page, cx.blocks());
        if let Some(text) = &b.options.slip.footer {
            section.footer = vec![SheetCx::para(
                format!("{ROLE}footer"),
                vec![Inline::Text(text.clone())],
                false,
            )];
        }
        sections.push(section);
    }
    Ok(Document {
        meta,
        body: Body::Flow(sections),
    })
}

fn render_slip(
    b: &Binder<'_>,
    shape: &Shape<'_>,
    fonts: &Fonts<'_>,
    theme: &Theme,
    tagged: bool,
) -> Result<Vec<u8>> {
    let info = &b.options.info;
    let meta = Meta {
        title: b.title.to_string(),
        author: info.author.clone().unwrap_or_default(),
        date: info
            .creation_date
            .clone()
            .unwrap_or_else(|| SLIP_DATE.to_string()),
        lang: info.lang.clone().unwrap_or_else(|| "en".to_string()),
    };
    let doc = slip_document(b, shape, meta)?;
    let opts = RenderOptions {
        limits: b.options.limits,
        tagged,
        pdfa: b.options.pdfa,
        pdfua: b.options.pdfua,
        ..RenderOptions::default()
    };
    let theme = slip_theme(theme, &b.options.slip);
    render_pdf(&doc, fonts, &theme, &opts)
}

/// Every page target names a page the section has.
fn check_pages(shape: &Shape<'_>, sections: &[Part]) -> Result<()> {
    for (_, section, page) in &shape.retargets {
        let pages = sections.get(*section).map_or(0, |p| p.pages.len());
        if *page >= pages {
            return Err(FolioError::Invalid(
                "slip target page is past the end of its section",
            ));
        }
    }
    Ok(())
}

/// Join sections that `tool-folio-pdf` wrote into one binder, with a slip sheet before each
/// section, an INDEX button on every section page, a binder outline and viewer settings; see the
/// module documentation. `fonts` and `theme` set the slip sheets and the button label (the bold
/// sans face).
///
/// # Errors
/// `Invalid` for no sections, no section with a slip sheet, an empty or white-space-only title,
/// label, subtitle, masthead line, footer, lead or slip-list text, a text with a control or
/// invisible character (a line feed, a bidirectional override, a zero-width character), a slip
/// list that does not name every section with a slip sheet exactly once, a row or target that
/// names no section (or a page a section does not have), a button geometry value outside its
/// range, bad information values or a PDF/UA binder without tagged sections, title or language,
/// or a page too small for the button; `Unsupported` for a section this crate did not write,
/// sections that mix tagged and untagged files, a PDF/A binder with a section that is not PDF/A
/// or with a standard-14 face, a character the faces cannot show, or a row with a page column
/// whose title does not fit one line; `Malformed` for a damaged or modified section; `Limit` past
/// the limits (section count, slip list rows, file size, pages, bookmarks, links per page, text
/// lengths, the total text of the slip sheets, 4 MiB); a section with an action other than a
/// `GoTo` or `URI` link, or a page without content or resources, is refused (`Unsupported`,
/// `Malformed`).
pub fn assemble_binder(b: &Binder<'_>, fonts: &Fonts<'_>, theme: &Theme) -> Result<Vec<u8>> {
    check_binder(b)?;
    let shape = shape(b);
    let opts = merge_options(b);
    let limits = &opts.limits;
    let stamp = StampSpec::new(
        fonts,
        (&b.options.index_label, &b.options.index_alt),
        geometry(&b.options)?,
        (limits, opts.pdfa.is_some()),
    )?;
    let outline: Vec<String> = b.sections.iter().map(outline_title).collect();
    let given: Vec<MergePart<'_>> = b
        .sections
        .iter()
        .zip(&outline)
        .map(|(s, t)| MergePart {
            title: t,
            bytes: s.part,
        })
        .collect();
    check_parts(&given, limits)?;
    let meta = start(&opts)?;
    let sections = given
        .iter()
        .map(|m| analyse(m.bytes, limits))
        .collect::<Result<Vec<_>>>()?;
    check_pages(&shape, &sections)?;
    let tagged = sections.first().is_some_and(|p| p.tags.is_some());
    let slip = analyse(&render_slip(b, &shape, fonts, theme, tagged)?, limits)?;
    let mut parts = vec![slip];
    parts.extend(sections);
    let plan = make_plan(&mut parts, stamp, (&shape, &b.options))?;
    let mut titles: Vec<&str> = vec![b.title];
    titles.extend(outline.iter().map(String::as_str));
    assemble(&meta, (parts, titles), &opts, Some(plan))
}

/// How the binder orders and adds to the parts: part 0 is the slip sheets, part `k + 1` section `k`.
pub(crate) struct Plan {
    /// The merged page order: `(part, page index within the part)`.
    pub(crate) order: Vec<(usize, usize)>,
    /// The inverse of `order`.
    pub(crate) pos: BTreeMap<(usize, usize), usize>,
    /// First page of each slip sheet within part 0.
    starts: Vec<usize>,
    /// Per section, its slip sheet.
    sheet_of: Vec<Option<usize>>,
    /// The `Sect` element of each slip sheet in the slip part (tagged output).
    sects: Vec<usize>,
    /// The `Document` element of the slip part, dissolved into the binder's own.
    dissolved: Option<usize>,
    stamp: StampSpec,
    /// Per section, where the button sits.
    placements: Vec<IndexPlacement>,
    target: IndexTarget,
    /// Destination name of the slip part to `(part, page)` it leads to instead of its own page.
    retargets: BTreeMap<Vec<u8>, (usize, usize)>,
    outline: Vec<Node>,
    /// Section entries lead to the slip page carrying the section's row (`row-N`).
    row_pages: bool,
}

impl Plan {
    /// Where a named destination of part `part` leads instead of its own page, if anywhere.
    pub(crate) fn retarget(&self, part: usize, name: &[u8]) -> Option<(usize, usize)> {
        if part != 0 {
            return None;
        }
        self.retargets.get(name).copied()
    }
}

fn refs_of(v: Option<&Val>) -> Result<Vec<usize>> {
    match v {
        Some(Val::Arr(a)) => a
            .iter()
            .map(|x| match x {
                Val::Ref(n) => Ok(*n),
                _ => Err(BAD_SLIP),
            })
            .collect(),
        _ => Err(BAD_SLIP),
    }
}

/// The index within the slip part of the page the named destination `name` leads to.
fn slip_page(slip: &Part, name: &[u8]) -> Result<usize> {
    let dest = slip
        .dests
        .iter()
        .find(|(nm, _)| nm == name)
        .map(|(_, d)| d)
        .ok_or(BAD_SLIP)?;
    let Val::Arr(a) = dest else {
        return Err(BAD_SLIP);
    };
    let Some(Val::Ref(pg)) = a.first() else {
        return Err(BAD_SLIP);
    };
    slip.pages.iter().position(|p| p == pg).ok_or(BAD_SLIP)
}

/// The index within the slip part of the first page of each slip sheet, from the named
/// destinations `slip-N`.
fn slip_starts(slip: &Part, n: usize) -> Result<Vec<usize>> {
    let mut starts: Vec<usize> = Vec::new();
    for k in 0..n {
        let at = slip_page(slip, format!("slip-{k}").as_bytes())?;
        if starts.last().is_some_and(|prev| *prev >= at) || (k == 0 && at != 0) {
            return Err(BAD_SLIP);
        }
        starts.push(at);
    }
    Ok(starts)
}

fn make_plan(
    parts: &mut [Part],
    stamp: StampSpec,
    (shape, o): (&Shape<'_>, &BinderOptions),
) -> Result<Plan> {
    let n = shape.section_of.len();
    let slip = parts.first_mut().ok_or(BAD_SLIP)?;
    if !slip.labels.is_empty() {
        return Err(BAD_SLIP);
    }
    let starts = slip_starts(slip, n)?;
    let (mut sects, mut dissolved) = (Vec::new(), None);
    if let Some(t) = &slip.tags {
        sects = refs_of(slip.p.dict(t.doc).ok().and_then(|d| get(d, "K")))?;
        if sects.len() != n {
            return Err(BAD_SLIP);
        }
        dissolved = Some(t.doc);
    }
    if let Some(doc) = dissolved {
        slip.skip.insert(doc);
    }
    let slip_pages = slip.pages.len();
    let mut order = Vec::new();
    for (k, sheet) in shape.sheet_of.iter().enumerate() {
        if let Some(s) = sheet {
            let from = *starts.get(*s).ok_or(BAD_SLIP)?;
            let to = starts
                .get(s.saturating_add(1))
                .copied()
                .unwrap_or(slip_pages);
            order.extend((from..to).map(|i| (0, i)));
        }
        let own = parts.get(k.saturating_add(1)).ok_or(BAD_SLIP)?.pages.len();
        order.extend((0..own).map(|i| (k.saturating_add(1), i)));
    }
    let pos = order
        .iter()
        .enumerate()
        .map(|(at, key)| (*key, at))
        .collect();
    let retargets = shape
        .retargets
        .iter()
        .map(|(i, section, page)| {
            (
                format!("tgt-{i}").into_bytes(),
                (section.saturating_add(1), *page),
            )
        })
        .collect();
    Ok(Plan {
        order,
        pos,
        starts,
        sheet_of: shape.sheet_of.clone(),
        sects,
        dissolved,
        stamp,
        placements: shape.placements.clone(),
        target: o.index_target,
        retargets,
        outline: shape.outline.clone(),
        row_pages: o.outline_target == OutlineTarget::RowPage,
    })
}

/// What a binder made once the objects were numbered.
pub(crate) struct BinderState {
    form: usize,
    /// Per part, the stamp objects of each (old) page.
    stamps: Vec<BTreeMap<usize, PageStamp>>,
    /// Per part, the `Link` structure elements to append to its `Document` element.
    links: Vec<Vec<usize>>,
    /// `(parent tree key, Link element)` of every button link.
    entries: Vec<(i64, usize)>,
    /// The first page of the binder (the open action).
    open: usize,
    dissolved: Option<usize>,
}

/// What a binder does to the objects of one part.
pub(crate) struct BinderPart<'a> {
    pub(crate) stamps: Option<&'a BTreeMap<usize, PageStamp>>,
    pub(crate) form: usize,
    pub(crate) link_kids: &'a [usize],
    /// The reference to a `Document` element that no longer exists.
    pub(crate) dissolved: Option<Val>,
}

impl BinderState {
    pub(crate) fn part(&self, i: usize) -> BinderPart<'_> {
        BinderPart {
            stamps: self.stamps.get(i),
            form: self.form,
            link_kids: self.links.get(i).map_or(&[], Vec::as_slice),
            dissolved: if i == 0 {
                self.dissolved.map(Val::Ref)
            } else {
                None
            },
        }
    }
}

/// Where the stamp objects of one section go.
struct Site<'a> {
    part: &'a Part,
    map: &'a BTreeMap<usize, usize>,
    side: Side,
}

/// The stamps of one section's pages and its `(parent tree key, Link element)` pairs.
type Stamped = (BTreeMap<usize, PageStamp>, Vec<(i64, usize)>);

/// Make the stamp objects of one section; returns its stamps and its `Link` elements.
fn stamp_section(
    o: &mut Objects,
    site: &Site<'_>,
    key: &mut i64,
    st: &StampState<'_>,
) -> Result<Stamped> {
    let mut stamps = BTreeMap::new();
    let mut links = Vec::new();
    for old in &site.part.pages {
        let page = site.part.p.dict(*old)?;
        let place = st
            .spec
            .place_at(page_size(page)?, page_rotation(page)?, site.side)?;
        let content = o.add(page_content(&place, st.tagged))?;
        let this = st.tagged.then_some(*key);
        let annot = o.add(annotation(
            &place,
            st.spec,
            (st.home, &st.top),
            (st.print, this),
        ))?;
        if let (Some(k), Some(t)) = (this, &site.part.tags) {
            let doc = site.map.get(&t.doc).ok_or(FOREIGN_REF)?;
            let pg = site.map.get(old).ok_or(FOREIGN_REF)?;
            let body = format!(
                "<< /Type /StructElem /S /Link /P {doc} 0 R /K [<< /Type /OBJR /Pg {pg} 0 R /Obj {annot} 0 R >>] >>"
            );
            let elem = o.add(body.into_bytes())?;
            links.push((k, elem));
            *key = key
                .checked_add(1)
                .ok_or(FolioError::Limit("structure keys"))?;
        }
        stamps.insert(*old, PageStamp { content, annot });
    }
    Ok((stamps, links))
}

/// What the stamps of every section share.
struct StampState<'a> {
    spec: &'a StampSpec,
    tagged: bool,
    print: bool,
    /// The page the button leads to, and the top edge of that page as its part wrote it.
    home: usize,
    top: Val,
}

/// The merged object of page `page` of part `part`, and the top edge of that page as its part
/// wrote it (its own `/MediaBox`: the pages of one part may differ in size).
fn page_of(m: &Merger<'_>, (part, page): (usize, usize)) -> Result<(usize, Val)> {
    let p = m.parts.get(part).ok_or(BAD_SLIP)?;
    let old = p.pages.get(page).copied().ok_or(FOREIGN_REF)?;
    let obj = m
        .maps
        .get(part)
        .and_then(|map| map.get(&old))
        .copied()
        .ok_or(FOREIGN_REF)?;
    Ok((obj, page_top(p, old)?))
}

/// The top edge of page object `old` of part `p`: the fourth number of its `[0 0 w h]` box.
fn page_top(p: &Part, old: usize) -> Result<Val> {
    match get(p.p.dict(old)?, "MediaBox") {
        Some(Val::Arr(b))
            if matches!(
                b.as_slice(),
                [
                    Val::Int(0),
                    Val::Int(0),
                    Val::Int(_) | Val::Real(_),
                    Val::Int(_) | Val::Real(_)
                ]
            ) =>
        {
            b.get(3).cloned().ok_or(BAD_BOX)
        }
        _ => Err(BAD_BOX),
    }
}

/// Where the button leads, as the plan asks.
fn home_of(m: &Merger<'_>, plan: &Plan) -> Result<(usize, Val)> {
    let first = plan.order.first().copied().ok_or(BAD_SLIP)?;
    match plan.target {
        IndexTarget::FirstSlipSheet => {
            page_of(m, (0, plan.starts.first().copied().ok_or(BAD_SLIP)?))
        }
        IndexTarget::Section(k) => page_of(m, (k.saturating_add(1), 0)),
        _ => page_of(m, first),
    }
}

fn side_of(placement: IndexPlacement) -> Result<Option<Side>> {
    Ok(match placement {
        IndexPlacement::Right => Some(Side::Right),
        IndexPlacement::Left => Some(Side::Left),
        IndexPlacement::FixedX(x) => Some(Side::Fixed(emu_to_milli(x)?)),
        IndexPlacement::Off => None,
    })
}

/// The binder's extra objects: the button form, a content stream, annotation and (tagged) `Link`
/// element per section page.
pub(crate) fn prepare_binder(m: &mut Merger<'_>) -> Result<BinderState> {
    let parts = m.parts;
    let (spec, dissolved, open, (home, top), placements) = {
        let plan = m.plan.as_ref().ok_or(BAD_SLIP)?;
        let first = plan.order.first().copied().ok_or(BAD_SLIP)?;
        (
            plan.stamp.clone(),
            plan.dissolved,
            page_of(m, first)?.0,
            home_of(m, plan)?,
            plan.placements.clone(),
        )
    };
    // The form is written once, and not at all when no section shows the button.
    let form = if placements.iter().any(|p| *p != IndexPlacement::Off) {
        spec.write_form(&mut m.o, &m.opts.limits)?
    } else {
        0
    };
    let tagged = m.st.is_some();
    let st = StampState {
        spec: &spec,
        tagged,
        print: tagged || m.opts.pdfa.is_some(),
        home,
        top,
    };
    let mut key = parts
        .iter()
        .filter_map(|p| p.tags.as_ref().map(|t| t.next))
        .fold(0_i64, i64::saturating_add);
    let mut state = BinderState {
        form,
        stamps: vec![BTreeMap::new()],
        links: vec![Vec::new()],
        entries: Vec::new(),
        open,
        dissolved,
    };
    for (index, part) in parts.iter().enumerate().skip(1) {
        let map = m.maps.get(index).ok_or(BAD_SLIP)?;
        let placement = placements
            .get(index.saturating_sub(1))
            .copied()
            .unwrap_or(IndexPlacement::Off);
        let (stamps, links) = match side_of(placement)? {
            Some(side) => stamp_section(&mut m.o, &Site { part, map, side }, &mut key, &st)?,
            None => (BTreeMap::new(), Vec::new()),
        };
        state.stamps.push(stamps);
        state.links.push(links.iter().map(|(_, e)| *e).collect());
        state.entries.extend(links);
    }
    Ok(state)
}

fn dest_to(page: usize, top: &Val) -> Val {
    Val::Arr(vec![
        Val::Ref(page),
        Val::Name(b"XYZ".to_vec()),
        Val::Int(0),
        top.clone(),
        Val::Null,
    ])
}

/// The written destination of page `page` of part `part`, for a slip-list row that leads to a
/// page rather than a slip sheet.
pub(crate) fn dest_bytes(m: &Merger<'_>, at: (usize, usize)) -> Result<Vec<u8>> {
    let (obj, top) = page_of(m, at)?;
    let mut out = Vec::new();
    write_val(&dest_to(obj, &top), &mut out);
    Ok(out)
}

/// The outline entries of a binder: where each section's entry leads.
struct Outliner<'m, 'a> {
    m: &'m Merger<'a>,
    plan: &'m Plan,
}

impl Outliner<'_, '_> {
    /// The destination of section `k`: its slip sheet (first page, or the page carrying its
    /// row), or its own first page when it has no slip sheet.
    fn dest(&self, k: usize) -> Result<Val> {
        let slip = self.m.parts.first().ok_or(BAD_SLIP)?;
        let at = if let Some(s) = self.plan.sheet_of.get(k).copied().flatten() {
            let page = if self.plan.row_pages {
                slip_page(slip, format!("row-{s}").as_bytes())?
            } else {
                *self.plan.starts.get(s).ok_or(BAD_SLIP)?
            };
            (0, page)
        } else {
            (k.saturating_add(1), 0)
        };
        let (obj, top) = page_of(self.m, at)?;
        Ok(dest_to(obj, &top))
    }

    /// The entry of section `k`: its title, its destination, its own outline under it.
    fn entry(&self, k: usize) -> Result<Item> {
        let index = k.saturating_add(1);
        let part = self.m.parts.get(index).ok_or(BAD_SLIP)?;
        let map = self.m.maps.get(index).ok_or(BAD_SLIP)?;
        Ok(Item {
            title: Val::Str(text_string(
                self.m.titles.get(index).copied().unwrap_or_default(),
            )),
            dest: self.dest(k)?,
            kids: remap_items(&part.outline, map)?,
        })
    }

    fn node(&self, node: &Node) -> Result<Item> {
        match node {
            Node::Section(k) => self.entry(*k),
            Node::Group(label, members) => {
                let first = members.first().copied().ok_or(BAD_SLIP)?;
                Ok(Item {
                    title: Val::Str(text_string(label)),
                    dest: self.dest(first)?,
                    kids: members
                        .iter()
                        .map(|k| self.entry(*k))
                        .collect::<Result<Vec<_>>>()?,
                })
            }
        }
    }
}

/// The binder outline: the binder title, one entry per section (grouped as the slip list groups
/// them) leading to its slip sheet or first page, the section's own outline under it.
pub(crate) fn binder_outline(m: &Merger<'_>) -> Result<Vec<Item>> {
    let plan = m.plan.as_ref().ok_or(BAD_SLIP)?;
    let out = Outliner { m, plan };
    let kids = plan
        .outline
        .iter()
        .map(|n| out.node(n))
        .collect::<Result<Vec<_>>>()?;
    let first = plan.order.first().copied().ok_or(BAD_SLIP)?;
    let (obj, top) = page_of(m, first)?;
    Ok(vec![Item {
        title: Val::Str(text_string(m.titles.first().copied().unwrap_or_default())),
        dest: dest_to(obj, &top),
        kids,
    }])
}

/// The kids of the binder's `Document` element, in page order, and the parent tree entries of the
/// button links; returns the kids and how many parent tree keys were added.
pub(crate) fn binder_structure(m: &Merger<'_>, entries: &mut Vec<Entry>) -> Result<(String, i64)> {
    use core::fmt::Write;
    let plan = m.plan.as_ref().ok_or(BAD_SLIP)?;
    let state = m.bstate.as_ref().ok_or(BAD_SLIP)?;
    let slip_map = m.maps.first().ok_or(BAD_SLIP)?;
    let mut kids = String::new();
    for (k, sheet) in plan.sheet_of.iter().enumerate() {
        let index = k.saturating_add(1);
        let part = m.parts.get(index).ok_or(BAD_SLIP)?;
        let map = m.maps.get(index).ok_or(BAD_SLIP)?;
        let doc = part.tags.as_ref().map(|t| t.doc).ok_or(BAD_SLIP)?;
        if let Some(s) = sheet {
            let sect = plan.sects.get(*s).ok_or(BAD_SLIP)?;
            write!(kids, "{} 0 R ", slip_map.get(sect).ok_or(FOREIGN_REF)?).ok();
        }
        write!(kids, "{} 0 R ", map.get(&doc).ok_or(FOREIGN_REF)?).ok();
    }
    for (key, elem) in &state.entries {
        entries.push((
            key.to_string().into_bytes(),
            format!("{key} {elem} 0 R ").into_bytes(),
        ));
    }
    let added =
        i64::try_from(state.entries.len()).map_err(|_| FolioError::Limit("structure keys"))?;
    Ok((kids, added))
}

/// The catalog entries that set up the viewer for a binder.
pub(crate) fn binder_viewer(state: &BinderState) -> String {
    format!(
        " /OpenAction [{} 0 R /Fit] /PageLayout /SinglePage /ViewerPreferences << /DisplayDocTitle true >>",
        state.open
    )
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use super::*;

    // REQ: FOLIO-REQ-214
    // REQ: FOLIO-REQ-268
    #[test]
    fn ordinary_text_passes_and_unshown_characters_do_not() {
        let words: Words = ("empty", "long", "bad");
        for ok in [
            "Entity A",
            "Caf\u{e9} (Q1) \\ \u{2014}",
            "no\u{a0}break",
            "\u{65e5}\u{672c}",
        ] {
            assert_eq!(text_ok(ok, 100, words), Ok(()), "{ok:?}");
        }
        assert_eq!(text_ok("", 100, words), Err(FolioError::Invalid("empty")));
        assert_eq!(
            text_ok(" \t ", 100, words),
            Err(FolioError::Invalid("empty"))
        );
        assert_eq!(text_ok("abc", 2, words), Err(FolioError::Limit("long")));
        for bad in [
            "a\nb",
            "a\u{202e}b",
            "a\u{200b}b",
            "a\u{feff}b",
            "a\0b",
            "a\u{34f}b",
        ] {
            assert_eq!(
                text_ok(bad, 100, words),
                Err(FolioError::Invalid("bad")),
                "{bad:?}"
            );
        }
    }

    // REQ: FOLIO-REQ-215
    // REQ: FOLIO-REQ-265
    #[test]
    fn the_slip_text_cap_is_exact_and_counts_every_line_on_every_sheet() {
        // One section: the sheet holds the binder title and the section's three lines once.
        let limits = Limits::default().with_max_name_bytes(1 << 20);
        let half = MAX_SLIP_TEXT / 2;
        let (title, line) = ("t".repeat(half / 2), "l".repeat(half / 2));
        let part: &[u8] = &[];
        let secs = [BinderSection::new(&line, part)
            .with_label(&title)
            .with_subtitle("")];
        // (half / 2) * 2 + 0 + the default lead + binder title: build the exact total through the
        // binder title.
        let binder_title = "b".repeat(MAX_SLIP_TEXT - half - LEAD.len());
        let binder = Binder::new(&binder_title, &secs)
            .with_options(BinderOptions::default().with_limits(limits));
        assert_eq!(slip_text(&binder), MAX_SLIP_TEXT);
        let sub = [BinderSection::new(&line, part).with_label(&title)];
        let at = Binder::new(&binder_title, &sub)
            .with_options(BinderOptions::default().with_limits(limits));
        assert_eq!(slip_text(&at), MAX_SLIP_TEXT);
        assert_eq!(check_binder(&at), Ok(()));
        let one_more = "b".repeat(MAX_SLIP_TEXT - half - LEAD.len() + 1);
        let over =
            Binder::new(&one_more, &sub).with_options(BinderOptions::default().with_limits(limits));
        assert_eq!(slip_text(&over), MAX_SLIP_TEXT + 1);
        assert_eq!(
            check_binder(&over),
            Err(FolioError::Limit("slip sheet text"))
        );
        // Two sections double the text: the sheets carry the list once each.
        let two = [
            BinderSection::new("x", part).with_label("yy"),
            BinderSection::new("z", part).with_subtitle("w"),
        ];
        let b = Binder::new("TTT", &two);
        assert_eq!(slip_text(&b), (3 + 2 + 1 + 2 + 1 + 1) * 2);
        // The same cap with the lead as the text that crosses it (REQ-265): a lead one byte
        // longer than the room left is refused, one that fills it exactly is not.
        let room = MAX_SLIP_TEXT - half;
        let lead_at = "l".repeat(room - 1);
        let lead_over = "l".repeat(room);
        let with_lead = |lead: &str| {
            Binder::new("b", &sub).with_options(
                BinderOptions::default()
                    .with_limits(limits)
                    .with_slip_style(
                        SlipStyle::default()
                            .with_active(ActiveRow::default().with_lead(Some(lead))),
                    ),
            )
        };
        assert_eq!(slip_text(&with_lead(&lead_at)), MAX_SLIP_TEXT);
        assert_eq!(check_binder(&with_lead(&lead_at)), Ok(()));
        assert_eq!(
            check_binder(&with_lead(&lead_over)),
            Err(FolioError::Limit("slip sheet text"))
        );
    }

    // REQ: FOLIO-REQ-219
    #[test]
    fn the_slip_text_counts_the_masthead_the_footer_the_lead_and_every_row_column_per_sheet() {
        let part: &[u8] = &[];
        let secs = [
            BinderSection::front_matter("Cover", part),
            BinderSection::new("x", part).with_label("yy"),
            BinderSection::new("z", part),
        ];
        // Two sheets (the cover has none); the default lead (`> `) is counted once per sheet.
        let b = Binder::new("TTT", &secs);
        assert_eq!(slip_text(&b), (3 + 2 + 1 + 2 + 1) * 2);
        let rows = [
            SlipEntry::group("GROUP").with_rule(),
            SlipEntry::section(1).with_label("01").with_page("7"),
            SlipEntry::line("Line").with_note("note"),
            SlipEntry::section(2).with_indent(),
            SlipEntry::section(0),
        ];
        let style = SlipStyle::default()
            .with_sub_line("sub")
            .with_footer("foot")
            .with_active(ActiveRow::default().with_lead(None));
        let b = Binder::new("TTT", &secs)
            .with_slip_list(&rows)
            .with_options(BinderOptions::default().with_slip_style(style));
        let fixed = 3 + 3 + 4;
        let rows_text = 5 + (1 + 2 + 2 + 1) + (4 + 4) + 1 + 5;
        assert_eq!(slip_text(&b), (fixed + rows_text) * 2);
    }

    // REQ: FOLIO-REQ-219
    #[test]
    fn group_headers_keep_with_their_rows_and_the_last_row_of_a_group_does_not() {
        let rows = [
            SlipEntry::section(0),
            SlipEntry::group("A"),
            SlipEntry::section(1),
            SlipEntry::line("x"),
            SlipEntry::rule(),
            SlipEntry::section(2),
            SlipEntry::group("B"),
        ];
        assert_eq!(keeps(&rows), [false, true, true, false, true, false, false]);
        assert!(keeps(&[]).is_empty());
    }

    // REQ: FOLIO-REQ-225
    #[test]
    fn the_outline_nodes_follow_the_list_with_front_matter_first_and_empty_groups_dropped() {
        let part: &[u8] = &[];
        let secs = [
            BinderSection::front_matter("Cover", part).with_outline_entry(true),
            BinderSection::front_matter("Contents", part),
            BinderSection::new("One", part),
            BinderSection::new("Two", part),
            BinderSection::new("Three", part),
            BinderSection::front_matter("Back", part).with_outline_entry(true),
        ];
        let rows = [
            SlipEntry::group("Empty"),
            SlipEntry::line("x"),
            SlipEntry::group("A"),
            SlipEntry::section(3),
            SlipEntry::section(2),
            SlipEntry::rule(),
            SlipEntry::section(4),
        ];
        let b = Binder::new("T", &secs).with_slip_list(&rows);
        assert_eq!(
            outline_nodes(&b, &rows),
            vec![
                Node::Section(0),
                Node::Group("A".to_string(), vec![3, 2]),
                Node::Section(4),
                Node::Section(5),
            ]
        );
        // Without a list: one node per section with a slip sheet, in order.
        let plain = Binder::new("T", &secs);
        assert_eq!(
            outline_nodes(&plain, &plain.rows()),
            vec![
                Node::Section(0),
                Node::Section(2),
                Node::Section(3),
                Node::Section(4),
                Node::Section(5),
            ]
        );
    }

    // REQ: FOLIO-REQ-218
    #[test]
    fn plain_rows_have_no_role_and_flagged_rows_name_their_flags() {
        let plain = RowLook::default();
        assert_eq!(plain.role(), "");
        assert_eq!(
            RowLook {
                indent: true,
                ..plain
            }
            .role(),
            "folio-slip-row-indent"
        );
        assert_eq!(
            RowLook {
                bold: true,
                keep: true,
                ..plain
            }
            .role(),
            "folio-slip-row-bold-keep"
        );
        assert_eq!(
            RowLook {
                bold: true,
                boxed: true,
                indent: true,
                keep: true
            }
            .role(),
            "folio-slip-row-bold-box-indent-keep"
        );
        assert_eq!(RowLook::all().count(), 16);
        let theme = slip_theme(&Theme::standard(), &SlipStyle::default());
        assert_eq!(theme.highlight_ink, Theme::standard().highlight_ink);
        assert!(theme
            .roles
            .contains_key("folio-slip-row-bold-box-indent-keep"));
        assert!(theme.roles.contains_key("folio-slip-rule"));
        assert_eq!(theme.roles.len(), Theme::standard().roles.len() + 6 + 15);
        assert_eq!(theme.check(), Ok(()));
        let tinted = slip_theme(
            &Theme::standard(),
            &SlipStyle::default().with_active(ActiveRow::default().with_tint(Ink::Gray(200))),
        );
        assert_eq!(tinted.highlight_ink, Ink::Gray(200));
    }
}

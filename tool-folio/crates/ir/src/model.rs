// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The document model. Plain data; invariants are enforced by [`crate::validate`].
//! Styles are referenced by role name, never by inline formatting, so a token change
//! restyles every output from one place.

use tool_folio_core::{Emu, FolioError, Ink, Result};

/// A whole document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document {
    /// Caller-supplied metadata (the engine never reads a clock).
    pub meta: Meta,
    /// The content.
    pub body: Body,
}

/// Document metadata. All values come from the caller, which keeps output deterministic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meta {
    /// Title.
    pub title: String,
    /// Author.
    pub author: String,
    /// Creation date, `YYYY-MM-DD`.
    pub date: String,
    /// BCP 47 language tag, required for tagged PDF.
    pub lang: String,
}

/// The two containers. Flow lowers to PDF, DOCX and HTML; Workbook to XLSX, CSV and HTML.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    /// Paged, flowing content.
    Flow(Vec<Section>),
    /// Named sheets of cells.
    Workbook(Vec<Sheet>),
}

/// A run of pages that share a page setup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    /// Page geometry.
    pub page: PageSetup,
    /// Content blocks, in order.
    pub blocks: Vec<Block>,
    /// Blocks repeated at the top of every page (empty for none).
    pub header: Vec<Block>,
    /// Blocks repeated at the bottom of every page (empty for none).
    pub footer: Vec<Block>,
    /// When true the first page of the section has its own header and footer: `first_header` (none
    /// when empty) and `first_footer` (the section's footer when `None`).
    pub different_first_page: bool,
    /// The header of the section's first page, used when `different_first_page` is set; empty for none.
    pub first_header: Vec<Block>,
    /// The footer of the section's first page, used when `different_first_page` is set: `None` shows
    /// the section's footer as on every other page, `Some` with no blocks shows no footer.
    pub first_footer: Option<Vec<Block>>,
    /// When true page numbering restarts at 1 in this section (`w:pgNumType`), and the section
    /// starts a new part for [`FieldKind::PartPages`] (unless it has no blocks, see
    /// [`Section::starts_part`]).
    pub restart_page_numbers: bool,
    /// Per-side margins that replace the uniform `page.margin` (`None`: every side is `page.margin`).
    /// See [`Margins`] and [`Section::margins`].
    pub margins: Option<Margins>,
    /// A coloured band on a vertical edge of every page of the section (a printed tab edge), drawn
    /// in PDF only; `None` for none. See [`EdgeBand`].
    pub edge_band: Option<EdgeBand>,
}

impl Section {
    /// Whether this section starts a new part for [`FieldKind::PartPages`] when it is not the
    /// first: it restarts the page numbers and has content (a section without blocks lays out no
    /// page, so a part counted from it would disagree with the page labels).
    #[must_use]
    pub fn starts_part(&self) -> bool {
        self.restart_page_numbers && !self.blocks.is_empty()
    }

    /// A section with no header or footer.
    #[must_use]
    pub fn new(page: PageSetup, blocks: Vec<Block>) -> Self {
        Self {
            page,
            blocks,
            header: Vec::new(),
            footer: Vec::new(),
            different_first_page: false,
            first_header: Vec::new(),
            first_footer: None,
            restart_page_numbers: false,
            margins: None,
            edge_band: None,
        }
    }

    /// The same section with a coloured band on the edge of each of its pages.
    #[must_use]
    pub fn with_edge_band(mut self, band: EdgeBand) -> Self {
        self.edge_band = Some(band);
        self
    }

    /// The same section with its own margin on each side.
    #[must_use]
    pub fn with_margins(mut self, margins: Margins) -> Self {
        self.margins = Some(margins);
        self
    }

    /// The margins in force: the per-side override when there is one, else `page.margin` on every side.
    #[must_use]
    pub fn margins(&self) -> Margins {
        self.margins
            .unwrap_or_else(|| Margins::uniform(self.page.margin))
    }
}

/// Which vertical edge of a page an [`EdgeBand`] is drawn on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeSide {
    /// The right-hand edge of every page.
    Right,
    /// The left-hand edge of every page.
    Left,
    /// The outer edge when printed on both sides: the right edge of the first, third, fifth page of
    /// the output file (a recto) and the left edge of the second, fourth (a verso). The count is the
    /// physical page in the file, not the page label.
    Outer,
}

/// A coloured band on a vertical edge of the page, so that a part of a printed binder shows its tab
/// colour when the pages are fanned. A pure drawing: no text, outside the logical structure.
///
/// `width` is measured in from the page edge and may not exceed the margin on that side (both side
/// margins for [`EdgeSide::Outer`]), so the band never covers the text area; `top` is the distance
/// from the top of the page to the top of the band and `height` its height, so that consecutive
/// parts can step their bands down the edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EdgeBand {
    /// The edge the band is on.
    pub side: EdgeSide,
    /// Width in from the page edge (greater than zero, at most the margin on that side).
    pub width: Emu,
    /// Distance from the top of the page to the top of the band (at least zero).
    pub top: Emu,
    /// Height of the band (greater than zero; `top + height` at most the page height).
    pub height: Emu,
    /// The band colour, a device colour (`Ink::Cmyk` is refused by the PDF/A writer, as any CMYK).
    pub ink: Ink,
}

impl Document {
    /// The same document with `band` on every flow section that has no band of its own (a
    /// document-wide band; a section's own band wins). A workbook is returned unchanged.
    #[must_use]
    pub fn with_edge_band(mut self, band: EdgeBand) -> Self {
        if let Body::Flow(sections) = &mut self.body {
            for s in sections.iter_mut().filter(|s| s.edge_band.is_none()) {
                s.edge_band = Some(band);
            }
        }
        self
    }
}

/// Page size and a uniform margin (a section may override the margin per side: [`Section::margins`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageSetup {
    /// Page width.
    pub width: Emu,
    /// Page height.
    pub height: Emu,
    /// Margin on all four sides, unless the section has its own per-side [`Margins`].
    pub margin: Emu,
}

/// Margins of a page, one per side. Every writer sets the text area to the page minus these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Margins {
    /// Top margin.
    pub top: Emu,
    /// Right margin.
    pub right: Emu,
    /// Bottom margin.
    pub bottom: Emu,
    /// Left margin.
    pub left: Emu,
}

impl Margins {
    /// The same margin on all four sides.
    #[must_use]
    pub const fn uniform(m: Emu) -> Self {
        Self {
            top: m,
            right: m,
            bottom: m,
            left: m,
        }
    }

    /// True when all four sides are equal.
    #[must_use]
    pub fn is_uniform(&self) -> bool {
        self.top == self.right && self.right == self.bottom && self.bottom == self.left
    }

    /// The width between the left and right margins of a page `page_width` wide.
    ///
    /// # Errors
    /// `Limit` on length overflow.
    pub fn text_width(&self, page_width: Emu) -> tool_folio_core::Result<Emu> {
        page_width.checked_sub(self.left)?.checked_sub(self.right)
    }

    /// The height between the top and bottom margins of a page `page_height` high.
    ///
    /// # Errors
    /// `Limit` on length overflow.
    pub fn text_height(&self, page_height: Emu) -> tool_folio_core::Result<Emu> {
        page_height.checked_sub(self.top)?.checked_sub(self.bottom)
    }
}

/// Pagination hints. They map to `w:keepNext`, `w:widowControl`, `w:pageBreakBefore`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pagination {
    /// Keep with the next block.
    pub keep_with_next: bool,
    /// Avoid widow and orphan lines.
    pub widow_orphan: bool,
    /// Start a new page before this block.
    pub page_break_before: bool,
}

/// A block-level element. `Chart` joins in F8.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// A paragraph.
    Para(Para),
    /// A heading, level 1 to 6.
    Heading(Heading),
    /// A list.
    List(List),
    /// A table.
    Table(Table),
    /// A raster image.
    Image(Image),
    /// A field resolved at layout time.
    Field(FieldKind),
    /// An explicit break.
    Break(BreakKind),
    /// Vertical space of an exact height, added to the spacing of the blocks around it.
    /// Non-negative and at most [`MAX_SPACER_POINTS`](crate::MAX_SPACER_POINTS) points; a spacer is not content.
    Spacer(Emu),
    /// A horizontal rule across the content width, weighed by the theme. A rule under a header or above a footer
    /// is a `Rule` block at the end of the header or the start of the footer.
    Rule(RuleWeight),
    /// One line with up to three slots, set left, centred and right on the same baseline: the
    /// usual form of a page header or footer (entity, title, `Page x of N`).
    Slots(Slots),
}

/// How heavy a [`Block::Rule`] is. The theme gives each weight a length and one colour
/// (`Theme::chrome_rules`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RuleWeight {
    /// A hairline.
    Light,
    /// An ordinary rule.
    Medium,
    /// A heavy rule.
    Heavy,
}

/// One line of up to three slots on a shared baseline: `left` from the left edge, `centre`
/// centred on the content width and `right` ending at the right edge. A slot that is empty is
/// not drawn. Each slot is one line (layout refuses a slot that wraps and slots that run into
/// one another) and may hold page-number fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slots {
    /// Style role of the line, as for a paragraph.
    pub role: String,
    /// The left slot.
    pub left: Vec<Inline>,
    /// The centre slot.
    pub centre: Vec<Inline>,
    /// The right slot.
    pub right: Vec<Inline>,
}

/// A paragraph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Para {
    /// Style role name.
    pub role: String,
    /// Content.
    pub inlines: Vec<Inline>,
    /// Pagination hints.
    pub pagination: Pagination,
    /// Alignment of this paragraph's lines, over the role's. `None` follows the role (left when
    /// it has none). [`Align::Justify`] is for paragraphs: every line but the last (and any
    /// line ended by a forced break) is stretched to both margins.
    pub align: Option<Align>,
}

/// A heading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    /// Level, 1 to 6.
    pub level: u8,
    /// Content.
    pub inlines: Vec<Inline>,
    /// Pagination hints.
    pub pagination: Pagination,
}

/// A list. Numbering definitions are referenced, not inlined.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct List {
    /// Numbering definition id.
    pub numbering: u32,
    /// True for numbered, false for bulleted.
    pub ordered: bool,
    /// Items, each a run of inlines.
    pub items: Vec<Vec<Inline>>,
}

/// Inline content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inline {
    /// Plain text.
    Text(String),
    /// Text with a style role.
    Run {
        /// Style role name.
        role: String,
        /// The text.
        text: String,
    },
    /// A hyperlink.
    Link {
        /// Target URI or `#anchor`.
        target: String,
        /// Visible text.
        text: String,
    },
    /// A named anchor.
    Anchor(String),
    /// Highlighted text.
    Highlight(String),
    /// A field reference.
    FieldRef(FieldKind),
    /// A fill-in blank: an empty space of the given width, drawn as a line under the text
    /// baseline, that is not text. Its width is at least one point and at most
    /// [`MAX_BLANK_POINTS`](crate::MAX_BLANK_POINTS) points.
    Blank(Emu),
    /// The page number shown on the page that holds the named [`Inline::Anchor`] (its page label,
    /// so a part that restarts its numbering gives the page within the part). Resolved by a further
    /// layout pass; DOCX writes a `PAGEREF` field and PDF makes the label a link to the anchor. The name must not be empty.
    PageRef(String),
}

/// Fields resolved by the layout pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    /// Current page number.
    Page,
    /// Total page count.
    NumPages,
    /// Page count of the current part: the pages from the first section, or from the last section
    /// with `restart_page_numbers`, up to the next such section (DOCX: `SECTIONPAGES`, which Word
    /// counts per DOCX section, so a part of more than one section shows its own section's count).
    PartPages,
    /// Table of contents.
    Toc,
}

/// Explicit breaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BreakKind {
    /// Page break.
    Page,
    /// Line break.
    Line,
}

/// A table. Shares [`Cell`] with [`Sheet`], so one data table lowers to PDF and XLSX.
///
/// Without `column_specs` the columns share the width equally and a cell is aligned left (a
/// [`CellValue::Number`] right). With them, each column has its own width and alignment; see
/// [`ColumnSpec`], [`column_edges`](crate::column_edges) and [`cell_align`](crate::cell_align).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    /// Number of grid columns.
    pub columns: u32,
    /// Per-column width and alignment: empty (equal widths) or exactly `columns` entries.
    pub column_specs: Vec<ColumnSpec>,
    /// Leading rows repeated on each page (`w:tblHeader`).
    pub repeat_header_rows: u32,
    /// The rows.
    pub rows: Vec<Row>,
    /// The first column the rules of subtotal and total rows span (0-based), so that a rule runs
    /// under the figures and not under the captions. `None` spans every column. Must be smaller
    /// than `columns`, and in a ruled row no cell may start before it and end after it.
    pub rules_from_col: Option<u32>,
}

/// Horizontal alignment of cell text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    /// Flush with the left edge of the cell.
    Left,
    /// Flush with the right edge of the cell.
    Right,
    /// Centred in the cell.
    Center,
    /// Stretched to both edges by widening the gaps between words. Only a paragraph
    /// ([`Para::align`]) may ask for it: validation refuses it for a table cell or column.
    Justify,
}

/// How wide a table column is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColWidth {
    /// Takes an equal share of what the other columns leave over.
    Auto,
    /// A share of the content width, in HUNDREDTHS of a percent (2500 is 25 %, 10000 is the whole
    /// width), at least 1. It is not whole percent: `Percent(25)` is 0.25 % and is refused as too
    /// narrow. To write whole percent use [`ColWidth::percent`].
    Percent(u32),
    /// An exact width, positive.
    Fixed(Emu),
}

impl ColWidth {
    /// A share of the content width given in whole percent (`25.0` is 25 %, the same as
    /// `Percent(2500)`), rounded to the nearest hundredth of a percent.
    ///
    /// # Errors
    /// `Invalid` when `whole_percent` is not a number, is zero or negative, or rounds to less
    /// than one hundredth of a percent (the same refusal as `Percent(0)`), and `Invalid` when it
    /// is over 100 (the same refusal as percentages over 100 %).
    pub fn percent(whole_percent: f64) -> Result<Self> {
        if !whole_percent.is_finite() || whole_percent <= 0.0 {
            return Err(FolioError::Invalid("column percentage must be positive"));
        }
        if whole_percent > 100.0 {
            return Err(FolioError::Invalid("column percentages exceed 100 %"));
        }
        let hundredths = (whole_percent * 100.0).round();
        if hundredths < 1.0 {
            return Err(FolioError::Invalid("column percentage must be positive"));
        }
        // In 1.0 ..= 10000.0 after the checks above, so the conversion is exact.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let bp = hundredths as u32;
        Ok(Self::Percent(bp))
    }
}

/// The width and alignment of one table column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColumnSpec {
    /// Width.
    pub width: ColWidth,
    /// Alignment of the column's cells that do not set their own; `None` follows the content
    /// (a number is right-aligned, anything else left).
    pub align: Option<Align>,
}

/// A table row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Cells; column spans must sum to the table's columns.
    pub cells: Vec<Cell>,
    /// May the row split across pages (`w:cantSplit` when false).
    pub can_split: bool,
    /// What the row is in a statement; the theme turns it into rules and text style.
    pub role: RowRole,
}

/// What a table row is. Ignored in a [`Sheet`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum RowRole {
    /// An ordinary row: no rule of its own.
    #[default]
    Body,
    /// An opening balance: no rule of its own, styled by the theme.
    Opening,
    /// A subtotal: a single rule above it over the rule columns.
    Subtotal,
    /// A grand total: a single rule above and a double rule below it over the rule columns.
    Total,
    /// A section caption: a bold line with no rule.
    Banner,
}

/// One cell, in a table or a sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    /// The value.
    pub value: CellValue,
    /// Columns covered, at least 1.
    pub span: u32,
    /// Style role name (empty for the default).
    pub role: String,
    /// Horizontal alignment of this cell's text. `None` takes the column's (a table cell) or the
    /// content's (a number right, anything else left). Ignored in a [`Sheet`].
    pub align: Option<Align>,
    /// Indentation level of the content, 0 to [`MAX_CELL_INDENT`](crate::MAX_CELL_INDENT); the
    /// theme turns a level into a left indent. Ignored in a [`Sheet`].
    pub indent: u8,
}

/// Cell content. Numbers are decimal strings formatted by the caller: there is no float.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CellValue {
    /// Text.
    Text(String),
    /// A decimal number: optional `-`, digits, optional `.digits`.
    Number(String),
    /// A boolean.
    Bool(bool),
    /// No content.
    Empty,
    /// A calendar date written `YYYY-MM-DD`, from 1900-01-01 to 9999-12-31. A sheet writes it as
    /// an Excel serial number with a date format, CSV as the same text, and a table in a flow
    /// document as that text.
    Date(String),
    /// A fill-in blank (see [`Inline::Blank`]): a line of the given width in a table cell, which
    /// must fit the cell. In a [`Sheet`] it is an empty cell.
    Blank(Emu),
}

/// A raster image: a block of its own (the IR has no inline image).
///
/// The bytes are a PNG or a JPEG file and `format` says which; validation checks the file
/// really is that format. The display size follows [`crate::display_size`]: both sides when both
/// are given, the other side from the aspect ratio when one is, else the natural size from the
/// pixel size and the file's density (PNG `pHYs`, JPEG JFIF; 96 per inch when there is none).
/// Layout never enlarges an image past that size and scales it down to fit the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    /// Alternative text. Required unless the image is `decorative`.
    pub alt_text: String,
    /// True for an image that carries no information (a rule, a flourish): it is an artifact in
    /// tagged output, needs no alternative text and is skipped by assistive technology.
    pub decorative: bool,
    /// Encoding of `data`.
    pub format: ImageFormat,
    /// The encoded file bytes.
    pub data: Vec<u8>,
    /// Display width, or `None` to derive it.
    pub width: Option<Emu>,
    /// Display height, or `None` to derive it.
    pub height: Option<Emu>,
}

/// Supported image encodings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    /// PNG.
    Png,
    /// JPEG (DCT passthrough).
    Jpeg,
}

/// A worksheet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sheet {
    /// Sheet name, 1 to 31 characters, none of `[]:*?/\`.
    pub name: String,
    /// Number of columns.
    pub columns: u32,
    /// Leading rows frozen in view.
    pub freeze_rows: u32,
    /// Leading columns frozen in view.
    pub freeze_cols: u32,
    /// Rows of cells.
    pub rows: Vec<Row>,
    /// Column widths in hundredths of a character; 0 means the default. May be shorter than `columns`.
    pub col_widths: Vec<u32>,
    /// Print landscape and fit all columns on one page width.
    pub landscape_fit_width: bool,
    /// Workbook-scoped defined names.
    pub names: Vec<DefinedName>,
    /// Data-validation rules.
    pub validations: Vec<Validation>,
    /// Conditional formats.
    pub cond_formats: Vec<CondFormat>,
    /// Formula cells: the formula text; the cell's own value is its mandatory cached result.
    pub formulas: Vec<Formula>,
    /// Print setup: orientation, fit, print area, title rows, margins and paper. The default
    /// sets none of it.
    pub print: crate::print::PrintSetup,
    /// A hidden sheet (XLSX `state="hidden"`): it stays in the workbook, formulas can refer to it,
    /// but Excel does not show its tab. At least one sheet must be visible and the first sheet,
    /// which is the one selected on opening, must not be hidden. CSV may still write it.
    pub hidden: bool,
}

/// A defined name referring to a range on a sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefinedName {
    /// The name: a letter or underscore, then letters, digits, underscores or dots.
    pub name: String,
    /// First row, 0-based.
    pub row: u32,
    /// First column, 0-based.
    pub col: u32,
    /// Rows covered, at least 1.
    pub rows: u32,
    /// Columns covered, at least 1.
    pub cols: u32,
}

/// A formula attached to the cell at `(row, col)` (0-based).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Formula {
    /// Row, 0-based.
    pub row: u32,
    /// Column, 0-based.
    pub col: u32,
    /// Formula text without the leading `=`, restricted to the whitelist checked by validate.
    pub text: String,
}

/// A rectangle of cells on a sheet (0-based).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    /// First row.
    pub row: u32,
    /// First column.
    pub col: u32,
    /// Rows covered, at least 1.
    pub rows: u32,
    /// Columns covered, at least 1.
    pub cols: u32,
}

/// What a validated cell may hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValidationKind {
    /// One of a fixed list of strings (no comma or quote in an item; 255 characters in all).
    List(Vec<String>),
    /// A whole number between `min` and `max` inclusive.
    WholeNumber {
        /// Smallest allowed value.
        min: i64,
        /// Largest allowed value.
        max: i64,
    },
}

/// A data-validation rule over a range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Validation {
    /// Cells covered.
    pub range: Range,
    /// The rule.
    pub kind: ValidationKind,
}

/// Comparison for a conditional format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    /// Greater than.
    Gt,
    /// Greater than or equal.
    Ge,
    /// Less than.
    Lt,
    /// Less than or equal.
    Le,
    /// Equal.
    Eq,
    /// Not equal.
    Ne,
}

/// Apply the style of `role` to cells in `range` whose value compares to `value`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CondFormat {
    /// Cells covered.
    pub range: Range,
    /// Comparison.
    pub op: CmpOp,
    /// Decimal to compare with (plain decimal syntax).
    pub value: String,
    /// Style role applied when the comparison holds.
    pub role: String,
}

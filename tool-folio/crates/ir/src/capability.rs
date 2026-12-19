// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Capability matrix: for every IR feature and output target, is it native, degraded or rejected.
//! [`cell`] matches `Feature` exhaustively, so adding a feature fails to compile until a row is
//! written for every target.

use crate::model::{
    Align, Block, Body, CellValue, Document, FieldKind, ImageFormat, Inline, RowRole,
};
use tool_folio_core::{FolioError, Result};

/// An output format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// PDF (layout writer).
    Pdf,
    /// `WordprocessingML` (flow writer).
    Docx,
    /// HTML (flow writer).
    Html,
    /// `SpreadsheetML`.
    Xlsx,
    /// RFC 4180 CSV.
    Csv,
}

/// How a target treats a feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    /// Represented faithfully.
    Native,
    /// Represented with loss; the reason is reported to the caller.
    Degraded(&'static str),
    /// Cannot be represented; rendering must fail.
    Rejected(&'static str),
}

/// A feature a document can use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    /// Paragraphs, headings and styled runs.
    Text,
    /// Lists.
    List,
    /// Flow tables.
    Table,
    /// Column spans greater than one.
    ColumnSpan,
    /// Per-column widths and cell alignment in a flow table.
    ColumnLayout,
    /// Repeated header rows.
    RepeatHeader,
    /// PNG images.
    ImagePng,
    /// JPEG images.
    ImageJpeg,
    /// Page, total-page and part-total fields and page references.
    PageFields,
    /// Table of contents field.
    Toc,
    /// Hyperlinks and anchors.
    Links,
    /// Page and line breaks.
    Breaks,
    /// A workbook body.
    Workbook,
    /// A flow body.
    FlowBody,
    /// Numeric cells.
    NumberCell,
    /// Italic text, from a theme role.
    Italic,
    /// Per-paragraph alignment, indent, spacing, leading and keep rules (a paragraph's own
    /// `align`, or a theme role's paragraph style).
    ParaFormat,
    /// Justified paragraphs.
    Justify,
    /// Table row roles (subtotal and total rules, banner and opening rows).
    RowRoles,
    /// Indentation levels in table cells.
    CellIndent,
    /// Spacer blocks.
    Spacer,
    /// A serif or sans family chosen by a theme role.
    FontFamily,
    /// A rule round a paragraph, from a theme role.
    ParaBox,
    /// A horizontal rule block (under a header, above a footer, or in the body).
    Rule,
    /// A line of left, centre and right slots (the usual page header or footer line).
    Slots,
    /// A section whose first page has its own header and footer (or none: a cover page).
    FirstPage,
    /// A fill-in blank, inline or as a table cell.
    Blank,
    /// A section with its own margin on each side (`Section::margins`).
    SideMargins,
    /// A date cell (`CellValue::Date`), in a sheet or a table.
    DateCell,
    /// A sheet's print setup (`Sheet::print`).
    PrintSetup,
    /// A coloured band on the page edge (`Section::edge_band`, a printed tab edge).
    EdgeBand,
}

/// Support for `(feature, target)`, in the order Pdf, Docx, Html, Xlsx, Csv.
fn cell(f: Feature) -> [Support; 5] {
    use Support::{Degraded as D, Native as N, Rejected as R};
    let flow_only = R("flow content has no sheet form");
    match f {
        Feature::Text | Feature::List | Feature::Links | Feature::ImagePng | Feature::ImageJpeg => {
            [N, N, N, flow_only, flow_only]
        }
        Feature::Table => [N, N, N, D("table becomes a sheet region"), D("rows only")],
        Feature::ColumnSpan => [N, N, N, N, R("CSV has no merged cells")],
        Feature::ColumnLayout => [
            N,
            N,
            N,
            D("cell alignment is not written to a sheet; widths are the sheet's col_widths"),
            D("no widths or alignment in CSV"),
        ],
        Feature::RepeatHeader => [
            N,
            N,
            D("repeated only when printed (thead)"),
            N,
            D("header row only"),
        ],
        Feature::PageFields => [N, N, D("no pages in HTML"), flow_only, flow_only],
        Feature::Toc => [
            N,
            D("field updated on open"),
            D("static list"),
            flow_only,
            flow_only,
        ],
        Feature::Breaks => [N, N, D("page break is a CSS hint"), flow_only, flow_only],
        Feature::Workbook => [
            R("sheets have no page form yet"),
            R("no sheet form"),
            R("HTML output of a workbook is not written yet"),
            N,
            N,
        ],
        Feature::FlowBody => [N, N, N, R("no flow form"), R("no flow form")],
        Feature::NumberCell => [N, N, N, N, N],
        Feature::Italic
        | Feature::ParaFormat
        | Feature::Justify
        | Feature::RowRoles
        | Feature::CellIndent
        | Feature::Spacer
        | Feature::FontFamily
        | Feature::ParaBox => format_cell(f),
        Feature::Rule
        | Feature::Slots
        | Feature::FirstPage
        | Feature::Blank
        | Feature::EdgeBand => chrome_cell(f),
        Feature::SideMargins => [N, N, N, flow_only, flow_only],
        Feature::DateCell | Feature::PrintSetup => sheet_cell(f),
    }
}

/// Support for the date and print-setup features, in the same order as [`cell`].
fn sheet_cell(f: Feature) -> [Support; 5] {
    use Support::{Degraded as D, Native as N, Rejected as R};
    let text = D("a date is shown as yyyy-mm-dd text");
    match f {
        Feature::DateCell => [
            text,
            text,
            text,
            N,
            D("a date is written as yyyy-mm-dd text"),
        ],
        Feature::PrintSetup => [
            R("print setup belongs to a sheet"),
            R("print setup belongs to a sheet"),
            R("print setup belongs to a sheet"),
            N,
            D("print setup is ignored in CSV"),
        ],
        _ => [R("not a sheet feature"); 5],
    }
}

/// Support for the page-chrome and form features, in the same order as [`cell`].
fn chrome_cell(f: Feature) -> [Support; 5] {
    use Support::{Degraded as D, Native as N, Rejected as R};
    let flow_only = R("flow content has no sheet form");
    match f {
        Feature::Rule | Feature::Slots => [N, N, N, flow_only, flow_only],
        Feature::FirstPage => [
            N,
            N,
            D("HTML has no pages: a section's first-page header and footer are not written"),
            flow_only,
            flow_only,
        ],
        Feature::Blank => [
            N,
            N,
            N,
            D("a blank is an empty cell in a sheet"),
            D("a blank is an empty field in CSV"),
        ],
        Feature::EdgeBand => [
            N,
            D("the coloured page-edge band is not written to DOCX"),
            D("HTML has no pages: the coloured page-edge band is not written"),
            flow_only,
            flow_only,
        ],
        _ => [R("not a page-chrome feature"); 5],
    }
}

/// Support for the formatting features, in the same order as [`cell`].
fn format_cell(f: Feature) -> [Support; 5] {
    use Support::{Degraded as D, Native as N, Rejected as R};
    let flow_only = R("flow content has no sheet form");
    match f {
        Feature::Italic => [
            N,
            N,
            N,
            D("italic is not written to a sheet"),
            D("no text style in CSV"),
        ],
        Feature::ParaFormat | Feature::Justify | Feature::Spacer | Feature::ParaBox => {
            [N, N, N, flow_only, flow_only]
        }
        Feature::RowRoles => [
            N,
            N,
            N,
            D("row roles are ignored in a sheet"),
            D("row roles are ignored in CSV"),
        ],
        Feature::CellIndent => [
            N,
            N,
            N,
            D("cell indent is ignored in a sheet"),
            D("cell indent is ignored in CSV"),
        ],
        Feature::FontFamily => [
            N,
            N,
            D("a generic family stack: the reader chooses the font"),
            D("no font family is written to a sheet"),
            D("no font family in CSV"),
        ],
        _ => [R("not a formatting feature"); 5],
    }
}

/// Look up one cell of the matrix.
#[must_use]
pub fn support(f: Feature, t: Target) -> Support {
    let idx = match t {
        Target::Pdf => 0,
        Target::Docx => 1,
        Target::Html => 2,
        Target::Xlsx => 3,
        Target::Csv => 4,
    };
    cell(f)
        .get(idx)
        .copied()
        .unwrap_or(Support::Rejected("unknown target"))
}

/// The features a document uses, without duplicates, in a fixed order.
#[must_use]
pub fn features(doc: &Document) -> Vec<Feature> {
    let mut out = Vec::new();
    let mut add = |f: Feature| {
        if !out.contains(&f) {
            out.push(f);
        }
    };
    match &doc.body {
        Body::Flow(sections) => {
            add(Feature::FlowBody);
            if sections.iter().any(|s| s.different_first_page) {
                add(Feature::FirstPage);
            }
            if sections.iter().any(|s| s.margins.is_some()) {
                add(Feature::SideMargins);
            }
            if sections.iter().any(|s| s.edge_band.is_some()) {
                add(Feature::EdgeBand);
            }
            for b in sections.iter().flat_map(|s| {
                s.blocks
                    .iter()
                    .chain(&s.header)
                    .chain(&s.footer)
                    .chain(&s.first_header)
                    .chain(s.first_footer.iter().flatten())
            }) {
                block_features(b, &mut add);
            }
        }
        Body::Workbook(sheets) => workbook_features(sheets, &mut add),
    }
    out
}

fn workbook_features(sheets: &[crate::model::Sheet], add: &mut impl FnMut(Feature)) {
    add(Feature::Workbook);
    if sheets.iter().any(|s| !s.print.is_default()) {
        add(Feature::PrintSetup);
    }
    if sheets
        .iter()
        .flat_map(|s| &s.rows)
        .any(|r| r.role != RowRole::Body)
    {
        add(Feature::RowRoles);
    }
    for c in sheets.iter().flat_map(|s| &s.rows).flat_map(|r| &r.cells) {
        if c.indent > 0 {
            add(Feature::CellIndent);
        }
        if matches!(c.value, CellValue::Number(_)) {
            add(Feature::NumberCell);
        }
        if matches!(c.value, CellValue::Blank(_)) {
            add(Feature::Blank);
        }
        if matches!(c.value, CellValue::Date(_)) {
            add(Feature::DateCell);
        }
        if c.span > 1 {
            add(Feature::ColumnSpan);
        }
        if c.align.is_some() {
            add(Feature::ColumnLayout);
        }
    }
}

fn block_features(b: &Block, add: &mut impl FnMut(Feature)) {
    match b {
        Block::Para(p) => {
            inline_features(&p.inlines, add);
            match p.align {
                None => {}
                Some(Align::Justify) => {
                    add(Feature::ParaFormat);
                    add(Feature::Justify);
                }
                Some(_) => add(Feature::ParaFormat),
            }
        }
        Block::Spacer(_) => add(Feature::Spacer),
        Block::Rule(_) => add(Feature::Rule),
        Block::Slots(s) => {
            add(Feature::Slots);
            for slot in [&s.left, &s.centre, &s.right] {
                inline_features(slot, add);
            }
        }
        Block::Heading(h) => inline_features(&h.inlines, add),
        Block::List(l) => {
            add(Feature::List);
            l.items.iter().for_each(|i| inline_features(i, add));
        }
        Block::Table(t) => table_features(t, add),
        Block::Image(i) => add(match i.format {
            ImageFormat::Png => Feature::ImagePng,
            ImageFormat::Jpeg => Feature::ImageJpeg,
        }),
        Block::Field(k) => add(field_feature(*k)),
        Block::Break(_) => add(Feature::Breaks),
    }
}

fn table_features(t: &crate::model::Table, add: &mut impl FnMut(Feature)) {
    add(Feature::Table);
    if t.repeat_header_rows > 0 {
        add(Feature::RepeatHeader);
    }
    if t.rows.iter().flat_map(|r| &r.cells).any(|c| c.span > 1) {
        add(Feature::ColumnSpan);
    }
    if t.rows.iter().any(|r| r.role != RowRole::Body) {
        add(Feature::RowRoles);
    }
    if t.rows
        .iter()
        .flat_map(|r| &r.cells)
        .any(|c| matches!(c.value, CellValue::Blank(_)))
    {
        add(Feature::Blank);
    }
    if t.rows
        .iter()
        .flat_map(|r| &r.cells)
        .any(|c| matches!(c.value, CellValue::Date(_)))
    {
        add(Feature::DateCell);
    }
    if t.rows.iter().flat_map(|r| &r.cells).any(|c| c.indent > 0) {
        add(Feature::CellIndent);
    }
    if !t.column_specs.is_empty()
        || t.rows
            .iter()
            .flat_map(|r| &r.cells)
            .any(|c| c.align.is_some())
    {
        add(Feature::ColumnLayout);
    }
}

fn field_feature(k: FieldKind) -> Feature {
    match k {
        FieldKind::Page | FieldKind::NumPages | FieldKind::PartPages => Feature::PageFields,
        FieldKind::Toc => Feature::Toc,
    }
}

fn inline_features(inlines: &[Inline], add: &mut impl FnMut(Feature)) {
    add(Feature::Text);
    for i in inlines {
        match i {
            Inline::Link { .. } | Inline::Anchor(_) => add(Feature::Links),
            Inline::FieldRef(k) => add(field_feature(*k)),
            Inline::PageRef(_) => add(Feature::PageFields),
            Inline::Blank(_) => add(Feature::Blank),
            Inline::Text(_) | Inline::Run { .. } | Inline::Highlight(_) => {}
        }
    }
}

/// Check a document against a target. Returns the degradation notes, or an error naming the
/// first rejected feature.
///
/// # Errors
/// `Unsupported` when any used feature is `Rejected` for `target`.
pub fn check_target(doc: &Document, target: Target) -> Result<Vec<&'static str>> {
    let mut notes = Vec::new();
    for f in features(doc) {
        match support(f, target) {
            Support::Native => {}
            Support::Degraded(why) => notes.push(why),
            Support::Rejected(why) => return Err(FolioError::Unsupported(why)),
        }
    }
    if target == Target::Docx && part_total_spans_sections(doc) {
        notes.push(PART_SECTIONS_NOTE);
    }
    Ok(notes)
}

/// The DOCX loss note for a part total in a part of several sections.
const PART_SECTIONS_NOTE: &str = "Word counts SECTIONPAGES per section: a part of several sections shows each section's own page count, not the part's";

/// Whether the document has a part total (`PartPages`) and a part made of more than one section
/// (a section that does not start a part joins the one before it), which DOCX cannot count as the
/// layout does.
fn part_total_spans_sections(doc: &Document) -> bool {
    fn field(i: &Inline) -> bool {
        matches!(i, Inline::FieldRef(FieldKind::PartPages))
    }
    fn blocks(bs: &[Block]) -> bool {
        bs.iter().any(|b| match b {
            Block::Field(k) => *k == FieldKind::PartPages,
            Block::Para(p) => p.inlines.iter().any(field),
            Block::Heading(h) => h.inlines.iter().any(field),
            Block::List(l) => l.items.iter().any(|i| i.iter().any(field)),
            Block::Slots(sl) => [&sl.left, &sl.centre, &sl.right]
                .iter()
                .any(|slot| slot.iter().any(field)),
            _ => false,
        })
    }
    let Body::Flow(sections) = &doc.body else {
        return false;
    };
    let used = sections.iter().any(|s| {
        blocks(&s.blocks)
            || blocks(&s.header)
            || blocks(&s.footer)
            || blocks(&s.first_header)
            || s.first_footer.as_deref().is_some_and(blocks)
    });
    used && sections.iter().skip(1).any(|s| !s.starts_part())
}

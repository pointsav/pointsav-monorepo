// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! tool-folio facade (L5): one call from a typed document to a file.
//!
//! ```
//! use tool_folio::{
//!     render, Block, Body, Document, Emu, Inline, Meta, PageSetup, Pagination, Para, Section,
//!     Target,
//! };
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let page = PageSetup {
//!     width: Emu::from_points(595)?,
//!     height: Emu::from_points(842)?,
//!     margin: Emu::from_points(56)?,
//! };
//! let para = Block::Para(Para {
//!     role: String::new(),
//!     inlines: vec![Inline::Text("Hello.".into())],
//!     pagination: Pagination::default(),
//!     align: None,
//! });
//! let doc = Document {
//!     meta: Meta {
//!         title: "Hello".into(),
//!         author: "Synthetic".into(),
//!         date: "2026-01-01".into(),
//!         lang: "en".into(),
//!     },
//!     body: Body::Flow(vec![Section::new(page, vec![para])]),
//! };
//! let artifact = render(&doc, Target::Pdf)?;
//! assert!(artifact.bytes.starts_with(b"%PDF-"));
//! // std::fs::write(format!("out.{}", artifact.extension), &artifact.bytes)?;
//! # Ok(())
//! # }
//! ```
//!
//! [`render`] uses [`Options::default`]; [`render_with`] takes your own. The bytes are exactly
//! what the backend crate's own entry point writes for the same inputs (`render_pdf`,
//! `render_docx_opts`, `render_html_with_notes`, `render_xlsx_with`, `render_csv`): the facade
//! adds no output byte. PDF, DOCX and HTML need a flow body; XLSX and CSV need a workbook body;
//! a mismatch is [`Error::WrongBody`] before anything is rendered.
//!
//! PDF parts rendered through the facade join into one file with [`merge_pdfs`] (re-exported with
//! [`MergePart`], [`MergeOptions`], [`PdfInfo`] and [`PdfA`]); it accepts only files that
//! `tool-folio-pdf` wrote, which is what [`render`] returns for [`Target::Pdf`]. It is not part of
//! [`render`]: a binder is rendered one part at a time and then merged.
//!
//! [`render_binder`] goes one step further: it joins sections that [`render`] wrote into a binder,
//! with a slip sheet before each section, an INDEX button on every section page, a binder outline
//! and viewer settings (see [`Binder`], [`BinderSection`] and [`BinderOptions`]; front matter
//! without a slip sheet, the slip list rows, the button geometry and placement and the slip sheet
//! style are [`SlipEntry`], [`SlipStyle`], [`IndexStyle`], [`IndexPlacement`], [`IndexTarget`] and
//! [`OutlineTarget`]).
//!
//! The types a caller needs to build a document and choose a look are re-exported, so this one
//! dependency is enough.

#![forbid(unsafe_code)]

mod error;
mod options;

pub use error::{BodyKind, Error, Result};
pub use options::{Artifact, FontChoice, Options};

pub use tool_folio_codec::Level;
pub use tool_folio_core::{Emu, FolioError, Ink, Limits};
pub use tool_folio_csv::CsvOptions;
pub use tool_folio_docx::{CompatMode, DocxOptions};
/// The bundled Tinos faces: `bytes(face)` and the licence and substitute-name constants. A
/// consumer needs this only to embed or attribute the font itself (to write a notice, or to name
/// the family a DOCX reader substitutes); rendering needs [`Fonts`] or [`FontChoice`] alone.
pub use tool_folio_fonts_tinos as tinos;
pub use tool_folio_ir::{
    validate, Align, Block, Body, BreakKind, Cell, CellValue, ColWidth, ColumnSpec, Document,
    EdgeBand, EdgeSide, FieldKind, Heading, Image, ImageFormat, Inline, List, Margins, Meta,
    PageSetup, Pagination, Para, PrintSetup, Row, RowRole, RuleWeight, Section, Sheet, Slots,
    Table, Target,
};
pub use tool_folio_layout::{Fonts, ParaStyle, RoleStyle, TableRules, Theme};
pub use tool_folio_pdf::{
    merge_pdfs, ActiveRow, Binder, BinderOptions, BinderSection, IndexPlacement, IndexStyle,
    IndexTarget, Info as PdfInfo, MergeOptions, MergePart, OutlineTarget, PdfA,
    RenderOptions as PdfOptions, SlipEntry, SlipKind, SlipStyle, SlipTarget,
};
pub use tool_folio_xlsx::{CellStyle, StyleMap, XlsxOptions};

use tool_folio_ir::check_target;
use tool_folio_layout::check_target_themed;

/// Render `doc` to `target` with [`Options::default`].
///
/// # Errors
/// As [`render_with`].
pub fn render(doc: &Document, target: Target) -> Result<Artifact> {
    render_with(doc, target, &Options::default())
}

/// Render `doc` to `target`.
///
/// # Errors
/// [`Error::WrongBody`] when the body kind does not suit the target, [`Error::Fonts`] when the
/// bundled faces cannot be loaded (PDF), and [`Error::Backend`] carrying the backend's own
/// [`FolioError`] for anything else (validation, an unsupported feature, a limit).
pub fn render_with(doc: &Document, target: Target, opts: &Options) -> Result<Artifact> {
    check_body(doc, target)?;
    let (bytes, notes) = match target {
        Target::Pdf => (pdf(doc, opts)?, notes(doc, target, opts)?),
        Target::Docx => (docx(doc, opts)?, notes(doc, target, opts)?),
        Target::Html => html(doc, opts)?,
        Target::Xlsx => (xlsx(doc, opts)?, notes(doc, target, opts)?),
        Target::Csv => (csv(doc, opts)?, notes(doc, target, opts)?),
    };
    Ok(Artifact {
        target,
        bytes,
        media_type: options::media_type(target),
        extension: options::extension(target),
        notes,
    })
}

fn backend(target: Target) -> impl Fn(FolioError) -> Error {
    move |source| Error::Backend { target, source }
}

fn kind_of(doc: &Document) -> BodyKind {
    match doc.body {
        Body::Flow(_) => BodyKind::Flow,
        Body::Workbook(_) => BodyKind::Workbook,
    }
}

fn check_body(doc: &Document, target: Target) -> Result<()> {
    let expected = match target {
        Target::Pdf | Target::Docx | Target::Html => BodyKind::Flow,
        Target::Xlsx | Target::Csv => BodyKind::Workbook,
    };
    let found = kind_of(doc);
    if found == expected {
        return Ok(());
    }
    Err(Error::WrongBody {
        target,
        expected,
        found,
    })
}

/// The capability matrix's notes: themed for a flow body, plain for a workbook.
fn notes(doc: &Document, target: Target, opts: &Options) -> Result<Vec<&'static str>> {
    match doc.body {
        Body::Flow(_) => check_target_themed(doc, &opts.theme, target),
        Body::Workbook(_) => check_target(doc, target),
    }
    .map_err(backend(target))
}

/// The faces [`Options::fonts`] names.
fn faces(opts: &Options) -> Result<Fonts<'static>> {
    match opts.fonts {
        FontChoice::Tinos => Fonts::tinos(&opts.limits),
        FontChoice::Std14 => Ok(Fonts::std14()),
        FontChoice::Std14WithTinos => Fonts::std14_with_tinos(&opts.limits),
    }
    .map_err(Error::Fonts)
}

/// Join PDF sections that [`render`] wrote into one binder: a slip sheet before each section, an
/// INDEX button on every section page, a binder outline and viewer settings. The slip sheets and
/// the button label use [`Options::theme`] and [`Options::fonts`] (the button label is the bold
/// sans face); [`Options::limits`] replace the limits in `binder.options`; the other PDF switches
/// (PDF/A, PDF/UA, information dictionary) are those of [`Binder::options`], and the sections must
/// have been rendered the same way. The bytes are exactly what
/// `tool_folio_pdf::assemble_binder` writes for the same inputs.
///
/// # Errors
/// [`Error::Fonts`] when the bundled faces cannot be loaded and [`Error::Backend`] carrying the
/// writer's own [`FolioError`] for anything else (a section this crate did not write, an
/// unsupported PDF/A or PDF/UA combination, a limit).
pub fn render_binder(binder: &Binder<'_>, opts: &Options) -> Result<Artifact> {
    let fonts = faces(opts)?;
    let mut owned = binder.clone();
    owned.options = owned.options.with_limits(opts.limits);
    let bytes = tool_folio_pdf::assemble_binder(&owned, &fonts, &opts.theme)
        .map_err(backend(Target::Pdf))?;
    Ok(Artifact {
        target: Target::Pdf,
        bytes,
        media_type: options::media_type(Target::Pdf),
        extension: options::extension(Target::Pdf),
        notes: Vec::new(),
    })
}

fn pdf(doc: &Document, opts: &Options) -> Result<Vec<u8>> {
    let fonts = faces(opts)?;
    let pdf_opts = PdfOptions {
        limits: opts.limits,
        ..opts.pdf.clone()
    };
    tool_folio_pdf::render_pdf(doc, &fonts, &opts.theme, &pdf_opts).map_err(backend(Target::Pdf))
}

fn docx(doc: &Document, opts: &Options) -> Result<Vec<u8>> {
    tool_folio_docx::render_docx_opts(doc, &opts.theme, &opts.limits, opts.level, &opts.docx)
        .map_err(backend(Target::Docx))
}

fn html(doc: &Document, opts: &Options) -> Result<(Vec<u8>, Vec<&'static str>)> {
    let html_opts = tool_folio_html::RenderOptions {
        limits: opts.limits,
    };
    let (text, notes) = tool_folio_html::render_html_with_notes(doc, &opts.theme, &html_opts)
        .map_err(backend(Target::Html))?;
    Ok((text.into_bytes(), notes))
}

fn xlsx(doc: &Document, opts: &Options) -> Result<Vec<u8>> {
    tool_folio_xlsx::render_xlsx_opts(doc, &opts.styles, &opts.limits, opts.level, &opts.xlsx)
        .map_err(backend(Target::Xlsx))
}

fn csv(doc: &Document, opts: &Options) -> Result<Vec<u8>> {
    tool_folio_csv::render_csv(doc, opts.csv_sheet, opts.csv, &opts.limits)
        .map_err(backend(Target::Csv))
}

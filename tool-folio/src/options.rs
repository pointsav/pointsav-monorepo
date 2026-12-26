// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Options and the artifact the facade returns.

use tool_folio_codec::Level;
use tool_folio_core::Limits;
use tool_folio_csv::CsvOptions;
use tool_folio_docx::DocxOptions;
use tool_folio_ir::Target;
use tool_folio_layout::Theme;
use tool_folio_pdf::RenderOptions as PdfOptions;
use tool_folio_xlsx::{StyleMap, XlsxOptions};

/// Which faces PDF layout measures and embeds. DOCX and HTML name families and ignore this. New
/// choices may be added: match with a wildcard arm.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FontChoice {
    /// The bundled Tinos serif (embedded in a PDF). The default.
    #[default]
    Tinos,
    /// Helvetica, nothing embedded.
    Std14,
    /// Helvetica for the sans family, Tinos for the serif family.
    Std14WithTinos,
}

/// Everything [`render`](crate::render) can be told. [`Options::default`] renders a flow
/// document with the standard theme and Tinos, and a workbook with default styles. New fields
/// may be added: build it with `Options { field: v, ..Options::default() }`.
#[derive(Clone, Debug)]
pub struct Options {
    /// Roles, sizes and colours for PDF, DOCX and HTML.
    pub theme: Theme,
    /// Faces for PDF.
    pub fonts: FontChoice,
    /// Resource limits, handed to every backend (replaces the `limits` of `pdf`).
    pub limits: Limits,
    /// Compression of the DOCX and XLSX ZIP parts. Output is deterministic at every level.
    pub level: Level,
    /// Document-level DOCX switches (language, compatibility mode, prefixed styles only, style
    /// prefix, direct formatting). The default writes none of them.
    pub docx: DocxOptions,
    /// PDF writer switches (tagging, creator, subject, glyph policy). Its `limits` field is
    /// ignored: [`Options::limits`] applies.
    pub pdf: PdfOptions,
    /// Cell styles for XLSX.
    pub styles: StyleMap,
    /// Workbook-level XLSX switches (recalculate on load).
    pub xlsx: XlsxOptions,
    /// CSV dialect choices.
    pub csv: CsvOptions,
    /// Which sheet CSV writes (a CSV file holds one sheet).
    pub csv_sheet: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            theme: Theme::standard(),
            fonts: FontChoice::default(),
            limits: Limits::default(),
            level: Level::Default,
            docx: DocxOptions::default(),
            pdf: PdfOptions::default(),
            styles: StyleMap::default(),
            xlsx: XlsxOptions::default(),
            csv: CsvOptions::default(),
            csv_sheet: 0,
        }
    }
}

/// A rendered file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artifact {
    /// The target that was written.
    pub target: Target,
    /// The file's bytes (HTML is UTF-8).
    pub bytes: Vec<u8>,
    /// Media type for a content-type header or attachment.
    pub media_type: &'static str,
    /// File extension without the dot.
    pub extension: &'static str,
    /// What the target degraded for this document (the capability matrix's loss notes). Empty
    /// when everything was written natively.
    pub notes: Vec<&'static str>,
}

/// Media type of a target.
#[must_use]
pub(crate) fn media_type(target: Target) -> &'static str {
    match target {
        Target::Pdf => "application/pdf",
        Target::Docx => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        Target::Html => "text/html; charset=utf-8",
        Target::Xlsx => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        Target::Csv => "text/csv; charset=utf-8",
    }
}

/// File extension of a target.
#[must_use]
pub(crate) fn extension(target: Target) -> &'static str {
    match target {
        Target::Pdf => "pdf",
        Target::Docx => "docx",
        Target::Html => "html",
        Target::Xlsx => "xlsx",
        Target::Csv => "csv",
    }
}

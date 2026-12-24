// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! tool-folio-xlsx (L4): IR workbook to `SpreadsheetML`, packaged as a deterministic
//! ZIP (parts stored by default, deflated on request). Strings are inline (no shared-string table); every formula carries its
//! caller-supplied cached value, which is the cell's own value.
//!
//! Design: BRIEF-tool-folio-architecture. Tasks F6.2, F6.3.

#![forbid(unsafe_code)]

mod sheet;
mod sheet_extra;
mod styles;
mod workbook;
mod xml;

pub use styles::{Align, CellStyle, Rule, StyleMap};

use tool_folio_codec::{Level, ZipWriter};
use tool_folio_core::{FolioError, Limits, Result};
use tool_folio_ir::{check_target, validate, Body, Document, Target};

/// Render a workbook document as a `.xlsx` package with every part stored (no compression).
///
/// # Errors
/// Any [`validate`] failure, `Unsupported` for a flow body or CMYK colour, `Invalid` for a bad
/// number format or text XML cannot carry, and `Limit` when `limits` or sheet bounds are exceeded.
pub fn render_xlsx(doc: &Document, map: &StyleMap, limits: &Limits) -> Result<Vec<u8>> {
    render_xlsx_with(doc, map, limits, Level::Store)
}

/// Workbook-level switches of the XLSX writer. The default writes none of them, and the bytes are
/// then those of a writer without this type. Build with `XlsxOptions::default().with_...`.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XlsxOptions {
    /// Write `<calcPr fullCalcOnLoad="1"/>` so Excel recomputes every formula when it opens the
    /// file instead of trusting the cached values.
    pub recalc_on_load: bool,
}

impl XlsxOptions {
    /// Ask Excel to recalculate every formula on load.
    #[must_use]
    pub fn with_recalc_on_load(mut self, on: bool) -> Self {
        self.recalc_on_load = on;
        self
    }
}

/// Render a workbook document as a `.xlsx` package whose parts are deflated at `level` (a part
/// that does not shrink stays stored). `Level::Store` gives exactly the bytes of [`render_xlsx`];
/// the output is deterministic at every level.
///
/// # Errors
/// As [`render_xlsx`].
pub fn render_xlsx_with(
    doc: &Document,
    map: &StyleMap,
    limits: &Limits,
    level: Level,
) -> Result<Vec<u8>> {
    render_xlsx_opts(doc, map, limits, level, &XlsxOptions::default())
}

/// As [`render_xlsx_with`], with the workbook-level switches of `opts`.
///
/// # Errors
/// As [`render_xlsx`].
pub fn render_xlsx_opts(
    doc: &Document,
    map: &StyleMap,
    limits: &Limits,
    level: Level,
    opts: &XlsxOptions,
) -> Result<Vec<u8>> {
    validate(doc, limits)?;
    check_target(doc, Target::Xlsx)?;
    let Body::Workbook(sheets) = &doc.body else {
        return Err(FolioError::Unsupported("XLSX needs a workbook body"));
    };
    let mut reg = styles::Registry::new();
    let mut parts = Vec::new();
    for (i, s) in sheets.iter().enumerate() {
        parts.push(sheet::sheet_xml(s, i == 0, map, &mut reg)?);
    }
    let mut zip = ZipWriter::with_compression(*limits, level);
    zip.add(
        "[Content_Types].xml",
        workbook::content_types(sheets.len()).as_bytes(),
    )?;
    zip.add("_rels/.rels", workbook::root_rels().as_bytes())?;
    zip.add(
        "xl/workbook.xml",
        workbook::workbook_xml(sheets, opts.recalc_on_load)?.as_bytes(),
    )?;
    zip.add(
        "xl/_rels/workbook.xml.rels",
        workbook::workbook_rels(sheets.len()).as_bytes(),
    )?;
    zip.add("xl/styles.xml", styles::styles_xml(&reg)?.as_bytes())?;
    for (i, p) in parts.iter().enumerate() {
        zip.add(
            &format!("xl/worksheets/sheet{}.xml", i.saturating_add(1)),
            p.as_bytes(),
        )?;
    }
    zip.add(
        "docProps/core.xml",
        workbook::core_props(&doc.meta)?.as_bytes(),
    )?;
    zip.finish()
}

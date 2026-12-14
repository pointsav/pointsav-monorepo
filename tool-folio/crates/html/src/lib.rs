// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! tool-folio-html (L4): IR to a self-contained, semantic HTML5 document.
//!
//! HTML reflows, so the output is written from the IR, not from the laid-out page tree: headings
//! become `<h1>` to `<h6>`, paragraphs `<p>`, lists `<ul>` and `<ol>`, tables `<table>` with
//! `<thead>`, `<colgroup>` and column spans, images `data:` URIs, and the theme becomes one
//! `<style>` block. The output is a pure function of the document, theme and options: no clock,
//! no environment, no unordered iteration.
//!
//! Safety: text and attribute values are escaped; links may only be `http`, `https`, `mailto`,
//! a fragment or a relative reference; images are `data:image/png` or `data:image/jpeg` only;
//! there is no script, no event handler and no external resource, and a
//! Content-Security-Policy `<meta>` forbids everything but inline style and `data:` images.
//!
//! Design: BRIEF-tool-folio-architecture. Task F7.1.

#![forbid(unsafe_code)]

mod base64;
mod blocks;
mod css;
mod cx;
mod escape;
mod format_css;
mod image;
mod inline;
mod out;
mod page;
mod table;
mod units;

use tool_folio_core::{FolioError, Limits, Result};
use tool_folio_ir::{validate, Body, Document, Target};
use tool_folio_layout::{check_target_themed, Theme};

/// Options for [`render_html`]. Nothing here is read from a clock or the environment.
#[derive(Clone, Copy, Debug, Default)]
pub struct RenderOptions {
    /// Resource limits. The output may not exceed `max_file_bytes`; images and tables are
    /// checked against the other limits by `validate`.
    pub limits: Limits,
}

/// Render a flow document as an HTML5 document.
///
/// # Errors
/// Any [`validate`] failure; `Unsupported` for a workbook body (the capability matrix rejects
/// it for HTML); `Invalid` for a bad theme, column widths that do not resolve, or a link target
/// outside the allow-list (`http`, `https`, `mailto`, fragment, relative); `Limit` when the
/// output would pass `opts.limits.max_file_bytes()`.
pub fn render_html(doc: &Document, theme: &Theme, opts: &RenderOptions) -> Result<String> {
    render_html_with_notes(doc, theme, opts).map(|(html, _)| html)
}

/// Like [`render_html`], and also returns the degradation notes the capability matrix reports
/// for the features the document uses (for example that page-number fields are omitted).
///
/// # Errors
/// As [`render_html`].
pub fn render_html_with_notes(
    doc: &Document,
    theme: &Theme,
    opts: &RenderOptions,
) -> Result<(String, Vec<&'static str>)> {
    validate(doc, &opts.limits)?;
    let notes = check_target_themed(doc, theme, Target::Html)?;
    theme.check()?;
    let Body::Flow(sections) = &doc.body else {
        return Err(FolioError::Unsupported("HTML output of a workbook"));
    };
    let html = page::document(doc, sections, theme, &opts.limits)?;
    Ok((html, notes))
}

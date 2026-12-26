// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! tool-folio-docx (L4): IR to `WordprocessingML`, packaged as a deterministic ZIP (parts stored by default, deflated on request).
//!
//! Design: BRIEF-tool-folio-architecture. Task F3.1 (package); body content follows in F3.2+.

#![forbid(unsafe_code)]

mod body;
mod ctx;
mod direct;
mod document;
mod format;
mod image;
mod list;
mod options;
mod package;
mod table;
mod xml;

pub use options::{
    CompatMode, DocxOptions, MAX_LANG_TAG_BYTES, MAX_STYLE_NAME_CHARS, MAX_STYLE_PREFIX_CHARS,
};

use tool_folio_codec::{Level, ZipWriter};
use tool_folio_core::{Limits, Result};
use tool_folio_ir::{check_target, features, validate, Document, Feature, Target};
use tool_folio_layout::{check_target_themed, Theme};

/// Render a flow document as a `.docx` package with every part stored (no compression).
///
/// # Errors
/// Any [`validate`] failure, `Unsupported` for a feature DOCX rejects, `Invalid` for text XML
/// cannot carry, and `Limit` when `limits` is exceeded.
pub fn render_docx(doc: &Document, limits: &Limits) -> Result<Vec<u8>> {
    render_docx_with(doc, limits, Level::Store)
}

/// Render a flow document as a `.docx` package whose parts are deflated at `level` (a part that
/// does not shrink stays stored). `Level::Store` gives exactly the bytes of [`render_docx`]; the
/// output is deterministic at every level.
///
/// # Errors
/// As [`render_docx`].
pub fn render_docx_with(doc: &Document, limits: &Limits, level: Level) -> Result<Vec<u8>> {
    write_docx(doc, None, limits, (level, options::Resolved::default()))
}

/// Render a flow document with the formatting of `theme` in `styles.xml`: role styles carry the
/// fonts (a serif role names Times New Roman), sizes, bold, italic, colour, underline and, for a
/// paragraph role, alignment, indent, spacing, an exact line height for a fixed leading and the
/// keep rules; the document defaults take the theme's body size and family; heading styles take
/// its heading sizes and spacing; cells of a row with a row style carry it as run properties. Row
/// roles, cell indents and spacers are written as in [`render_docx_with`], with the theme's rule
/// weights and colour and its indent step. Parts are deflated at `level`.
///
/// # Errors
/// As [`render_docx`], and `Invalid` for a theme that fails [`Theme::check`].
pub fn render_docx_themed(
    doc: &Document,
    theme: &Theme,
    limits: &Limits,
    level: Level,
) -> Result<Vec<u8>> {
    theme.check()?;
    write_docx(
        doc,
        Some(theme),
        limits,
        (level, options::Resolved::default()),
    )
}

/// As [`render_docx_themed`], with the document-level switches of `opts`: the document language
/// as `w:lang`, a compatibility mode, only the document's own prefixed styles, a style-name
/// prefix, and direct paragraph and run formatting. [`DocxOptions::default`] gives exactly the
/// bytes of [`render_docx_themed`].
///
/// # Errors
/// As [`render_docx_themed`]; `Invalid` when `opts.lang` is set and `Meta::lang` is not a
/// language tag of the accepted shape, or a style prefix or (with a prefix or `ts_only_styles`)
/// a role used as a style name has a control, bidirectional or invisible character; `Limit` for
/// a prefix over [`MAX_STYLE_PREFIX_CHARS`] characters or a style name over
/// [`MAX_STYLE_NAME_CHARS`].
pub fn render_docx_opts(
    doc: &Document,
    theme: &Theme,
    limits: &Limits,
    level: Level,
    opts: &DocxOptions,
) -> Result<Vec<u8>> {
    theme.check()?;
    let resolved = options::resolve(opts, &doc.meta.lang)?;
    write_docx(doc, Some(theme), limits, (level, resolved))
}

fn write_docx(
    doc: &Document,
    theme: Option<&Theme>,
    limits: &Limits,
    (level, opts): (Level, options::Resolved),
) -> Result<Vec<u8>> {
    validate(doc, limits)?;
    match theme {
        Some(t) => check_target_themed(doc, t, Target::Docx)?,
        None => check_target(doc, Target::Docx)?,
    };
    let compat = opts.compat;
    let (document_xml, cx) = document::document_xml(doc, theme, limits, opts)?;
    // `updateFields` makes Word ask "update the fields in this document?" on every open, so it is written only for
    // what a cached result cannot know: a table of contents or a total-page count. A PAGE field in a header or footer
    // is filled by Word as it lays the page out and needs no refresh.
    let update = features(doc).contains(&Feature::Toc) || uses_page_count(doc);
    let settings = update || compat.is_some();
    let mut zip = ZipWriter::with_compression(*limits, level);
    zip.add(
        "[Content_Types].xml",
        package::content_types(&cx.parts, &cx.media, !cx.nums.is_empty(), settings).as_bytes(),
    )?;
    zip.add("_rels/.rels", package::root_rels().as_bytes())?;
    zip.add("word/document.xml", document_xml.as_bytes())?;
    zip.add(
        "word/_rels/document.xml.rels",
        package::document_rels(&cx, !cx.nums.is_empty(), settings)?.as_bytes(),
    )?;
    zip.add("word/styles.xml", package::styles(&cx)?.as_bytes())?;
    if settings {
        zip.add(
            "word/settings.xml",
            package::settings(update, compat).as_bytes(),
        )?;
    }
    if !cx.nums.is_empty() {
        zip.add(
            "word/numbering.xml",
            list::numbering_xml(&cx.nums).as_bytes(),
        )?;
    }
    for p in &cx.parts {
        zip.add(&p.name, p.xml.as_bytes())?;
    }
    for m in &cx.media {
        zip.add(&m.name, &m.data)?;
    }
    zip.add(
        "docProps/core.xml",
        package::core_props(&doc.meta)?.as_bytes(),
    )?;
    zip.finish()
}

/// True when the document has a total-page (`NUMPAGES`), part-total (`SECTIONPAGES`) or page-reference
/// (`PAGEREF`) field anywhere: in a block, in a paragraph, in a header or in a footer.
fn uses_page_count(doc: &Document) -> bool {
    use tool_folio_ir::{Block, Body, FieldKind, Inline};
    fn in_blocks(blocks: &[Block]) -> bool {
        blocks.iter().any(|b| match b {
            Block::Field(k) => matches!(k, FieldKind::NumPages | FieldKind::PartPages),
            Block::Para(p) => p.inlines.iter().any(is_count),
            Block::Heading(h) => h.inlines.iter().any(is_count),
            Block::List(l) => l.items.iter().any(|i| i.iter().any(is_count)),
            Block::Slots(sl) => [&sl.left, &sl.centre, &sl.right]
                .iter()
                .any(|slot| slot.iter().any(is_count)),
            _ => false,
        })
    }
    fn is_count(i: &Inline) -> bool {
        matches!(
            i,
            Inline::FieldRef(FieldKind::NumPages | FieldKind::PartPages) | Inline::PageRef(_)
        )
    }
    match &doc.body {
        Body::Flow(sections) => sections.iter().any(|s| {
            in_blocks(&s.blocks)
                || in_blocks(&s.header)
                || in_blocks(&s.footer)
                || in_blocks(&s.first_header)
                || s.first_footer.as_deref().is_some_and(in_blocks)
        }),
        Body::Workbook(_) => false,
    }
}

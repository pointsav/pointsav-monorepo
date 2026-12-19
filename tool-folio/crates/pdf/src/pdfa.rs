// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! PDF/A-2b and PDF/A-3b output and PDF/UA identification (task F5.7).
//!
//! With [`PdfDoc::set_pdfa`] the writer adds what ISO 19005 asks of the file itself: an XMP
//! metadata stream in the catalog, an `/OutputIntents` entry whose profile is a generated ICC v2.1
//! sRGB profile, a `/ModDate` (equal to the creation date) and the print flag on every link
//! annotation; and it refuses what it cannot make conforming (fonts that are not embedded,
//! `DeviceCMYK` colour, PDF/UA without a title or language). What is and is not checked is listed
//! in `assurance/REQUIREMENTS.md` (FOLIO-REQ-085 to FOLIO-REQ-092); no validator has certified the output.

use crate::doc::{FontKind, PdfDoc};
use crate::icc::{srgb_profile, DESCRIPTION};
use crate::nav::{date_digits, Bookmark, Info, LinkTarget};
use crate::objects::{stream, stream_packed, Objects};
use crate::syntax::literal_string;
use crate::tags::{StructElem, StructKid};
use crate::xmp::{escape, packet};
use tool_folio_core::{FolioError, Limits, Result};
use tool_folio_font::Font;

/// The PDF/A level, always conformance level B (basic).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfA {
    /// ISO 19005-2, level B: `pdfaid:part` 2.
    A2b,
    /// ISO 19005-3, level B: `pdfaid:part` 3. Part 3 differs from part 2 only in allowing embedded
    /// files of any type; this writer embeds none, so the file is the same as for [`PdfA::A2b`]
    /// except for the part number in the XMP packet.
    A3b,
}

impl PdfA {
    /// The `pdfaid:part` value.
    pub(crate) fn part(self) -> u8 {
        match self {
            PdfA::A2b => 2,
            PdfA::A3b => 3,
        }
    }
}

/// The longest string a PDF/A file may hold, in bytes.
const MAX_STRING: usize = 32_767;
/// The longest name a PDF/A file may hold, in bytes.
const MAX_NAME: usize = 127;

/// The standard structure types of ISO 32000-1 (14.8.4): the only ones PDF/A output uses, since no
/// `/RoleMap` is written.
const STANDARD_TAGS: &[&str] = &[
    "Document",
    "Part",
    "Art",
    "Sect",
    "Div",
    "BlockQuote",
    "Caption",
    "TOC",
    "TOCI",
    "Index",
    "NonStruct",
    "Private",
    "P",
    "H",
    "H1",
    "H2",
    "H3",
    "H4",
    "H5",
    "H6",
    "L",
    "LI",
    "Lbl",
    "LBody",
    "Table",
    "TR",
    "TH",
    "TD",
    "THead",
    "TBody",
    "TFoot",
    "Span",
    "Quote",
    "Note",
    "Reference",
    "BibEntry",
    "Code",
    "Link",
    "Annot",
    "Ruby",
    "RB",
    "RT",
    "RP",
    "Warichu",
    "WT",
    "WP",
    "Figure",
    "Formula",
    "Form",
];

/// Bytes of `s` as a PDF text string (`text_string`): ASCII as it is, anything else UTF-16BE with
/// a byte order mark.
fn text_len(s: &str) -> usize {
    if s.bytes().all(|b| (0x20..=0x7E).contains(&b)) {
        s.len()
    } else {
        s.encode_utf16().count().saturating_mul(2).saturating_add(2)
    }
}

fn string_ok(bytes: usize) -> Result<()> {
    if bytes > MAX_STRING {
        return Err(FolioError::Limit("PDF/A string length"));
    }
    Ok(())
}

fn tag_ok(tag: &str) -> Result<()> {
    if tag.len() > MAX_NAME {
        return Err(FolioError::Limit("PDF/A name length"));
    }
    if !STANDARD_TAGS.contains(&tag) {
        return Err(FolioError::Unsupported(
            "PDF/A needs standard structure types (no RoleMap is written)",
        ));
    }
    Ok(())
}

fn elem_tags(e: &StructElem) -> Result<()> {
    tag_ok(&e.tag)?;
    if let Some(a) = &e.alt {
        string_ok(text_len(a))?;
    }
    for k in &e.kids {
        if let StructKid::Elem(c) = k {
            elem_tags(c)?;
        }
    }
    Ok(())
}

fn outline_strings(items: &[Bookmark]) -> Result<()> {
    for b in items {
        string_ok(text_len(&b.title))?;
        outline_strings(&b.children)?;
    }
    Ok(())
}

/// The heading level of an `H1` to `H6` tag.
fn heading_level(tag: &str) -> Option<u8> {
    let d = tag.strip_prefix('H')?;
    match d.as_bytes() {
        [c @ b'1'..=b'6'] => Some(c.saturating_sub(b'0')),
        _ => None,
    }
}

fn has_header_cell(e: &StructElem) -> bool {
    e.tag == "TH"
        || e.kids.iter().any(|k| match k {
            StructKid::Elem(c) => has_header_cell(c),
            _ => false,
        })
}

/// PDF/UA conditions on the structure tree, in document order: the first heading is `H1`, a
/// heading is at most one level deeper than the one before, and every table has a header cell.
fn ua_walk(e: &StructElem, last: &mut u8) -> Result<()> {
    if let Some(level) = heading_level(&e.tag) {
        if *last == 0 && level != 1 {
            return Err(FolioError::Invalid("PDF/UA first heading must be level 1"));
        }
        if level > last.saturating_add(1) {
            return Err(FolioError::Invalid("PDF/UA heading levels skip"));
        }
        *last = level;
    }
    if e.tag == "Table" && !has_header_cell(e) {
        return Err(FolioError::Invalid("PDF/UA table needs a header row"));
    }
    for k in &e.kids {
        if let StructKid::Elem(c) = k {
            ua_walk(c, last)?;
        }
    }
    Ok(())
}

impl PdfDoc {
    /// Ask for PDF/A output (or turn it off with `None`, the default), and for the PDF/UA checks
    /// (`ua`). The checks apply to a document that has a structure tree: a title and a language
    /// are required, the first heading is `H1`, heading levels do not skip, and every table has a
    /// header cell. With PDF/A on, `ua` also writes the PDF/UA-1 identification to the XMP packet.
    /// With PDF/A off the identification is not written (there is no XMP packet).
    pub fn set_pdfa(&mut self, level: Option<PdfA>, ua: bool) {
        self.pdfa = level;
        self.pdfua = ua;
    }

    /// Whether PDF/A output was asked for.
    pub(crate) fn is_pdfa(&self) -> bool {
        self.pdfa.is_some()
    }

    /// The text of the information dictionary must be carryable in XML (PDF/A only); checked
    /// before any page work by `render_tree`, and again by [`PdfDoc::build`].
    pub(crate) fn pdfa_metadata_check(&self) -> Result<()> {
        if self.pdfa.is_none() {
            return Ok(());
        }
        for s in [
            &self.info.title,
            &self.info.author,
            &self.info.subject,
            &self.info.keywords,
            &self.info.creator,
            &self.info.lang,
        ]
        .into_iter()
        .flatten()
        {
            escape(s)?;
        }
        Ok(())
    }

    /// Refuse a document that cannot be written as PDF/A (or violates a requested PDF/UA check),
    /// before any object is written.
    pub(crate) fn pdfa_check(&self) -> Result<()> {
        if self.pdfua {
            if let Some(root) = &self.structure {
                if self.info.title.as_deref().is_none_or(str::is_empty) {
                    return Err(FolioError::Invalid("PDF/UA needs a document title"));
                }
                if self.info.lang.is_none() {
                    return Err(FolioError::Invalid("PDF/UA needs a document language"));
                }
                ua_walk(root, &mut 0)?;
            }
        }
        if self.pdfa.is_none() {
            return Ok(());
        }
        self.pdfa_metadata_check()?;
        self.pdfa_font_check()?;
        self.pdfa_colour_check()?;
        self.pdfa_string_check()?;
        if let Some(root) = &self.structure {
            elem_tags(root)?;
        }
        self.pages
            .iter()
            .flat_map(|p| p.tags.iter())
            .try_for_each(|t| tag_ok(t))
    }

    /// Standard fonts are not embedded; the names of embedded fonts must fit a PDF/A name.
    fn pdfa_font_check(&self) -> Result<()> {
        for (i, kind) in self.fonts.iter().enumerate() {
            if !self.pages.iter().any(|p| p.fonts.contains(&i)) {
                continue;
            }
            match kind {
                FontKind::Std(_) => {
                    return Err(FolioError::Unsupported(
                        "PDF/A needs embedded fonts; supply TrueType faces",
                    ));
                }
                FontKind::Ttf { data, .. } => {
                    let font = Font::parse(data, &self.limits)?;
                    let base = font.postscript_name().filter(|n| !n.is_empty());
                    // Subset tag, `+`, and the name (`EmbeddedFont` when the font has none).
                    let len = base.map_or(12, |n| n.len()).saturating_add(7);
                    if len > MAX_NAME {
                        return Err(FolioError::Limit("PDF/A name length"));
                    }
                }
            }
        }
        Ok(())
    }

    /// Only the output intent's colour space (RGB) and device-independent or grey colour is used.
    fn pdfa_colour_check(&self) -> Result<()> {
        let cmyk_image = self
            .images
            .iter()
            .enumerate()
            .any(|(i, img)| img.is_cmyk() && self.pages.iter().any(|p| p.images.contains(&i)));
        if cmyk_image || self.pages.iter().any(|p| p.cmyk) {
            return Err(FolioError::Unsupported(
                "PDF/A needs a CMYK output intent for DeviceCMYK colour; use Gray or Rgb",
            ));
        }
        Ok(())
    }

    /// Every string the writer emits fits a PDF/A string: information values, link contents and
    /// targets, destination names, bookmark titles and alternative texts.
    fn pdfa_string_check(&self) -> Result<()> {
        for s in [
            &self.info.title,
            &self.info.author,
            &self.info.subject,
            &self.info.keywords,
            &self.info.creator,
            &self.info.lang,
        ]
        .into_iter()
        .flatten()
        {
            string_ok(text_len(s))?;
        }
        for l in self.pages.iter().flat_map(|p| p.links.iter()) {
            if let Some(c) = &l.contents {
                string_ok(text_len(c))?;
            }
            if let LinkTarget::Uri(u) | LinkTarget::Named(u) = &l.target {
                string_ok(u.len())?;
            }
        }
        for name in self.dests.keys() {
            string_ok(name.len())?;
        }
        outline_strings(&self.outline)
    }

    /// Write the XMP stream and the output intent; returns the extra catalog entries.
    pub(crate) fn pdfa_catalog(&self, o: &mut Objects) -> Result<String> {
        let Some(level) = self.pdfa else {
            return Ok(String::new());
        };
        let ua = self.pdfua && self.structure.is_some();
        pdfa_entries(o, &self.info, level, ua, &self.limits)
    }
}

/// Write the XMP stream for `info` at `level` (with the PDF/UA identification when `ua`) and the
/// sRGB output intent; returns the extra catalog entries. Shared by [`PdfDoc::build`] and the
/// merge.
pub(crate) fn pdfa_entries(
    o: &mut Objects,
    info: &Info,
    level: PdfA,
    ua: bool,
    limits: &Limits,
) -> Result<String> {
    let date = match &info.creation_date {
        Some(d) => {
            date_digits(d)?;
            Some(d.as_str())
        }
        None => None,
    };
    let xmp = packet(info, level, ua, date)?;
    let meta = o.add(stream("/Type /Metadata /Subtype /XML", &xmp))?;
    let icc = o.add(stream_packed(
        "/N 3 /Alternate /DeviceRGB",
        &srgb_profile(),
        true,
        limits,
    ))?;
    let id = String::from_utf8_lossy(&literal_string(DESCRIPTION.as_bytes())).into_owned();
    Ok(format!(
        " /Metadata {meta} 0 R /OutputIntents [<< /Type /OutputIntent /S /GTS_PDFA1 \
/OutputConditionIdentifier {id} /Info {id} /DestOutputProfile {icc} 0 R >>]"
    ))
}

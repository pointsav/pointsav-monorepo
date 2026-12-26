// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! `word/document.xml`.

use crate::body::block;
use crate::ctx::{Ctx, Part};
use crate::options::Resolved;
use crate::package::{DECL, NS_R, NS_W};
use core::fmt::Write;
use tool_folio_core::{Emu, FolioError, Limits, Result};
use tool_folio_ir::{Block, Body, Document, Section};
use tool_folio_layout::Theme;

/// EMU per twip, the unit `WordprocessingML` page geometry uses.
const EMU_PER_TWIP: i64 = 635;

/// Convert EMU to whole twips, rounding half away from zero.
fn twips(e: Emu) -> Result<i64> {
    Emu::from_ratio(e.raw(), 1, EMU_PER_TWIP).map(Emu::raw)
}

/// The `w:sectPr` for one section: header and footer references, page geometry, `w:titlePg`.
fn sect_pr(sec: &Section, refs: &str) -> Result<String> {
    let p = &sec.page;
    let m = sec.margins();
    let (w, h) = (twips(p.width)?, twips(p.height)?);
    let (top, bottom, left) = (twips(m.top)?, twips(m.bottom)?, twips(m.left)?);
    // The text area is the content width in EMU rounded once to twips (the width tables resolve
    // against); the right margin takes the rounding, so left margin + text + right margin is the
    // page width. For a page that is a whole number of twips this is the right margin itself.
    let text = twips(m.text_width(p.width)?)?;
    let right = w.saturating_sub(left).saturating_sub(text).max(0);
    let restart = if sec.restart_page_numbers {
        "<w:pgNumType w:start=\"1\"/>"
    } else {
        ""
    };
    // Header and footer sit half a margin from their edge, at most half an inch.
    let half = |v: i64| v.checked_div(2).unwrap_or(0).clamp(0, 720);
    let (hdr, ftr) = (half(top), half(bottom));
    let title = if sec.different_first_page {
        "<w:titlePg/>"
    } else {
        ""
    };
    // A page wider than it is tall is a landscape page; Word and printers read the orientation from `w:orient`.
    let orient = if w > h { " w:orient=\"landscape\"" } else { "" };
    Ok(format!(
        "<w:sectPr>{refs}<w:pgSz w:w=\"{w}\" w:h=\"{h}\"{orient}/><w:pgMar w:top=\"{top}\" w:right=\"{right}\" w:bottom=\"{bottom}\" w:left=\"{left}\" w:header=\"{hdr}\" w:footer=\"{ftr}\" w:gutter=\"0\"/>{restart}{title}</w:sectPr>"
    ))
}

/// One header or footer part: its blocks written into `word/{kind}{n}{suffix}.xml`; returns the relationship id.
fn chrome_part(
    blocks: &[Block],
    footer: bool,
    n: usize,
    suffix: &str,
    cx: &mut Ctx,
) -> Result<String> {
    let (tag, kind) = if footer {
        ("ftr", "footer")
    } else {
        ("hdr", "header")
    };
    let mut xml = format!("{DECL}<w:{tag} xmlns:w=\"{NS_W}\" xmlns:r=\"{NS_R}\">");
    cx.in_part = true;
    for b in blocks {
        block(&mut xml, b, cx)?;
    }
    // Every header, footer and table cell must end with a paragraph (Word insists).
    if blocks.is_empty() || matches!(blocks.last(), Some(Block::Table(_))) {
        xml.push_str("<w:p/>");
    }
    cx.in_part = false;
    write!(xml, "</w:{tag}>").ok();
    let rel_id = format!("rId{}{n}{suffix}", if footer { "F" } else { "H" });
    cx.parts.push(Part {
        name: format!("word/{kind}{n}{suffix}.xml"),
        rel_id: rel_id.clone(),
        footer,
        xml,
    });
    Ok(rel_id)
}

/// Write the header or footer parts for section `n` (1-based) and return their reference element(s).
///
/// A section with no reference would inherit the previous section's header or footer, so when any
/// section of the document has one of this kind, a section without gets an empty part. With a
/// distinct first page the header is the section's `first_header` (an empty part when it is empty, so the
/// section does not inherit the previous section's first-page header) and the
/// footer is its `first_footer` (the section's footer when `None`).
fn chrome(sec: &Section, footer: bool, n: usize, any: bool, cx: &mut Ctx) -> Result<String> {
    let blocks = if footer { &sec.footer } else { &sec.header };
    let first_blocks: Option<&Vec<Block>> = if !sec.different_first_page {
        None
    } else if footer {
        sec.first_footer.as_ref()
    } else {
        Some(&sec.first_header)
    };
    // A section with nothing of this kind, in a document where no section has any, writes nothing.
    let has_first = first_blocks.is_some_and(|f| footer || !f.is_empty());
    if blocks.is_empty() && !any && !has_first {
        return Ok(String::new());
    }
    let kind = if footer { "footer" } else { "header" };
    let rel_id = chrome_part(blocks, footer, n, "", cx)?;
    let mut refs = format!("<w:{kind}Reference w:type=\"default\" r:id=\"{rel_id}\"/>");
    match first_blocks {
        Some(fb) => {
            let first_id = chrome_part(fb, footer, n, "f", cx)?;
            write!(
                refs,
                "<w:{kind}Reference w:type=\"first\" r:id=\"{first_id}\"/>"
            )
            .ok();
        }
        // With a distinct first page and no first footer of its own, the footer repeats on page one.
        None if footer && sec.different_first_page => {
            write!(
                refs,
                "<w:footerReference w:type=\"first\" r:id=\"{rel_id}\"/>"
            )
            .ok();
        }
        None => {}
    }
    Ok(refs)
}

/// The document part, and the context the other parts need.
pub(crate) fn document_xml(
    doc: &Document,
    theme: Option<&Theme>,
    limits: &Limits,
    opts: Resolved,
) -> Result<(String, Ctx)> {
    let Body::Flow(sections) = &doc.body else {
        return Err(FolioError::Unsupported("DOCX needs a flow body"));
    };
    let mut cx = Ctx {
        theme: theme.cloned(),
        limits: *limits,
        opts,
        ..Ctx::default()
    };
    let mut s = format!("{DECL}<w:document xmlns:w=\"{NS_W}\" xmlns:r=\"{NS_R}\"><w:body>");
    let count = sections.len();
    let any_header = sections
        .iter()
        .any(|s| !s.header.is_empty() || !s.first_header.is_empty());
    let any_footer = sections
        .iter()
        .any(|s| !s.footer.is_empty() || s.first_footer.is_some());
    for (i, sec) in sections.iter().enumerate() {
        let margins = sec.margins();
        cx.content_emu = margins.text_width(sec.page.width)?;
        cx.content_twips = twips(cx.content_emu)?;
        cx.content_height = margins.text_height(sec.page.height)?;
        for b in &sec.blocks {
            block(&mut s, b, &mut cx)?;
        }
        if matches!(sec.blocks.last(), Some(Block::Table(_))) {
            s.push_str("<w:p/>");
        }
        let n = i.saturating_add(1);
        let mut refs = chrome(sec, false, n, any_header, &mut cx)?;
        refs.push_str(&chrome(sec, true, n, any_footer, &mut cx)?);
        let pr = sect_pr(sec, &refs)?;
        if i.saturating_add(1) == count {
            s.push_str(&pr);
        } else {
            // A non-final section's properties ride the last paragraph of that section.
            write!(s, "<w:p><w:pPr>{pr}</w:pPr></w:p>").ok();
        }
    }
    s.push_str("</w:body></w:document>");
    if cx.anchor_links.iter().any(|a| !cx.anchors.contains(a)) {
        return Err(FolioError::Invalid(
            "internal link points to an anchor that does not exist",
        ));
    }
    Ok((s, cx))
}

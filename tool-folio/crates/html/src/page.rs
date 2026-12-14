// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The document shell: head, sections with their header and footer regions, and assembly.

use crate::blocks::blocks;
use crate::css::stylesheet;
use crate::cx::Cx;
use crate::escape::esc;
use crate::out::Out;
use crate::units::add;
use tool_folio_core::{Limits, Result};
use tool_folio_ir::{Document, Meta, Section};
use tool_folio_layout::Theme;

/// The Content-Security-Policy written into every document: no script, no network, only
/// inline style and `data:` images.
pub(crate) const CSP: &str = "default-src 'none'; img-src data:; style-src 'unsafe-inline'";

/// Render the sections of a validated flow document.
///
/// # Errors
/// Any error of a block, or `Limit` at the output cap.
pub(crate) fn document(
    doc: &Document,
    sections: &[Section],
    theme: &Theme,
    limits: &Limits,
) -> Result<String> {
    let cap = limits.max_file_bytes();
    let mut cx = Cx::new(theme, limits, sections);
    let mut body = Out::new(cap);
    body.put("<body>\n<main class=\"doc\">\n")?;
    let first = sections.first().map(|s| (s.page, s.margins()));
    for (i, s) in sections.iter().enumerate() {
        cx.content = s.margins().text_width(s.page.width)?;
        let class = if Some((s.page, s.margins())) == first {
            "sec".to_string()
        } else {
            format!("sec s{i}")
        };
        body.put(&format!("<section class=\"{class}\">\n"))?;
        region(&mut cx, &mut body, "header", &s.header)?;
        cx.in_body = true;
        blocks(&mut cx, &mut body, &s.blocks)?;
        cx.in_body = false;
        region(&mut cx, &mut body, "footer", &s.footer)?;
        body.put("</section>\n")?;
    }
    body.put("</main>\n</body>\n</html>\n")?;
    let css = stylesheet(theme, &cx.roles, sections, &cx.used)?;
    let mut out = Out::new(cap);
    out.put(&head(&doc.meta, &css))?;
    out.put(body.as_str())?;
    Ok(out.into_string())
}

/// A header or footer: a plain region before or after the body blocks.
fn region(cx: &mut Cx<'_>, out: &mut Out, tag: &str, items: &[tool_folio_ir::Block]) -> Result<()> {
    if items.is_empty() {
        return Ok(());
    }
    out.put(&format!("<{tag} class=\"chrome\">\n"))?;
    blocks(cx, out, items)?;
    out.put(&format!("</{tag}>\n"))
}

/// Everything up to and including `</head>`. The only date is the one in the metadata.
fn head(m: &Meta, css: &str) -> String {
    let title = if m.title.trim().is_empty() {
        "Untitled"
    } else {
        m.title.as_str()
    };
    let mut s = format!(
        "<!doctype html>\n<html lang=\"{}\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{CSP}\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta name=\"generator\" content=\"tool-folio-html\">\n",
        esc(&m.lang)
    );
    if !m.author.is_empty() {
        add(
            &mut s,
            format_args!("<meta name=\"author\" content=\"{}\">\n", esc(&m.author)),
        );
    }
    add(&mut s, format_args!(
        "<meta name=\"dcterms.created\" content=\"{}\">\n<title>{}</title>\n<style>\n{css}</style>\n</head>\n",
        esc(&m.date),
        esc(title)
    ));
    s
}

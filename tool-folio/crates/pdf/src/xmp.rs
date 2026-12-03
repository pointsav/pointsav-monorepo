// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The XMP metadata packet of a PDF/A file (task F5.7).
//!
//! The packet is UTF-8, wrapped in `<?xpacket ...?>` processing instructions, and holds one
//! `rdf:Description` per schema: `dc`, `xmp`, `pdf`, `pdfaid` and, when PDF/UA is identified,
//! `pdfuaid` together with the fixed extension-schema declaration PDF/A requires for that
//! namespace. Every value comes from the same [`Info`] the information dictionary is written
//! from, so the two agree; text is XML-escaped and a character XML 1.0 cannot carry is refused.

use crate::nav::Info;
use crate::pdfa::PdfA;
use core::fmt::Write;
use tool_folio_core::{FolioError, Result};

/// The default creating application, as in the information dictionary.
pub(crate) const DEFAULT_CREATOR: &str = "tool-folio";
/// The producer, as in the information dictionary.
pub(crate) const PRODUCER: &str = "tool-folio-pdf";

/// Whether `c` is allowed in an XML 1.0 document.
fn xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}

/// `s` as XML character data or attribute text: `& < > " '` become entities.
///
/// # Errors
/// `Invalid` when `s` holds a character XML 1.0 cannot carry (a control character, U+FFFE, U+FFFF).
pub(crate) fn escape(s: &str) -> Result<String> {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if !xml_char(c) {
            return Err(FolioError::Invalid(
                "metadata holds a character XML cannot carry",
            ));
        }
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // A literal CR would be read back as LF; a character reference survives.
            '\r' => out.push_str("&#13;"),
            _ => out.push(c),
        }
    }
    Ok(out)
}

/// The keywords split on `,` and `;`, trimmed, empty items dropped.
fn keyword_items(k: &str) -> Vec<&str> {
    k.split([',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

fn alt(tag: &str, text: &str) -> Result<String> {
    Ok(format!(
        "<{tag}><rdf:Alt><rdf:li xml:lang=\"x-default\">{}</rdf:li></rdf:Alt></{tag}>",
        escape(text)?
    ))
}

fn list(tag: &str, kind: &str, items: &[&str]) -> Result<String> {
    let mut s = format!("<{tag}><rdf:{kind}>");
    for i in items {
        write!(s, "<rdf:li>{}</rdf:li>", escape(i)?).ok();
    }
    write!(s, "</rdf:{kind}></{tag}>").ok();
    Ok(s)
}

fn simple(tag: &str, text: &str) -> Result<String> {
    Ok(format!("<{tag}>{}</{tag}>", escape(text)?))
}

/// One `rdf:Description` with the namespace declarations `ns` and the property lines `props`.
fn description(ns: &str, props: &[String]) -> String {
    let mut s = format!("  <rdf:Description rdf:about=\"\" {ns}>\n");
    for p in props {
        writeln!(s, "   {p}").ok();
    }
    s.push_str("  </rdf:Description>\n");
    s
}

/// The extension-schema declaration for the `pdfuaid` namespace.
const UA_EXTENSION: &str = "\
\x20 <rdf:Description rdf:about=\"\" xmlns:pdfaExtension=\"http://www.aiim.org/pdfa/ns/extension/\" \
xmlns:pdfaSchema=\"http://www.aiim.org/pdfa/ns/schema#\" \
xmlns:pdfaProperty=\"http://www.aiim.org/pdfa/ns/property#\">
   <pdfaExtension:schemas>
    <rdf:Bag>
     <rdf:li rdf:parseType=\"Resource\">
      <pdfaSchema:schema>PDF/UA identification schema</pdfaSchema:schema>
      <pdfaSchema:namespaceURI>http://www.aiim.org/pdfua/ns/id/</pdfaSchema:namespaceURI>
      <pdfaSchema:prefix>pdfuaid</pdfaSchema:prefix>
      <pdfaSchema:property>
       <rdf:Seq>
        <rdf:li rdf:parseType=\"Resource\">
         <pdfaProperty:name>part</pdfaProperty:name>
         <pdfaProperty:valueType>Integer</pdfaProperty:valueType>
         <pdfaProperty:category>internal</pdfaProperty:category>
         <pdfaProperty:description>Indicates, which part of ISO 14289 standard is followed</pdfaProperty:description>
        </rdf:li>
       </rdf:Seq>
      </pdfaSchema:property>
     </rdf:li>
    </rdf:Bag>
   </pdfaExtension:schemas>
  </rdf:Description>
";

fn dc_props(info: &Info) -> Result<Vec<String>> {
    let mut p = Vec::new();
    if let Some(t) = &info.title {
        p.push(alt("dc:title", t)?);
    }
    if let Some(a) = &info.author {
        p.push(list("dc:creator", "Seq", &[a.as_str()])?);
    }
    if let Some(s) = &info.subject {
        p.push(alt("dc:description", s)?);
    }
    if let Some(k) = &info.keywords {
        let items = keyword_items(k);
        if !items.is_empty() {
            p.push(list("dc:subject", "Bag", &items)?);
        }
    }
    if let Some(l) = &info.lang {
        p.push(list("dc:language", "Bag", &[l.as_str()])?);
    }
    Ok(p)
}

fn xmp_props(info: &Info, date: Option<&str>) -> Result<Vec<String>> {
    let mut p = Vec::new();
    if let Some(d) = date {
        let ts = format!("{d}T00:00:00Z");
        p.push(simple("xmp:CreateDate", &ts)?);
        p.push(simple("xmp:ModifyDate", &ts)?);
    }
    p.push(simple(
        "xmp:CreatorTool",
        info.creator.as_deref().unwrap_or(DEFAULT_CREATOR),
    )?);
    Ok(p)
}

/// The XMP packet for `info` at PDF/A level `level`; `ua` adds the PDF/UA-1 identification and its
/// extension schema. `date` is the validated `YYYY-MM-DD` creation date, written as both the
/// create and the modify date (at 00:00:00 UTC, as the information dictionary writes it).
///
/// # Errors
/// `Invalid` for a character XML 1.0 cannot carry.
pub(crate) fn packet(info: &Info, level: PdfA, ua: bool, date: Option<&str>) -> Result<Vec<u8>> {
    let mut pdf_props = Vec::new();
    if let Some(k) = &info.keywords {
        pdf_props.push(simple("pdf:Keywords", k)?);
    }
    pdf_props.push(simple("pdf:Producer", PRODUCER)?);
    let part = format!("<pdfaid:part>{}</pdfaid:part>", level.part());
    let conformance = "<pdfaid:conformance>B</pdfaid:conformance>".to_string();
    let mut out = String::from("<?xpacket begin=\"\u{FEFF}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n");
    out.push_str("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n");
    out.push_str(" <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n");
    out.push_str(&description(
        "xmlns:dc=\"http://purl.org/dc/elements/1.1/\"",
        &dc_props(info)?,
    ));
    out.push_str(&description(
        "xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"",
        &xmp_props(info, date)?,
    ));
    out.push_str(&description(
        "xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\"",
        &pdf_props,
    ));
    out.push_str(&description(
        "xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\"",
        &[part, conformance],
    ));
    if ua {
        out.push_str(UA_EXTENSION);
        out.push_str(&description(
            "xmlns:pdfuaid=\"http://www.aiim.org/pdfua/ns/id/\"",
            &["<pdfuaid:part>1</pdfuaid:part>".to_string()],
        ));
    }
    out.push_str(" </rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>");
    Ok(out.into_bytes())
}

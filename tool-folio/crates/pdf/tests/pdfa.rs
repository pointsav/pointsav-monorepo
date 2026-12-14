// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! PDF/A-2b and PDF/A-3b output and PDF/UA identification (task F5.7).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::too_many_lines,
    clippy::panic,
    clippy::expect_used,
    clippy::many_single_char_names,
    clippy::single_match_else
)]

mod common;

use common::{Pdf, V};
use std::collections::BTreeSet;
use tool_folio_codec::{sha256_hex, zlib_decompress};
use tool_folio_core::FolioError;
use tool_folio_core::{Emu, Ink, Limits};
use tool_folio_font::Font;
use tool_folio_ir::{
    Block, Body, Document, Heading, Image, ImageFormat, Inline, Meta, PageSetup, Pagination, Para,
    Section,
};
use tool_folio_layout::{Face, Fonts, Theme};
use tool_folio_pdf::{render_pdf, Content, Info, PdfA, PdfDoc, RenderOptions};

const LIBERATION: &str = "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf";
const LIBERATION_BOLD: &str = "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf";

fn pts(n: i64) -> Emu {
    Emu::from_points(n).unwrap()
}

fn para(text: &str) -> Block {
    Block::Para(Para {
        role: String::new(),
        inlines: vec![Inline::Text(text.into())],
        pagination: Pagination::default(),
        align: None,
    })
}

fn meta() -> Meta {
    Meta {
        title: "Annual report".into(),
        author: "Synthetic Author".into(),
        date: "2026-03-04".into(),
        lang: "en".into(),
    }
}

/// A one-page document with a heading, a link, a paragraph and (optionally) an RGBA picture.
fn doc_with(meta: Meta, image: Option<Vec<u8>>) -> Document {
    let mut blocks = vec![
        Block::Heading(Heading {
            level: 1,
            inlines: vec![Inline::Text("Heading one".into())],
            pagination: Pagination::default(),
        }),
        para("Body text of the first paragraph."),
        Block::Para(Para {
            role: String::new(),
            inlines: vec![
                Inline::Text("See ".into()),
                Inline::Link {
                    target: "https://example.com/a".into(),
                    text: "the site".into(),
                },
                Inline::Text(" for more.".into()),
            ],
            pagination: Pagination::default(),
            align: None,
        }),
    ];
    if let Some(data) = image {
        blocks.push(Block::Image(Image {
            alt_text: "A synthetic picture".into(),
            decorative: false,
            format: ImageFormat::Png,
            data,
            width: None,
            height: None,
        }));
    }
    Document {
        meta,
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: pts(300),
                height: pts(400),
                margin: pts(30),
            },
            blocks,
        )]),
    }
}

fn doc() -> Document {
    doc_with(meta(), None)
}

fn rgba_png() -> Vec<u8> {
    let (w, h) = (16_usize, 16_usize);
    let mut raw = Vec::new();
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            raw.extend_from_slice(&[
                (x * 16) as u8,
                (y * 16) as u8,
                0x80,
                if x < 4 { 0 } else { 255 },
            ]);
        }
    }
    common::png(w as u32, h as u32, 6, 8, &raw, &[])
}

fn font(path: &str) -> Vec<u8> {
    match std::fs::read(path) {
        Ok(d) => d,
        Err(e) => panic!("{path}: {e}; install the font"),
    }
}

const CMYK_JPEG: &[u8] = include_bytes!("data/cmyk-adobe.jpg");
const RGB_JPEG: &[u8] = include_bytes!("data/rgb-baseline.jpg");
const GRAY_JPEG: &[u8] = include_bytes!("data/gray.jpg");

/// SHA-256 of the default-options output of [`doc`] with the standard-14 faces, taken before the
/// PDF/A work (task F5.7) changed the writer.
const BASELINE_STD14: &str = "08f140d77767e8603d76a3242dea1cc36698453b69806259752a83b8f93a9ed1";
/// SHA-256 of the generated sRGB profile.
const ICC_DIGEST: &str = "48b599277f673f2b936cd13236e4076ad1879d4e596bd080af06014336472931";

struct Ttf {
    reg: Vec<u8>,
    bold: Vec<u8>,
}

impl Ttf {
    fn load() -> Self {
        Self {
            reg: font(LIBERATION),
            bold: font(LIBERATION_BOLD),
        }
    }

    fn fonts(&self) -> Fonts<'_> {
        let limits = Limits::default();
        Fonts::new(
            Face::TrueType(Font::parse(&self.reg, &limits).unwrap()),
            Face::TrueType(Font::parse(&self.bold, &limits).unwrap()),
        )
    }
}

fn a2b() -> RenderOptions {
    RenderOptions {
        pdfa: Some(PdfA::A2b),
        ..RenderOptions::default()
    }
}

/// PDF/A with the opt-in PDF/UA checks and identification.
fn a2b_ua() -> RenderOptions {
    RenderOptions {
        pdfua: true,
        ..a2b()
    }
}

fn render(d: &Document, fonts: &Fonts<'_>, opts: &RenderOptions) -> Result<Vec<u8>, FolioError> {
    render_pdf(d, fonts, &Theme::standard(), opts)
}

/// A fully populated option set whose metadata needs escaping.
fn rich_opts() -> RenderOptions {
    RenderOptions {
        pdfa: Some(PdfA::A2b),
        pdfua: true,
        subject: Some("Subject with & ampersand".into()),
        keywords: Some("alpha, beta; gamma".into()),
        creator: Some("Tool <1> & Co".into()),
        creation_date: Some("2025-12-31".into()),
        ..RenderOptions::default()
    }
}

fn rich_meta() -> Meta {
    Meta {
        title: "A & B <c> \"q\" 'a' \u{e9}\u{65e5}\u{672c} \u{1f600} ]]>".into(),
        author: "Jane \"J\" O'Neil & <Sons>".into(),
        date: "2026-03-04".into(),
        lang: "en-CA".into(),
    }
}

// ---------------------------------------------------------------------------------------
// A small XML reader: well-formedness, namespaces declared, entities known.

#[derive(Debug, Default)]
struct El {
    name: String,
    attrs: Vec<(String, String)>,
    kids: Vec<El>,
    text: String,
}

impl El {
    fn find<'a>(&'a self, name: &str, out: &mut Vec<&'a El>) {
        if self.name == name {
            out.push(self);
        }
        for k in &self.kids {
            k.find(name, out);
        }
    }

    fn all(&self, name: &str) -> Vec<&El> {
        let mut v = Vec::new();
        self.find(name, &mut v);
        v
    }

    fn one(&self, name: &str) -> &El {
        let v = self.all(name);
        assert_eq!(v.len(), 1, "exactly one <{name}>: {}", v.len());
        v[0]
    }

    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

/// XML 1.0 end-of-line handling: CRLF and a lone CR become LF before anything else is read
/// (a character reference `&#13;` is not touched, it is resolved afterwards).
fn normalise_newlines(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

fn decode_entities(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 1..];
        let end = tail.find(';').expect("unterminated entity");
        let ent = &tail[..end];
        match ent {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            e if e.starts_with("#x") => {
                out.push(char::from_u32(u32::from_str_radix(&e[2..], 16).unwrap()).unwrap());
            }
            e if e.starts_with('#') => {
                out.push(char::from_u32(e[1..].parse().unwrap()).unwrap());
            }
            e => panic!("unknown entity &{e};"),
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

fn xml_char_ok(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}

/// Parse `s` (processing instructions before and after the root element are skipped); panics on
/// anything that is not well-formed XML with declared namespace prefixes.
fn parse_xml(s: &str) -> El {
    assert!(s.chars().all(xml_char_ok), "character outside XML 1.0 Char");
    let b = s.as_bytes();
    let mut i = 0;
    let mut stack: Vec<(El, Vec<String>)> = Vec::new();
    let mut root: Option<El> = None;
    let name_at = |i: &mut usize| {
        let st = *i;
        while *i < b.len() && !b" \t\r\n/>=<?".contains(&b[*i]) {
            *i += 1;
        }
        assert!(*i > st, "empty name at {st}");
        s[st..*i].to_string()
    };
    while i < b.len() {
        if b[i] != b'<' {
            let st = i;
            while i < b.len() && b[i] != b'<' {
                i += 1;
            }
            let t = &s[st..i];
            if let Some((top, _)) = stack.last_mut() {
                top.text.push_str(&decode_entities(&normalise_newlines(t)));
            } else {
                assert!(t.trim().is_empty(), "text outside the root: {t:?}");
            }
            continue;
        }
        if s[i..].starts_with("<?") {
            let end = s[i..].find("?>").expect("unterminated PI") + i;
            i = end + 2;
            continue;
        }
        if s[i..].starts_with("</") {
            i += 2;
            let n = name_at(&mut i);
            while b[i].is_ascii_whitespace() {
                i += 1;
            }
            assert_eq!(b[i], b'>');
            i += 1;
            let (el, _) = stack.pop().expect("end tag without start");
            assert_eq!(el.name, n, "mismatched end tag");
            match stack.last_mut() {
                Some((p, _)) => p.kids.push(el),
                None => {
                    assert!(root.is_none(), "two roots");
                    root = Some(el);
                }
            }
            continue;
        }
        i += 1;
        let n = name_at(&mut i);
        let mut el = El {
            name: n,
            ..El::default()
        };
        let mut declared: Vec<String> = stack.last().map(|(_, d)| d.clone()).unwrap_or_default();
        loop {
            while b[i].is_ascii_whitespace() {
                i += 1;
            }
            if b[i] == b'>' || b[i] == b'/' {
                break;
            }
            let k = name_at(&mut i);
            assert_eq!(b[i], b'=', "attribute needs =");
            i += 1;
            let q = b[i];
            assert!(q == b'"' || q == b'\'');
            let st = i + 1;
            let end = s[st..].find(q as char).unwrap() + st;
            let raw = &s[st..end];
            assert!(!raw.contains('<'), "< in attribute value");
            i = end + 1;
            assert!(el.attrs.iter().all(|(a, _)| *a != k), "duplicate attribute");
            if let Some(p) = k.strip_prefix("xmlns:") {
                declared.push(p.to_string());
            }
            let raw = normalise_newlines(raw).replace(['\t', '\n'], " ");
            el.attrs.push((k, decode_entities(&raw)));
        }
        let prefixes = std::iter::once(&el.name).chain(el.attrs.iter().map(|(k, _)| k));
        for q in prefixes {
            if let Some((p, _)) = q.split_once(':') {
                assert!(
                    p == "xml" || p == "xmlns" || declared.iter().any(|d| d == p),
                    "undeclared prefix {p} in {q}"
                );
            }
        }
        let empty = b[i] == b'/';
        if empty {
            i += 1;
        }
        assert_eq!(b[i], b'>');
        i += 1;
        if empty {
            match stack.last_mut() {
                Some((p, _)) => p.kids.push(el),
                None => root = Some(el),
            }
        } else {
            stack.push((el, declared));
        }
    }
    assert!(stack.is_empty(), "unclosed element");
    root.expect("no root")
}

// ---------------------------------------------------------------------------------------
// Reading a written file

fn catalog_ref(pdf: &Pdf, key: &str) -> usize {
    pdf.catalog().get(key).unwrap().rf()
}

fn is_stream(pdf: &Pdf, id: usize) -> bool {
    pdf.body(id).windows(8).any(|w| w == b"\nstream\n")
}

fn text_of(v: &V) -> String {
    let V::Str(b) = v else {
        panic!("not a string: {v:?}")
    };
    if b.starts_with(&[0xFE, 0xFF]) {
        let u: Vec<u16> = b[2..]
            .chunks(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16(&u).unwrap()
    } else {
        String::from_utf8(b.clone()).unwrap()
    }
}

fn info_dict(pdf: &Pdf) -> std::collections::BTreeMap<String, V> {
    let t =
        String::from_utf8_lossy(&pdf.bytes[common::rfind(&pdf.bytes, b"trailer\n")..]).to_string();
    let at = t.find("/Info ").unwrap() + 6;
    let id: usize = t[at..].split_whitespace().next().unwrap().parse().unwrap();
    pdf.obj(id).dict().clone()
}

fn xmp_text(pdf: &Pdf) -> String {
    String::from_utf8(pdf.stream(catalog_ref(pdf, "Metadata")).to_vec()).unwrap()
}

fn xmp(pdf: &Pdf) -> El {
    parse_xml(&xmp_text(pdf))
}

/// The one `rdf:li` text under property `prop`.
fn li(root: &El, prop: &str) -> String {
    let lis = root.one(prop).all("rdf:li");
    assert_eq!(lis.len(), 1, "{prop}");
    lis[0].text.clone()
}

fn simple(root: &El, prop: &str) -> String {
    root.one(prop).text.clone()
}

fn inflate(pdf: &Pdf, id: usize) -> Vec<u8> {
    if pdf.obj(id).get("Filter") == Some(&V::Name("FlateDecode".into())) {
        zlib_decompress(pdf.stream(id), 1 << 24).unwrap()
    } else {
        pdf.stream(id).to_vec()
    }
}

fn icc_of(pdf: &Pdf) -> Vec<u8> {
    let cat = pdf.catalog();
    let intents = cat.get("OutputIntents").unwrap().arr();
    assert_eq!(intents.len(), 1);
    let oi = intents[0].dict();
    inflate(pdf, oi["DestOutputProfile"].rf())
}

/// A one-page, tagged low-level document (no text, so no font is needed).
fn tagged_low_level(info: Info) -> PdfDoc {
    let mut d = PdfDoc::new(Limits::default());
    d.set_info(info).unwrap();
    let mut c = Content::new();
    c.begin_tagged("P").unwrap();
    c.end_marked().unwrap();
    d.add_page(pts(100), pts(100), &c, vec![]).unwrap();
    d.set_structure(tool_folio_pdf::StructElem {
        tag: "Document".into(),
        attrs: vec![],
        kids: vec![tool_folio_pdf::StructKid::Content { page: 0, mcid: 0 }],
        alt: None,
    })
    .unwrap();
    d
}

fn tt_render(d: &Document, opts: &RenderOptions) -> Vec<u8> {
    let ttf = Ttf::load();
    render(d, &ttf.fonts(), opts).unwrap()
}

// ---------------------------------------------------------------------------------------
// REQ-085: file structure

fn assert_structure(pdf: &Pdf) {
    // Header: %PDF-1.7, then a comment of four bytes above 127.
    assert!(pdf.bytes.starts_with(b"%PDF-1.7\n%"));
    assert!(pdf.bytes[10..14].iter().all(|b| *b > 127));
    assert_eq!(pdf.bytes[14], b'\n');
    // The cross-reference table is exact: every offset names its object, entries are 20 bytes.
    let sx = common::rfind(&pdf.bytes, b"startxref\n");
    let xref_at: usize = String::from_utf8_lossy(&pdf.bytes[sx + 10..])
        .lines()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(pdf.bytes[xref_at..].starts_with(b"xref\n0 "));
    let n = pdf.objs.len();
    let table = &pdf.bytes[xref_at..common::rfind(&pdf.bytes, b"trailer\n")];
    let rows = table
        .split(|b| *b == b'\n')
        .skip(2)
        .filter(|l| !l.is_empty());
    let mut count = 0;
    for (k, row) in rows.enumerate() {
        assert_eq!(row.len() + 1, 20, "xref entry {k}");
        if k == 0 {
            assert_eq!(row, b"0000000000 65535 f ");
            continue;
        }
        let off: usize = String::from_utf8_lossy(&row[..10]).parse().unwrap();
        assert!(pdf.bytes[off..].starts_with(format!("{k} 0 obj\n").as_bytes()));
        assert_eq!(&row[10..], b" 00000 n ");
        count += 1;
    }
    assert_eq!(count + 1, n);
    // Trailer: /ID twice, no /Encrypt, no /Prev.
    let trailer =
        String::from_utf8_lossy(&pdf.bytes[common::rfind(&pdf.bytes, b"trailer\n")..]).to_string();
    assert!(
        trailer.contains("/ID [<") && !trailer.contains("/Encrypt") && !trailer.contains("/Prev")
    );
    // Streams: /Length is exact, no /F, /FFilter or /FDecodeParms, only Flate and DCT filters;
    // `endstream` follows an end-of-line.
    for id in 1..n {
        let dict_end = pdf.body(id).windows(8).position(|w| w == b"\nstream\n");
        let dict_bytes = &pdf.body(id)[..dict_end.unwrap_or(pdf.body(id).len())];
        let dict = String::from_utf8_lossy(dict_bytes).to_string();
        for bad in [
            "/Encrypt",
            "/JavaScript",
            "/JS ",
            "LZWDecode",
            "/Launch",
            "/EmbeddedFile",
            "/OpenAction",
            "/AA ",
            "/XFA",
            "/FFilter",
            "/FDecodeParms",
            "/Crypt",
            "/URI (file",
        ] {
            assert!(!dict.contains(bad), "object {id} holds {bad}");
        }
        if is_stream(pdf, id) {
            let d = pdf.obj(id);
            assert!(d.get("F").is_none(), "stream {id} has /F");
            assert_eq!(
                d.get("Length").unwrap().int() as usize,
                pdf.stream(id).len()
            );
            assert!(pdf.body(id).ends_with(b"\nendstream"));
            match d.get("Filter") {
                None => {}
                Some(V::Name(f)) => assert!(f == "FlateDecode" || f == "DCTDecode", "{f}"),
                other => panic!("filter {other:?}"),
            }
        }
    }
}

// REQ: FOLIO-REQ-085
#[test]
fn catalog_carries_metadata_output_intent_and_the_file_is_structurally_exact() {
    let ttf = Ttf::load();
    for tagged in [true, false] {
        for level in [PdfA::A2b, PdfA::A3b] {
            let opts = RenderOptions {
                pdfa: Some(level),
                tagged,
                ..RenderOptions::default()
            };
            let pdf = Pdf::parse(render(&doc(), &ttf.fonts(), &opts).unwrap());
            assert_structure(&pdf);
            let cat = pdf.catalog();
            assert!(cat.get("Metadata").is_some() && cat.get("OutputIntents").is_some());
            assert_eq!(cat.get("Lang").map(text_of).as_deref(), Some("en"));
            for k in [
                "Names",
                "OpenAction",
                "AA",
                "AcroForm",
                "OCProperties",
                "Encrypt",
            ] {
                assert!(cat.get(k).is_none(), "{k}");
            }
            // The metadata stream: uncompressed XML, no filter.
            let md = pdf.obj(catalog_ref(&pdf, "Metadata"));
            assert_eq!(md.get("Type"), Some(&V::Name("Metadata".into())));
            assert_eq!(md.get("Subtype"), Some(&V::Name("XML".into())));
            assert!(md.get("Filter").is_none());
            // The output intent.
            let oi = cat.get("OutputIntents").unwrap().arr()[0].dict().clone();
            assert_eq!(oi["Type"], V::Name("OutputIntent".into()));
            assert_eq!(oi["S"], V::Name("GTS_PDFA1".into()));
            assert_eq!(
                text_of(&oi["OutputConditionIdentifier"]),
                "sRGB (tool-folio generated)"
            );
            assert_eq!(text_of(&oi["Info"]), "sRGB (tool-folio generated)");
            assert!(
                !oi.contains_key("RegistryName"),
                "the profile is not a registered one"
            );
            let profile = pdf.obj(oi["DestOutputProfile"].rf());
            assert_eq!(profile.get("N"), Some(&V::Int(3)));
            assert_eq!(profile.get("Alternate"), Some(&V::Name("DeviceRGB".into())));
            // Links carry the print flag, tagged or not.
            let page = pdf.obj(pdf.pages()[0]);
            let annots = page.get("Annots").unwrap().arr();
            assert_eq!(annots.len(), 1);
            let a = pdf.obj(annots[0].rf());
            assert_eq!(a.get("F"), Some(&V::Int(4)));
            assert_eq!(a.get("Subtype"), Some(&V::Name("Link".into())));
            assert_eq!(a.get("StructParent").is_some(), tagged);
        }
    }
    // Without PDF/A none of it is written, and an untagged link has no flags (unchanged).
    let plain = Pdf::parse(tt_render(
        &doc(),
        &RenderOptions {
            tagged: false,
            ..RenderOptions::default()
        },
    ));
    let cat = plain.catalog();
    assert!(cat.get("Metadata").is_none() && cat.get("OutputIntents").is_none());
    assert!(!String::from_utf8_lossy(&plain.bytes).contains("/ModDate"));
    let page = plain.obj(plain.pages()[0]);
    let a = plain.obj(page.get("Annots").unwrap().arr()[0].rf());
    assert!(a.get("F").is_none());
}

// REQ: FOLIO-REQ-085
#[test]
fn information_dictionary_has_only_keys_with_an_xmp_counterpart() {
    let ttf = Ttf::load();
    let mut o = rich_opts();
    let pdf = Pdf::parse(render(&doc_with(rich_meta(), None), &ttf.fonts(), &o).unwrap());
    let info = info_dict(&pdf);
    let keys: BTreeSet<&str> = info.keys().map(String::as_str).collect();
    let allowed: BTreeSet<&str> = [
        "Title",
        "Author",
        "Subject",
        "Keywords",
        "Creator",
        "Producer",
        "CreationDate",
        "ModDate",
    ]
    .into();
    assert_eq!(keys, allowed, "all eight keys present and nothing else");
    assert_eq!(text_of(&info["Title"]), rich_meta().title);
    assert_eq!(text_of(&info["CreationDate"]), "D:20251231000000Z");
    assert_eq!(text_of(&info["ModDate"]), "D:20251231000000Z");
    // The creation date falls back to the document date; the option wins when both are given.
    o.creation_date = None;
    let pdf = Pdf::parse(render(&doc_with(rich_meta(), None), &ttf.fonts(), &o).unwrap());
    assert_eq!(text_of(&info_dict(&pdf)["ModDate"]), "D:20260304000000Z");
    assert_eq!(simple(&xmp(&pdf), "xmp:ModifyDate"), "2026-03-04T00:00:00Z");
    // With no date at all (the low-level writer) neither dictionary nor packet carries one.
    let mut d = tagged_low_level(Info {
        title: Some("T".into()),
        lang: Some("en".into()),
        ..Info::default()
    });
    d.set_pdfa(Some(PdfA::A2b), true);
    let pdf = Pdf::parse(d.build().unwrap());
    assert_structure(&pdf);
    let info = info_dict(&pdf);
    assert!(!info.contains_key("CreationDate") && !info.contains_key("ModDate"));
    let x = xmp(&pdf);
    assert!(x.all("xmp:CreateDate").is_empty() && x.all("xmp:ModifyDate").is_empty());
}

// ---------------------------------------------------------------------------------------
// REQ-086: ICC profile

fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(b[at..at + 4].try_into().unwrap())
}

fn s15(b: &[u8], at: usize) -> i64 {
    i64::from(be32(b, at).cast_signed())
}

/// sRGB electro-optical transfer function, in floating point (independent of the writer).
fn srgb_eotf(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

// REQ: FOLIO-REQ-086
#[test]
fn icc_profile_header_tag_table_and_curve_are_valid() {
    let pdf = Pdf::parse(tt_render(&doc(), &a2b()));
    let p = icc_of(&pdf);
    assert_eq!(sha256_hex(&p), ICC_DIGEST, "profile bytes changed");
    // The stream's decoded length is the profile size field; the stream is deflated.
    let oi = pdf.catalog().get("OutputIntents").unwrap().arr()[0]
        .dict()
        .clone();
    let profile = pdf.obj(oi["DestOutputProfile"].rf());
    assert_eq!(profile.get("Filter"), Some(&V::Name("FlateDecode".into())));
    assert!(pdf.stream(oi["DestOutputProfile"].rf()).len() < p.len());
    assert_eq!(be32(&p, 0) as usize, p.len());
    assert_eq!(p.len() % 4, 0);
    assert_eq!(&p[8..12], &[2, 0x10, 0, 0], "version 2.1.0");
    assert_eq!(&p[12..16], b"mntr");
    assert_eq!(&p[16..20], b"RGB ");
    assert_eq!(&p[20..24], b"XYZ ");
    assert_eq!(&p[36..40], b"acsp");
    assert_eq!(be32(&p, 64), 0, "perceptual");
    assert_eq!(
        [s15(&p, 68), s15(&p, 72), s15(&p, 76)],
        [63_190, 65_536, 54_061],
        "illuminant is D50"
    );
    assert!(
        p[40..64].iter().all(|b| *b == 0),
        "no platform, flags, maker, model, attributes"
    );
    assert!(
        p[80..128].iter().all(|b| *b == 0),
        "creator, ID and reserved are zero"
    );
    // Date fields are a valid fixed date.
    let d: Vec<u16> = (0..6)
        .map(|k| u16::from_be_bytes([p[24 + 2 * k], p[25 + 2 * k]]))
        .collect();
    assert_eq!(d, [2026, 1, 1, 0, 0, 0]);
    // Tag table.
    let n = be32(&p, 128) as usize;
    assert_eq!(n, 9);
    let first_data = 128 + 4 + 12 * n;
    let mut sigs = BTreeSet::new();
    let mut end_of_data = 0;
    let mut curve_offsets = BTreeSet::new();
    for k in 0..n {
        let e = 132 + 12 * k;
        let sig = String::from_utf8(p[e..e + 4].to_vec()).unwrap();
        let (off, size) = (be32(&p, e + 4) as usize, be32(&p, e + 8) as usize);
        assert!(sigs.insert(sig.clone()), "duplicate tag {sig}");
        assert_eq!(off % 4, 0, "{sig} aligned");
        assert!(
            off >= first_data && off + size <= p.len(),
            "{sig} inside the profile"
        );
        end_of_data = end_of_data.max(off + size);
        let ty = &p[off..off + 4];
        assert_eq!(&p[off + 4..off + 8], &[0; 4], "{sig} reserved");
        match sig.as_str() {
            "desc" => {
                assert_eq!(ty, b"desc");
                let c = be32(&p, off + 8) as usize;
                assert_eq!(&p[off + 12..off + 12 + c], b"sRGB (tool-folio generated)\0");
                assert_eq!(size, 12 + c + 4 + 4 + 2 + 1 + 67);
            }
            "cprt" => {
                assert_eq!(ty, b"text");
                assert_eq!(p[off + size - 1], 0);
                assert!(p[off + 8..off + size - 1]
                    .iter()
                    .all(|b| (0x20..0x7F).contains(b)));
            }
            "wtpt" | "rXYZ" | "gXYZ" | "bXYZ" => {
                assert_eq!(ty, b"XYZ ");
                assert_eq!(size, 20);
            }
            "rTRC" | "gTRC" | "bTRC" => {
                assert_eq!(ty, b"curv");
                assert_eq!(be32(&p, off + 8), 1024);
                assert_eq!(size, 12 + 2 * 1024);
                curve_offsets.insert(off);
            }
            other => panic!("unexpected tag {other}"),
        }
    }
    assert_eq!(
        sigs.into_iter().collect::<Vec<_>>(),
        ["bTRC", "bXYZ", "cprt", "desc", "gTRC", "gXYZ", "rTRC", "rXYZ", "wtpt"]
    );
    assert_eq!(curve_offsets.len(), 1, "one shared curve");
    assert_eq!(
        end_of_data.div_ceil(4) * 4,
        p.len(),
        "no data after the last tag but padding"
    );
    // Colorants and white point against the values asked for (s15Fixed16 rounded half up).
    let xyz = |sig: &[u8; 4]| -> [i64; 3] {
        let e = (0..n)
            .map(|k| 132 + 12 * k)
            .find(|e| &p[*e..*e + 4] == sig)
            .unwrap();
        let off = be32(&p, e + 4) as usize;
        [s15(&p, off + 8), s15(&p, off + 12), s15(&p, off + 16)]
    };
    let want = |v: [f64; 3]| v.map(|x| (x * 65_536.0 + 0.5).floor() as i64);
    assert_eq!(xyz(b"rXYZ"), want([0.43607, 0.22249, 0.01392]));
    assert_eq!(xyz(b"gXYZ"), want([0.38515, 0.71687, 0.09708]));
    assert_eq!(xyz(b"bXYZ"), want([0.14307, 0.06061, 0.71410]));
    assert_eq!(xyz(b"wtpt"), [63_190, 65_536, 54_061]);
    // The primaries add up to the white point within 1e-3 (the sRGB matrix rows).
    for k in 0..3 {
        let sum = xyz(b"rXYZ")[k] + xyz(b"gXYZ")[k] + xyz(b"bXYZ")[k];
        assert!((sum - xyz(b"wtpt")[k]).abs() <= 66, "row {k}: {sum}");
    }
    // The curve against a floating-point evaluation of the sRGB transfer function.
    let off = *curve_offsets.iter().next().unwrap();
    let mut prev = 0_u32;
    for i in 0..1024_u32 {
        let at = off + 12 + 2 * i as usize;
        let v = u32::from(u16::from_be_bytes([p[at], p[at + 1]]));
        let want = (srgb_eotf(f64::from(i) / 1023.0) * 65_535.0).round() as i64;
        assert!(
            (i64::from(v) - want).abs() <= 1,
            "sample {i}: {v} vs {want}"
        );
        assert!(v >= prev, "monotonic at {i}");
        prev = v;
    }
    assert_eq!(prev, 65_535);
}

// ---------------------------------------------------------------------------------------
// REQ-087: XMP

// REQ: FOLIO-REQ-087
#[test]
fn xmp_is_well_formed_and_agrees_with_the_information_dictionary() {
    let ttf = Ttf::load();
    let pdf = Pdf::parse(render(&doc_with(rich_meta(), None), &ttf.fonts(), &rich_opts()).unwrap());
    let text = xmp_text(&pdf);
    assert!(text.starts_with("<?xpacket begin=\"\u{FEFF}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>"));
    assert!(text
        .starts_with("<?xpacket begin=\"\u{FEFF}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n<x:xmpmeta"));
    assert!(pdf.stream(catalog_ref(&pdf, "Metadata")).starts_with(&[
        b'<', b'?', b'x', b'p', b'a', b'c', b'k', b'e', b't', b' ', b'b', b'e', b'g', b'i', b'n',
        b'=', b'"', 0xEF, 0xBB, 0xBF, b'"'
    ]));
    assert!(text.ends_with("<?xpacket end=\"w\"?>"));
    let root = parse_xml(&text);
    assert_eq!(root.name, "x:xmpmeta");
    assert_eq!(root.attr("xmlns:x"), Some("adobe:ns:meta/"));
    let rdf = root.one("rdf:RDF");
    assert_eq!(
        rdf.attr("xmlns:rdf"),
        Some("http://www.w3.org/1999/02/22-rdf-syntax-ns#")
    );
    for d in rdf.all("rdf:Description") {
        assert_eq!(d.attr("rdf:about"), Some(""));
    }
    let info = info_dict(&pdf);
    // dc
    assert_eq!(li(&root, "dc:title"), text_of(&info["Title"]));
    assert_eq!(li(&root, "dc:title"), rich_meta().title);
    assert_eq!(
        root.one("dc:title").one("rdf:li").attr("xml:lang"),
        Some("x-default")
    );
    assert!(!root.one("dc:title").all("rdf:Alt").is_empty());
    assert_eq!(li(&root, "dc:creator"), text_of(&info["Author"]));
    assert!(!root.one("dc:creator").all("rdf:Seq").is_empty());
    assert_eq!(li(&root, "dc:description"), text_of(&info["Subject"]));
    assert_eq!(li(&root, "dc:language"), "en-CA");
    let subjects: Vec<String> = root
        .one("dc:subject")
        .all("rdf:li")
        .iter()
        .map(|e| e.text.clone())
        .collect();
    assert_eq!(subjects, ["alpha", "beta", "gamma"]);
    // xmp and pdf
    assert_eq!(simple(&root, "xmp:CreatorTool"), text_of(&info["Creator"]));
    assert_eq!(simple(&root, "xmp:CreatorTool"), "Tool <1> & Co");
    assert_eq!(simple(&root, "pdf:Keywords"), text_of(&info["Keywords"]));
    assert_eq!(simple(&root, "pdf:Producer"), text_of(&info["Producer"]));
    // dates: ISO 8601 in the packet, PDF date in the dictionary, same instant
    let create = simple(&root, "xmp:CreateDate");
    assert_eq!(create, "2025-12-31T00:00:00Z");
    assert_eq!(simple(&root, "xmp:ModifyDate"), create);
    let pdfdate = text_of(&info["CreationDate"]);
    assert_eq!(
        pdfdate,
        format!(
            "D:{}{}{}000000Z",
            &create[0..4],
            &create[5..7],
            &create[8..10]
        )
    );
    assert_eq!(text_of(&info["ModDate"]), pdfdate);
    // pdfaid
    assert_eq!(simple(&root, "pdfaid:part"), "2");
    assert_eq!(simple(&root, "pdfaid:conformance"), "B");
    // Namespace URIs
    let ns = |d: &str| -> Vec<(String, String)> {
        rdf.all("rdf:Description")
            .iter()
            .flat_map(|e| e.attrs.iter())
            .filter(|(k, _)| k.starts_with("xmlns:"))
            .filter(|(k, _)| k == d)
            .cloned()
            .collect()
    };
    assert_eq!(ns("xmlns:dc")[0].1, "http://purl.org/dc/elements/1.1/");
    assert_eq!(ns("xmlns:xmp")[0].1, "http://ns.adobe.com/xap/1.0/");
    assert_eq!(ns("xmlns:pdf")[0].1, "http://ns.adobe.com/pdf/1.3/");
    assert_eq!(ns("xmlns:pdfaid")[0].1, "http://www.aiim.org/pdfa/ns/id/");
    assert_eq!(ns("xmlns:pdfuaid")[0].1, "http://www.aiim.org/pdfua/ns/id/");
    // Raw escapes are present in the text (not only decoded values).
    assert!(text.contains("Tool &lt;1&gt; &amp; Co"));
    assert!(text.contains("A &amp; B &lt;c&gt; &quot;q&quot; &apos;a&apos;"));
    assert!(text.contains("]]&gt;"));
    assert!(
        text.contains("\u{e9}\u{65e5}\u{672c} \u{1f600}"),
        "non-ASCII is written as UTF-8"
    );
}

// REQ: FOLIO-REQ-087
#[test]
fn a3b_differs_from_a2b_only_in_the_part_number() {
    let ttf = Ttf::load();
    let make = |level| {
        let o = RenderOptions {
            pdfa: Some(level),
            ..RenderOptions::default()
        };
        Pdf::parse(render(&doc(), &ttf.fonts(), &o).unwrap())
    };
    let (two, three) = (make(PdfA::A2b), make(PdfA::A3b));
    assert_eq!(simple(&xmp(&three), "pdfaid:part"), "3");
    assert_eq!(simple(&xmp(&three), "pdfaid:conformance"), "B");
    assert_eq!(
        xmp_text(&two).replace("<pdfaid:part>2<", "<pdfaid:part>3<"),
        xmp_text(&three)
    );
    assert_eq!(two.objs.len(), three.objs.len());
    let md = catalog_ref(&two, "Metadata");
    for id in 1..two.objs.len() {
        // Streams differ by the packet; the catalog etc. are the same text.
        if id != md && !is_stream(&two, id) {
            assert_eq!(two.body(id), three.body(id), "object {id}");
        }
    }
}

// REQ: FOLIO-REQ-087
#[test]
fn characters_xml_cannot_carry_are_refused_and_the_rest_survive() {
    let ttf = Ttf::load();
    for bad in ["a\u{1}b", "a\u{0}b", "a\u{FFFE}b", "a\u{1f}b"] {
        let m = Meta {
            title: bad.into(),
            ..meta()
        };
        let r = render(&doc_with(m, None), &ttf.fonts(), &a2b());
        assert!(
            matches!(&r, Err(FolioError::Invalid(s)) if s.contains("XML")),
            "{bad:?}: {r:?}"
        );
        // Without PDF/A the same metadata renders as before.
        assert!(render(
            &doc_with(
                Meta {
                    title: bad.into(),
                    ..meta()
                },
                None
            ),
            &ttf.fonts(),
            &RenderOptions::default()
        )
        .is_ok());
    }
    // Tab, newline, carriage return and CRLF are XML characters. The packet escapes CR as a
    // character reference, so a conforming reader sees exactly the Info text.
    for title in ["a\tb\nc\rd", "x\r\ny", "\r", "p\r\r\nq\n\rr"] {
        let m = Meta {
            title: title.into(),
            ..meta()
        };
        let pdf = Pdf::parse(render(&doc_with(m, None), &ttf.fonts(), &a2b()).unwrap());
        let got = li(&xmp(&pdf), "dc:title");
        assert_eq!(got, title);
        assert_eq!(got, text_of(&info_dict(&pdf)["Title"]));
        let text = xmp_text(&pdf);
        assert!(!text.contains('\r'), "no raw CR in the packet");
        assert_eq!(text.matches("&#13;").count(), title.matches('\r').count());
    }
}

// REQ: FOLIO-REQ-087
#[test]
fn optional_properties_are_left_out_when_not_given() {
    let ttf = Ttf::load();
    let m = Meta {
        title: "T".into(),
        author: String::new(),
        date: "2026-01-01".into(),
        lang: "en".into(),
    };
    let pdf = Pdf::parse(render(&doc_with(m, None), &ttf.fonts(), &a2b()).unwrap());
    let root = xmp(&pdf);
    for absent in ["dc:creator", "dc:description", "dc:subject", "pdf:Keywords"] {
        assert!(root.all(absent).is_empty(), "{absent}");
    }
    assert_eq!(simple(&root, "xmp:CreatorTool"), "tool-folio");
    assert_eq!(simple(&root, "pdf:Producer"), "tool-folio-pdf");
    let info = info_dict(&pdf);
    assert!(!info.contains_key("Author") && !info.contains_key("Subject"));
}

// ---------------------------------------------------------------------------------------
// REQ-088: PDF/UA identification

// REQ: FOLIO-REQ-088
#[test]
fn pdfua_is_identified_with_the_extension_schema_and_only_when_tagged() {
    let ttf = Ttf::load();
    let on = Pdf::parse(render(&doc(), &ttf.fonts(), &a2b_ua()).unwrap());
    let root = xmp(&on);
    assert_eq!(simple(&root, "pdfuaid:part"), "1");
    let schema = root.one("pdfaExtension:schemas");
    assert_eq!(schema.one("pdfaSchema:prefix").text, "pdfuaid");
    assert_eq!(
        schema.one("pdfaSchema:namespaceURI").text,
        "http://www.aiim.org/pdfua/ns/id/"
    );
    let prop = schema.one("pdfaProperty:name");
    assert_eq!(prop.text, "part");
    assert_eq!(schema.one("pdfaProperty:valueType").text, "Integer");
    assert_eq!(schema.one("pdfaProperty:category").text, "internal");
    let cat = on.catalog();
    assert_eq!(
        cat.get("MarkInfo").unwrap().get("Marked"),
        Some(&V::Word("true".into()))
    );
    assert!(cat.get("StructTreeRoot").is_some());
    assert_eq!(
        cat.get("ViewerPreferences").unwrap().get("DisplayDocTitle"),
        Some(&V::Word("true".into()))
    );
    // pdfua off, or untagged: no identification and no extension schema.
    for opts in [
        RenderOptions {
            pdfua: false,
            ..a2b_ua()
        },
        RenderOptions {
            tagged: false,
            ..a2b_ua()
        },
    ] {
        let pdf = Pdf::parse(render(&doc(), &ttf.fonts(), &opts).unwrap());
        let text = xmp_text(&pdf);
        assert!(!text.contains("pdfuaid") && !text.contains("pdfaExtension"));
        parse_xml(&text);
        assert_eq!(simple(&xmp(&pdf), "pdfaid:part"), "2");
    }
    // pdfua is opt-in: PDF/A alone writes no identification and demands no title.
    let plain = Pdf::parse(render(&doc(), &ttf.fonts(), &a2b()).unwrap());
    assert!(!xmp_text(&plain).contains("pdfuaid"));
    // pdfua without pdfa writes no metadata (there is no XMP packet) and changes no bytes here.
    let off = Pdf::parse(tt_render(&doc(), &RenderOptions::default()));
    assert!(off.catalog().get("Metadata").is_none());
    let ua_only = RenderOptions {
        pdfua: true,
        ..RenderOptions::default()
    };
    assert!(tt_render(&doc(), &ua_only) == tt_render(&doc(), &RenderOptions::default()));
    assert!(!RenderOptions::default().pdfua && RenderOptions::default().pdfa.is_none());
}

// REQ: FOLIO-REQ-088
#[test]
fn pdfua_needs_a_title_and_a_language() {
    let ttf = Ttf::load();
    let no_title = Meta {
        title: String::new(),
        ..meta()
    };
    let r = render(&doc_with(no_title.clone(), None), &ttf.fonts(), &a2b_ua());
    assert!(
        matches!(r, Err(FolioError::Invalid("PDF/UA needs a document title"))),
        "{r:?}"
    );
    // The escape hatches: pdfua off, or untagged.
    for opts in [
        RenderOptions {
            pdfua: false,
            ..a2b_ua()
        },
        RenderOptions {
            tagged: false,
            ..a2b_ua()
        },
    ] {
        let pdf =
            Pdf::parse(render(&doc_with(no_title.clone(), None), &ttf.fonts(), &opts).unwrap());
        assert!(xmp(&pdf).all("dc:title").is_empty());
    }
    // Without PDF/A the old behaviour stands: no title, no complaint.
    assert!(render(
        &doc_with(no_title, None),
        &ttf.fonts(),
        &RenderOptions::default()
    )
    .is_ok());
    // The low-level writer (the layout never produces a document without a language).
    let complete = Info {
        title: Some("T".into()),
        lang: Some("en".into()),
        ..Info::default()
    };
    for (info, want) in [
        (
            Info {
                title: None,
                ..complete.clone()
            },
            "PDF/UA needs a document title",
        ),
        (
            Info {
                title: Some(String::new()),
                ..complete.clone()
            },
            "PDF/UA needs a document title",
        ),
        (
            Info {
                lang: None,
                ..complete.clone()
            },
            "PDF/UA needs a document language",
        ),
    ] {
        let mut d = tagged_low_level(info);
        assert!(d.build().is_ok(), "plain PDF has no such rule");
        d.set_pdfa(Some(PdfA::A2b), true);
        assert!(
            matches!(d.build(), Err(FolioError::Invalid(m)) if m == want),
            "{want}"
        );
        d.set_pdfa(Some(PdfA::A2b), false);
        let pdf = Pdf::parse(d.build().unwrap());
        assert!(!xmp_text(&pdf).contains("pdfuaid"));
    }
    let mut ok = tagged_low_level(complete);
    ok.set_pdfa(Some(PdfA::A3b), true);
    assert_eq!(
        simple(&xmp(&Pdf::parse(ok.build().unwrap())), "pdfuaid:part"),
        "1"
    );
}

// ---------------------------------------------------------------------------------------
// REQ-089: fonts

// REQ: FOLIO-REQ-089
#[test]
fn standard_fonts_are_refused_only_when_text_uses_them() {
    let ttf = Ttf::load();
    let r = render(&doc(), &Fonts::std14(), &a2b());
    assert!(
        matches!(
            r,
            Err(FolioError::Unsupported(
                "PDF/A needs embedded fonts; supply TrueType faces"
            ))
        ),
        "{r:?}"
    );
    // The same document without PDF/A is fine and unchanged.
    assert!(render(&doc(), &Fonts::std14(), &RenderOptions::default()).is_ok());
    // A bold standard face that no text uses is not written, so it is not an error.
    let limits = Limits::default();
    let mixed = Fonts::new(
        Face::TrueType(Font::parse(&ttf.reg, &limits).unwrap()),
        Face::Std14(tool_folio_font::Std14::HelveticaBold),
    );
    let plain = doc_with(meta(), None);
    let Body::Flow(sections) = &plain.body else {
        panic!("flow body")
    };
    let mut paras = sections[0].clone();
    paras.blocks.retain(|b| !matches!(b, Block::Heading(_)));
    let no_heading = Document {
        meta: plain.meta.clone(),
        body: Body::Flow(vec![paras]),
    };
    let pdf = Pdf::parse(render(&no_heading, &mixed, &a2b()).unwrap());
    assert!(!String::from_utf8_lossy(&pdf.bytes).contains("/Helvetica"));
    // With the heading the bold face is used and the render is refused.
    let r = render(&plain, &mixed, &a2b());
    assert!(matches!(r, Err(FolioError::Unsupported(_))), "{r:?}");
    // A document with no text needs no font at all.
    let empty = Document {
        meta: meta(),
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: pts(300),
                height: pts(400),
                margin: pts(30),
            },
            vec![],
        )]),
    };
    assert!(render(&empty, &Fonts::std14(), &a2b()).is_ok());
    // The low-level writer refuses the same way.
    let mut d = PdfDoc::new(Limits::default());
    d.set_pdfa(Some(PdfA::A2b), false);
    let f = d.add_std14(tool_folio_font::Std14::Helvetica);
    let run = d
        .encode_text(f, "Hi", tool_folio_pdf::TextPolicy::Reject)
        .unwrap();
    let mut c = Content::new();
    c.text(pts(12), pts(10), pts(10), &run).unwrap();
    d.add_page(pts(100), pts(100), &c, vec![]).unwrap();
    assert!(matches!(d.build(), Err(FolioError::Unsupported(_))));
}

// REQ: FOLIO-REQ-089
#[test]
fn embedded_subsets_have_the_font_structure_pdfa_looks_for() {
    let pdf = Pdf::parse(tt_render(&doc(), &a2b()));
    let text = String::from_utf8_lossy(&pdf.bytes).to_string();
    assert!(!text.contains("/Subtype /Type1") && !text.contains("/Helvetica"));
    let mut seen = 0;
    for id in 1..pdf.objs.len() {
        if is_stream(&pdf, id) {
            continue;
        }
        let d = pdf.obj(id);
        let Some(V::Name(sub)) = d.get("Subtype") else {
            continue;
        };
        match sub.as_str() {
            "Type0" => {
                assert_eq!(d.get("Encoding"), Some(&V::Name("Identity-H".into())));
                assert!(d.get("ToUnicode").is_some());
                let cmap = pdf.stream(d.get("ToUnicode").unwrap().rf());
                assert!(String::from_utf8_lossy(cmap).contains("beginbfchar"));
                let desc = pdf.obj(d.get("DescendantFonts").unwrap().arr()[0].rf());
                assert_eq!(desc.get("Subtype"), Some(&V::Name("CIDFontType2".into())));
                assert_eq!(desc.get("CIDToGIDMap"), Some(&V::Name("Identity".into())));
                assert!(desc.get("W").is_some() && desc.get("DW").is_some());
                let sys = desc.get("CIDSystemInfo").unwrap();
                assert_eq!(text_of(sys.get("Ordering").unwrap()), "Identity");
                assert_eq!(text_of(sys.get("Registry").unwrap()), "Adobe");
                let fd = pdf.obj(desc.get("FontDescriptor").unwrap().rf());
                let base = desc.get("BaseFont").unwrap().name().to_string();
                assert_eq!(d.get("BaseFont").unwrap().name(), base);
                assert_eq!(fd.get("FontName").unwrap().name(), base);
                let (tag, _) = base.split_once('+').unwrap();
                assert!(tag.len() == 6 && tag.bytes().all(|b| b.is_ascii_uppercase()));
                for k in [
                    "Flags",
                    "FontBBox",
                    "ItalicAngle",
                    "Ascent",
                    "Descent",
                    "CapHeight",
                    "StemV",
                ] {
                    assert!(fd.get(k).is_some(), "descriptor lacks {k}");
                }
                assert!(fd.get("FontFile").is_none() && fd.get("FontFile3").is_none());
                let ff = fd.get("FontFile2").unwrap().rf();
                let program = inflate(&pdf, ff);
                assert_eq!(
                    pdf.obj(ff).get("Length1").unwrap().int() as usize,
                    program.len()
                );
                assert!(program.starts_with(&[0, 1, 0, 0]));
                seen += 1;
            }
            "CIDFontType2" | "TrueType" if sub == "TrueType" => panic!("simple TrueType font"),
            _ => {}
        }
    }
    assert_eq!(seen, 2, "regular and bold subsets");
}

// ---------------------------------------------------------------------------------------
// REQ-090: colour

fn cmyk_theme() -> Theme {
    let mut t = Theme::standard();
    t.text_ink = Ink::Cmyk(0, 0, 0, 255);
    t
}

fn image_doc(data: &[u8], format: ImageFormat) -> Document {
    let mut d = doc_with(meta(), None);
    let Body::Flow(s) = &mut d.body else {
        panic!("flow body")
    };
    s[0].blocks.push(Block::Image(Image {
        alt_text: "Picture".into(),
        decorative: false,
        format,
        data: data.to_vec(),
        width: None,
        height: None,
    }));
    d
}

// REQ: FOLIO-REQ-090
#[test]
fn device_cmyk_is_refused_and_gray_rgb_and_masked_images_are_not() {
    let ttf = Ttf::load();
    let fonts = ttf.fonts();
    let want = |r: Result<Vec<u8>, FolioError>| {
        assert!(
            matches!(&r, Err(FolioError::Unsupported(m)) if m.contains("CMYK")),
            "{:?}",
            r.map(|b| b.len())
        );
    };
    // CMYK text, a CMYK rectangle fill and a CMYK JPEG.
    want(render_pdf(&doc(), &fonts, &cmyk_theme(), &a2b()));
    want(render(
        &image_doc(CMYK_JPEG, ImageFormat::Jpeg),
        &fonts,
        &a2b(),
    ));
    for ink in [Ink::Cmyk(1, 2, 3, 4)] {
        for stroke in [false, true] {
            let mut d = PdfDoc::new(Limits::default());
            d.set_pdfa(Some(PdfA::A3b), true);
            let mut c = Content::new();
            if stroke {
                c.set_stroke(ink).unwrap();
            } else {
                c.set_fill(ink).unwrap();
            }
            d.add_page(pts(100), pts(100), &c, vec![]).unwrap();
            assert!(matches!(d.build(), Err(FolioError::Unsupported(_))));
        }
    }
    // Without PDF/A all of them still render, bytes untouched by this task.
    assert!(render_pdf(&doc(), &fonts, &cmyk_theme(), &RenderOptions::default()).is_ok());
    assert!(render(
        &image_doc(CMYK_JPEG, ImageFormat::Jpeg),
        &fonts,
        &RenderOptions::default()
    )
    .is_ok());
    // A CMYK theme ink that nothing draws is not an error: the document has no links.
    let mut t = Theme::standard();
    t.link_ink = Ink::Cmyk(1, 1, 1, 1);
    let mut no_link = doc();
    let Body::Flow(s) = &mut no_link.body else {
        panic!("flow body")
    };
    s[0].blocks.truncate(2);
    assert!(render_pdf(&no_link, &fonts, &t, &a2b()).is_ok());
    // Gray and RGB JPEGs, an RGBA PNG with a soft mask, with every compression combination.
    for (data, fmt) in [
        (RGB_JPEG.to_vec(), ImageFormat::Jpeg),
        (GRAY_JPEG.to_vec(), ImageFormat::Jpeg),
        (rgba_png(), ImageFormat::Png),
    ] {
        for (compress, content) in [(true, false), (false, false), (true, true), (false, true)] {
            let opts = RenderOptions {
                compress,
                compress_content: content,
                ..a2b()
            };
            let bytes = render(&image_doc(&data, fmt), &fonts, &opts).unwrap();
            let pdf = Pdf::parse(bytes);
            assert_structure(&pdf);
            let spaces: BTreeSet<String> = (1..pdf.objs.len())
                .filter(|&i| is_stream(&pdf, i))
                .filter_map(|i| pdf.obj(i).get("ColorSpace").map(|c| format!("{c:?}")))
                .collect();
            assert!(!spaces.iter().any(|s| s.contains("CMYK")), "{spaces:?}");
        }
    }
    let masked =
        Pdf::parse(render(&image_doc(&rgba_png(), ImageFormat::Png), &fonts, &a2b()).unwrap());
    assert!((1..masked.objs.len())
        .any(|i| is_stream(&masked, i) && masked.obj(i).get("SMask").is_some()));
}

// ---------------------------------------------------------------------------------------
// REQ-091: determinism and the unchanged default

// REQ: FOLIO-REQ-091
#[test]
fn default_output_is_unchanged_and_pdfa_output_is_deterministic() {
    let std = render(&doc(), &Fonts::std14(), &RenderOptions::default()).unwrap();
    assert_eq!(sha256_hex(&std), BASELINE_STD14);
    let again = RenderOptions {
        pdfa: None,
        pdfua: true,
        ..RenderOptions::default()
    };
    assert!(
        std == render(&doc(), &Fonts::std14(), &again).unwrap(),
        "pdfua alone changes nothing"
    );
    let ttf = Ttf::load();
    for tagged in [true, false] {
        for (compress, content) in [(true, false), (false, false), (true, true), (false, true)] {
            for level in [PdfA::A2b, PdfA::A3b] {
                let opts = RenderOptions {
                    tagged,
                    compress,
                    compress_content: content,
                    pdfa: Some(level),
                    ..rich_opts()
                };
                let d = doc_with(rich_meta(), Some(rgba_png()));
                let a = render(&d, &ttf.fonts(), &opts).unwrap();
                let b = render(&d, &ttf.fonts(), &opts).unwrap();
                assert!(a == b, "two runs agree");
                let pdf = Pdf::parse(a);
                assert_structure(&pdf);
                // The XMP packet and the profile do not depend on the compression switches.
                let reference = Pdf::parse(
                    render(
                        &d,
                        &ttf.fonts(),
                        &RenderOptions {
                            tagged,
                            pdfa: Some(level),
                            ..rich_opts()
                        },
                    )
                    .unwrap(),
                );
                assert_eq!(xmp_text(&pdf), xmp_text(&reference));
                assert!(icc_of(&pdf) == icc_of(&reference));
                assert_eq!(sha256_hex(&icc_of(&pdf)), ICC_DIGEST);
            }
        }
    }
}

// REQ: FOLIO-REQ-091
#[test]
fn pdfa_off_gives_the_same_bytes_with_and_without_the_option_in_every_mode() {
    let ttf = Ttf::load();
    for tagged in [true, false] {
        for content in [true, false] {
            let base = RenderOptions {
                tagged,
                compress_content: content,
                ..RenderOptions::default()
            };
            let d = doc_with(rich_meta(), Some(rgba_png()));
            let a = render(&d, &ttf.fonts(), &base).unwrap();
            let b = render(
                &d,
                &ttf.fonts(),
                &RenderOptions {
                    pdfa: None,
                    ..base.clone()
                },
            )
            .unwrap();
            assert!(a == b);
            let s = String::from_utf8_lossy(&a).to_string();
            for absent in ["/Metadata", "/OutputIntents", "/ModDate", "xpacket"] {
                assert!(!s.contains(absent), "{absent}");
            }
        }
    }
}

// ---------------------------------------------------------------------------------------
// REQ-092: limits and the low-level API

// REQ: FOLIO-REQ-092
#[test]
fn oversize_strings_are_refused_and_the_low_level_api_writes_a_complete_file() {
    let ttf = Ttf::load();
    let limits = Limits::default().with_max_name_bytes(10_000);
    let huge = Meta {
        title: "x".repeat(40_000),
        ..meta()
    };
    let opts = RenderOptions { limits, ..a2b() };
    let r = render(&doc_with(huge.clone(), None), &ttf.fonts(), &opts);
    assert!(
        matches!(r, Err(FolioError::Limit("PDF/A string length"))),
        "{r:?}"
    );
    let plain = RenderOptions {
        limits,
        ..RenderOptions::default()
    };
    assert!(render(&doc_with(huge, None), &ttf.fonts(), &plain).is_ok());
    // PdfDoc: PDF/A level, title and lang set by the caller.
    let mut d = PdfDoc::new(Limits::default());
    d.set_info(Info {
        title: Some("Low level".into()),
        lang: Some("en".into()),
        creation_date: Some("2026-02-03".into()),
        ..Info::default()
    })
    .unwrap();
    let f = d.add_truetype(ttf.reg.clone()).unwrap();
    let run = d
        .encode_text(f, "Hello", tool_folio_pdf::TextPolicy::Reject)
        .unwrap();
    let mut c = Content::new();
    c.set_fill(Ink::Gray(0)).unwrap();
    c.set_stroke(Ink::Rgb(1, 2, 3)).unwrap();
    c.text(pts(12), pts(10), pts(50), &run).unwrap();
    d.add_page(pts(100), pts(100), &c, vec![]).unwrap();
    let before = d.build().unwrap();
    d.set_pdfa(Some(PdfA::A2b), true);
    let pdf = Pdf::parse(d.build().unwrap());
    assert_structure(&pdf);
    // Untagged document: no PDF/UA identification even though it was asked for.
    assert!(!xmp_text(&pdf).contains("pdfuaid"));
    assert_eq!(li(&xmp(&pdf), "dc:title"), "Low level");
    d.set_pdfa(None, true);
    assert!(
        d.build().unwrap() == before,
        "turning it off restores the bytes"
    );
}

// ---------------------------------------------------------------------------------------
// REQ-092 (continued): every string and name the writer emits is bounded under PDF/A

/// Walk every non-stream object of `pdf` and check the PDF/A implementation limits: strings of at
/// most 32767 bytes, names of at most 127. Returns the longest string seen.
fn bounded(pdf: &Pdf) -> usize {
    fn walk(v: &V, longest: &mut usize) {
        match v {
            V::Str(b) => {
                assert!(b.len() <= 32_767, "string of {} bytes", b.len());
                *longest = (*longest).max(b.len());
            }
            V::Name(n) => assert!(n.len() <= 127, "name of {} bytes", n.len()),
            V::Dict(d) => {
                for (k, x) in d {
                    assert!(k.len() <= 127);
                    walk(x, longest);
                }
            }
            V::Arr(a) => a.iter().for_each(|x| walk(x, longest)),
            _ => {}
        }
    }
    let mut longest = 0;
    for id in 1..pdf.objs.len() {
        if !is_stream(pdf, id) {
            walk(&pdf.obj(id), &mut longest);
        }
    }
    longest
}

fn link_doc(text: &str, target: &str, anchor: Option<&str>, heading: Option<&str>) -> Document {
    let mut d = doc();
    let Body::Flow(s) = &mut d.body else {
        panic!("flow body")
    };
    s[0].blocks.push(Block::Para(Para {
        role: String::new(),
        inlines: vec![Inline::Link {
            target: target.into(),
            text: text.into(),
        }],
        pagination: Pagination::default(),
        align: None,
    }));
    if let Some(a) = anchor {
        s[0].blocks.push(Block::Para(Para {
            role: String::new(),
            inlines: vec![Inline::Anchor(a.into()), Inline::Text("anchored".into())],
            pagination: Pagination::default(),
            align: None,
        }));
    }
    if let Some(h) = heading {
        s[0].blocks.push(Block::Heading(Heading {
            level: 2,
            inlines: vec![Inline::Text(h.into())],
            pagination: Pagination::default(),
        }));
    }
    d
}

// REQ: FOLIO-REQ-092
#[test]
fn a_long_link_text_is_cut_for_the_contents_string_under_pdfa() {
    let ttf = Ttf::load();
    let words = "word ".repeat(8000);
    let d = link_doc(words.trim_end(), "https://example.com/x", None, None);
    // Without PDF/A the contents is the whole text, once per wrapped line: over 32767 bytes.
    let plain = Pdf::parse(render(&d, &ttf.fonts(), &RenderOptions::default()).unwrap());
    let longest_plain = {
        let mut m = 0;
        for id in 1..plain.objs.len() {
            if !is_stream(&plain, id)
                && plain.obj(id).get("Subtype") == Some(&V::Name("Link".into()))
            {
                m = m.max(text_of(plain.obj(id).get("Contents").unwrap()).len());
            }
        }
        m
    };
    assert!(longest_plain > 32_767, "the case is real: {longest_plain}");
    // With it, every contents string is at most max_name_bytes x 8 and nothing is over the limit.
    for opts in [
        a2b(),
        a2b_ua(),
        RenderOptions {
            tagged: false,
            ..a2b()
        },
    ] {
        let pdf = Pdf::parse(render(&d, &ttf.fonts(), &opts).unwrap());
        assert!(bounded(&pdf) <= 32_767);
        assert_structure(&pdf);
        let mut cut = 0;
        for id in 1..pdf.objs.len() {
            let o = pdf.obj(id);
            if !is_stream(&pdf, id) && o.get("Subtype") == Some(&V::Name("Link".into())) {
                if let Some(c) = o.get("Contents") {
                    let c = text_of(c);
                    assert!(c.len() <= 512 * 8);
                    if c.starts_with("word word") {
                        assert!(c.len() > 4000, "cut near the cap, not emptied: {}", c.len());
                        cut += 1;
                    }
                }
            }
        }
        assert_eq!(
            cut > 0,
            opts.tagged,
            "long contents only exist in tagged output"
        );
    }
}

// REQ: FOLIO-REQ-092
#[test]
fn long_uris_anchors_headings_and_alt_text_stay_inside_the_string_limit_or_are_refused() {
    let ttf = Ttf::load();
    // A URI over the writer's own 4096-byte bound is refused whatever PDF/A says; one just under
    // it is written and inside the limit.
    let long = format!("https://example.com/{}", "a".repeat(5000));
    for opts in [RenderOptions::default(), a2b()] {
        let r = render(&link_doc("t", &long, None, None), &ttf.fonts(), &opts);
        assert!(matches!(r, Err(FolioError::Limit("URI length"))), "{r:?}");
    }
    let ok = format!("https://example.com/{}", "a".repeat(4000));
    let pdf = Pdf::parse(render(&link_doc("t", &ok, None, None), &ttf.fonts(), &a2b()).unwrap());
    assert!(bounded(&pdf) <= 32_767);
    // Anchors and headings above 32767 bytes need raised name limits; PDF/A then refuses them.
    let big = Limits::default().with_max_name_bytes(100_000);
    let anchor = "n".repeat(40_000);
    let heading = "h".repeat(40_000);
    for (d, what) in [
        (link_doc("t", &ok, Some(&anchor), None), "anchor"),
        (link_doc("t", &ok, None, Some(&heading)), "heading"),
    ] {
        let plain = RenderOptions {
            limits: big,
            ..RenderOptions::default()
        };
        assert!(
            render(&d, &ttf.fonts(), &plain).is_ok(),
            "{what} without PDF/A"
        );
        let opts = RenderOptions {
            limits: big,
            ..a2b()
        };
        let r = render(&d, &ttf.fonts(), &opts);
        assert!(
            matches!(r, Err(FolioError::Limit("PDF/A string length"))),
            "{what}: {r:?}"
        );
    }
    // Alternative text: the IR bounds it; whatever the layout lets through must satisfy the limit.
    for alt in ["a".repeat(5000), "b".repeat(40_000)] {
        let d = image_doc_alt(&alt);
        for limits in [Limits::default(), big] {
            let opts = RenderOptions { limits, ..a2b() };
            match render(&d, &ttf.fonts(), &opts) {
                Ok(b) => assert!(bounded(&Pdf::parse(b)) <= 32_767),
                Err(e) => assert!(
                    matches!(e, FolioError::Limit(_) | FolioError::Invalid(_)),
                    "{e:?}"
                ),
            }
        }
    }
}

fn image_doc_alt(alt: &str) -> Document {
    let mut d = image_doc(RGB_JPEG, ImageFormat::Jpeg);
    let Body::Flow(s) = &mut d.body else {
        panic!("flow body")
    };
    if let Some(Block::Image(i)) = s[0].blocks.last_mut() {
        i.alt_text = alt.into();
    }
    d
}

// REQ: FOLIO-REQ-092
#[test]
fn the_low_level_writer_checks_every_string_and_name_it_emits() {
    let big = Limits::default().with_max_name_bytes(100_000);
    let huge = "x".repeat(40_000);
    let base = || {
        let mut d = PdfDoc::new(big);
        d.set_pdfa(Some(PdfA::A2b), false);
        d
    };
    let page = |d: &mut PdfDoc, links: Vec<tool_folio_pdf::Link>| {
        d.add_page(pts(100), pts(100), &Content::new(), links)
            .unwrap()
    };
    let link =
        |contents: Option<String>, target: tool_folio_pdf::LinkTarget| tool_folio_pdf::Link {
            rect: tool_folio_pdf::Rect {
                x: pts(1),
                y: pts(1),
                w: pts(5),
                h: pts(5),
            },
            target,
            contents,
        };
    let uri = || tool_folio_pdf::LinkTarget::Uri("https://example.com/".into());
    let limit = |r: Result<Vec<u8>, FolioError>, what: &str| {
        assert!(
            matches!(r, Err(FolioError::Limit("PDF/A string length"))),
            "{what}: {r:?}"
        );
    };
    // Contents.
    let mut d = base();
    page(&mut d, vec![link(Some(huge.clone()), uri())]);
    limit(d.build(), "contents");
    // Destination name (a string) in a named link and in the names tree.
    let mut d = base();
    d.add_named_dest(
        &huge,
        tool_folio_pdf::Dest {
            page: 0,
            x: pts(1),
            y: pts(1),
        },
    )
    .unwrap();
    page(&mut d, vec![]);
    limit(d.build(), "destination name");
    // Bookmark title.
    let mut d = base();
    page(&mut d, vec![]);
    d.set_outline(vec![tool_folio_pdf::Bookmark {
        title: huge.clone(),
        dest: tool_folio_pdf::Dest {
            page: 0,
            x: pts(1),
            y: pts(1),
        },
        children: vec![],
    }])
    .unwrap();
    limit(d.build(), "bookmark");
    // Info title (multi-byte: the UTF-16 form is what counts).
    let mut d = base();
    d.set_info(Info {
        title: Some("\u{e9}".repeat(20_000)),
        ..Info::default()
    })
    .unwrap();
    page(&mut d, vec![]);
    limit(d.build(), "info");
    // Alternative text in the structure tree, and the same document is fine without PDF/A.
    let alt = |a: &str| {
        let mut d = PdfDoc::new(big);
        let mut c = Content::new();
        c.begin_tagged("Figure").unwrap();
        c.end_marked().unwrap();
        d.add_page(pts(100), pts(100), &c, vec![]).unwrap();
        d.set_structure(tool_folio_pdf::StructElem {
            tag: "Document".into(),
            attrs: vec![],
            kids: vec![tool_folio_pdf::StructKid::Elem(
                tool_folio_pdf::StructElem {
                    tag: "Figure".into(),
                    attrs: vec![],
                    kids: vec![tool_folio_pdf::StructKid::Content { page: 0, mcid: 0 }],
                    alt: Some(a.into()),
                },
            )],
            alt: None,
        })
        .unwrap();
        d
    };
    let mut d = alt(&huge);
    assert!(d.build().is_ok());
    d.set_pdfa(Some(PdfA::A2b), false);
    limit(d.build(), "alt");
    let mut d = alt("short");
    d.set_pdfa(Some(PdfA::A2b), false);
    assert!(bounded(&Pdf::parse(d.build().unwrap())) <= 32_767);
}

// REQ: FOLIO-REQ-092
#[test]
fn structure_types_must_be_standard_and_names_short_under_pdfa() {
    let build = |content_tag: &str, struct_tag: &str, pdfa: bool| {
        let mut d = PdfDoc::new(Limits::default());
        let mut c = Content::new();
        c.begin_tagged(content_tag).unwrap();
        c.end_marked().unwrap();
        d.add_page(pts(100), pts(100), &c, vec![]).unwrap();
        d.set_structure(tool_folio_pdf::StructElem {
            tag: "Document".into(),
            attrs: vec![],
            kids: vec![tool_folio_pdf::StructKid::Elem(
                tool_folio_pdf::StructElem {
                    tag: struct_tag.into(),
                    attrs: vec![],
                    kids: vec![tool_folio_pdf::StructKid::Content { page: 0, mcid: 0 }],
                    alt: None,
                },
            )],
            alt: None,
        })
        .unwrap();
        if pdfa {
            d.set_pdfa(Some(PdfA::A3b), false);
        }
        d.build()
    };
    let nonstandard = |r: Result<Vec<u8>, FolioError>, what: &str| {
        assert!(
            matches!(&r, Err(FolioError::Unsupported(m)) if m.contains("standard structure types")),
            "{what}: {:?}",
            r.map(|b| b.len())
        );
    };
    // Every standard type this writer may use is accepted; none of them is refused.
    for tag in [
        "P",
        "H",
        "H1",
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
        "TOC",
        "TOCI",
        "Link",
        "Span",
        "Div",
        "Part",
        "Art",
        "Sect",
        "Figure",
        "Caption",
        "Code",
        "Quote",
        "Note",
        "BlockQuote",
        "Form",
        "Formula",
        "NonStruct",
        "Private",
        "Index",
    ] {
        assert!(build(tag, tag, true).is_ok(), "{tag}");
    }
    for bad in ["H7", "MyTag", "p", "Heading", "Artifact", "x y"] {
        nonstandard(build("P", bad, true), bad);
        nonstandard(build(bad, "P", true), bad);
        // Without PDF/A the same document is written as before.
        assert!(build(bad, bad, false).is_ok(), "{bad} without PDF/A");
    }
    let long = "A".repeat(200);
    for r in [build("P", &long, true), build(&long, "P", true)] {
        assert!(
            matches!(r, Err(FolioError::Limit("PDF/A name length"))),
            "{r:?}"
        );
    }
    assert!(build(&long, &long, false).is_ok());
}

// ---------------------------------------------------------------------------------------
// REQ-088 (continued): PDF/UA checks the writer can make

fn heading_doc(levels: &[u8]) -> Document {
    let mut d = doc_with(meta(), None);
    let Body::Flow(s) = &mut d.body else {
        panic!("flow body")
    };
    s[0].blocks = levels
        .iter()
        .map(|l| {
            Block::Heading(Heading {
                level: *l,
                inlines: vec![Inline::Text(format!("Heading {l}"))],
                pagination: Pagination::default(),
            })
        })
        .collect();
    d
}

fn table_doc(header_rows: u32) -> Document {
    use tool_folio_ir::{Cell, CellValue, Row, Table};
    let cell = |t: &str| Cell {
        value: CellValue::Text(t.into()),
        span: 1,
        role: String::new(),
        align: None,
        indent: 0,
    };
    let mut d = doc_with(meta(), None);
    let Body::Flow(s) = &mut d.body else {
        panic!("flow body")
    };
    s[0].blocks = vec![Block::Table(Table {
        columns: 2,
        column_specs: Vec::new(),
        repeat_header_rows: header_rows,
        rows: vec![
            Row {
                cells: vec![cell("Head A"), cell("Head B")],
                can_split: true,
                role: tool_folio_ir::RowRole::Body,
            },
            Row {
                cells: vec![cell("a"), cell("b")],
                can_split: true,
                role: tool_folio_ir::RowRole::Body,
            },
        ],
        rules_from_col: None,
    })];
    d
}

// REQ: FOLIO-REQ-088
#[test]
fn pdfua_checks_heading_levels_and_table_headers_when_asked() {
    let ttf = Ttf::load();
    let fonts = ttf.fonts();
    let ua = |d: &Document, opts: &RenderOptions| render(d, &fonts, opts);
    let want = |r: Result<Vec<u8>, FolioError>, msg: &str| {
        assert!(
            matches!(&r, Err(FolioError::Invalid(m)) if *m == msg),
            "{msg}: {:?}",
            r.map(|b| b.len())
        );
    };
    let ua_only = RenderOptions {
        pdfua: true,
        ..RenderOptions::default()
    };
    for opts in [a2b_ua(), ua_only.clone()] {
        want(
            ua(&heading_doc(&[1, 3]), &opts),
            "PDF/UA heading levels skip",
        );
        want(
            ua(&heading_doc(&[1, 2, 4]), &opts),
            "PDF/UA heading levels skip",
        );
        want(
            ua(&heading_doc(&[2]), &opts),
            "PDF/UA first heading must be level 1",
        );
        want(
            ua(&heading_doc(&[2, 3]), &opts),
            "PDF/UA first heading must be level 1",
        );
        want(ua(&table_doc(0), &opts), "PDF/UA table needs a header row");
        // Allowed: starting at 1, going deeper one level at a time, back up by any amount.
        for ok in [
            &[1_u8][..],
            &[1, 2, 3, 2, 3, 4, 1, 2][..],
            &[1, 2, 3, 1, 2][..],
            &[][..],
        ] {
            let pdf = Pdf::parse(ua(&heading_doc(ok), &opts).unwrap());
            assert_structure(&pdf);
        }
        let pdf = Pdf::parse(ua(&table_doc(1), &opts).unwrap());
        assert_structure(&pdf);
    }
    // Untagged output has no structure to check, and the checks are opt-in.
    for d in [heading_doc(&[1, 3]), heading_doc(&[3]), table_doc(0)] {
        for opts in [
            RenderOptions::default(),
            a2b(),
            RenderOptions {
                tagged: false,
                ..a2b_ua()
            },
        ] {
            assert!(ua(&d, &opts).is_ok());
        }
    }
    // pdfua without pdfa: the checks run, nothing is identified (no packet exists).
    let bytes = ua(&heading_doc(&[1, 2]), &ua_only).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("pdfuaid"));
}

// REQ: FOLIO-REQ-089
#[test]
fn every_structure_type_the_layout_writes_is_a_standard_one() {
    use tool_folio_ir::FieldKind;
    let ttf = Ttf::load();
    let mut d = table_doc(1);
    let Body::Flow(s) = &mut d.body else {
        panic!("flow body")
    };
    let table = s[0].blocks.clone();
    s[0].blocks = vec![
        Block::Field(FieldKind::Toc),
        Block::Heading(Heading {
            level: 1,
            inlines: vec![Inline::Anchor("top".into()), Inline::Text("Head".into())],
            pagination: Pagination::default(),
        }),
        para("Body text."),
        Block::List(tool_folio_ir::List {
            numbering: 1,
            ordered: true,
            items: vec![
                vec![Inline::Text("one".into())],
                vec![Inline::Text("two".into())],
            ],
        }),
        Block::Para(Para {
            role: String::new(),
            inlines: vec![
                Inline::Link {
                    target: "#top".into(),
                    text: "back".into(),
                },
                Inline::Highlight("marked".into()),
            ],
            pagination: Pagination::default(),
            align: None,
        }),
    ];
    s[0].blocks.extend(table);
    let opts = RenderOptions {
        subject: Some("S".into()),
        ..a2b_ua()
    };
    let pdf = Pdf::parse(render(&d, &ttf.fonts(), &opts).unwrap());
    assert_structure(&pdf);
    assert!(bounded(&pdf) <= 32_767);
}

// ---------------------------------------------------------------------------------------
// N3 and N4

// REQ: FOLIO-REQ-087
#[test]
fn metadata_text_is_checked_before_any_page_work() {
    // Standard fonts would fail later (REQ-089); the bad title is reported first, and a
    // document with a bad title fails the same way whatever else is wrong with it.
    let m = Meta {
        title: "a\u{1}b".into(),
        ..meta()
    };
    let r = render(&doc_with(m, None), &Fonts::std14(), &a2b());
    assert!(
        matches!(&r, Err(FolioError::Invalid(s)) if s.contains("XML")),
        "{r:?}"
    );
    let r = render(&doc(), &Fonts::std14(), &a2b());
    assert!(matches!(r, Err(FolioError::Unsupported(_))));
    // The option strings are checked too.
    let ttf = Ttf::load();
    for o in [
        RenderOptions {
            subject: Some("a\u{2}".into()),
            ..a2b()
        },
        RenderOptions {
            keywords: Some("k\u{FFFF}".into()),
            ..a2b()
        },
        RenderOptions {
            creator: Some("c\u{0}".into()),
            ..a2b()
        },
    ] {
        let r = render(&doc(), &Fonts::std14(), &o);
        assert!(
            matches!(&r, Err(FolioError::Invalid(s)) if s.contains("XML")),
            "{r:?}"
        );
        assert!(render(&doc(), &ttf.fonts(), &o).is_err());
    }
}

// REQ: FOLIO-REQ-087
#[test]
fn the_earliest_and_latest_dates_agree_in_the_dictionary_and_the_packet() {
    let ttf = Ttf::load();
    for (date, pdf_date, xmp_date) in [
        ("0001-01-01", "D:00010101000000Z", "0001-01-01T00:00:00Z"),
        ("9999-12-31", "D:99991231000000Z", "9999-12-31T00:00:00Z"),
        ("2024-02-29", "D:20240229000000Z", "2024-02-29T00:00:00Z"),
    ] {
        let opts = RenderOptions {
            creation_date: Some(date.into()),
            ..a2b()
        };
        let pdf = Pdf::parse(render(&doc(), &ttf.fonts(), &opts).unwrap());
        let info = info_dict(&pdf);
        assert_eq!(text_of(&info["CreationDate"]), pdf_date);
        assert_eq!(text_of(&info["ModDate"]), pdf_date);
        let root = xmp(&pdf);
        assert_eq!(simple(&root, "xmp:CreateDate"), xmp_date);
        assert_eq!(simple(&root, "xmp:ModifyDate"), xmp_date);
    }
    for bad in ["0000-01-01", "0000-12-31", "2026-02-30"] {
        let opts = RenderOptions {
            creation_date: Some(bad.into()),
            ..a2b()
        };
        let r = render(&doc(), &ttf.fonts(), &opts);
        assert!(matches!(r, Err(FolioError::Invalid(_))), "{bad}: {r:?}");
        let mut m = meta();
        m.date = bad.into();
        let r = render(&doc_with(m, None), &ttf.fonts(), &a2b());
        assert!(matches!(r, Err(FolioError::Invalid(_))), "{bad}: {r:?}");
    }
}

/// Write samples for the oracle commands when `FOLIO_PDF_OUT` names a directory.
#[test]
fn samples_for_the_oracles() {
    let Some(dir) = std::env::var_os("FOLIO_PDF_OUT") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let ttf = Ttf::load();
    let d = doc_with(rich_meta(), Some(rgba_png()));
    let cases = [
        ("pdfa-a2b-tagged.pdf", rich_opts()),
        (
            "pdfa-a3b-tagged.pdf",
            RenderOptions {
                pdfa: Some(PdfA::A3b),
                ..rich_opts()
            },
        ),
        (
            "pdfa-a2b-untagged.pdf",
            RenderOptions {
                tagged: false,
                ..rich_opts()
            },
        ),
        (
            "pdfa-a2b-packed.pdf",
            RenderOptions {
                compress_content: true,
                ..rich_opts()
            },
        ),
        ("plain.pdf", RenderOptions::default()),
    ];
    for (name, o) in cases {
        std::fs::write(dir.join(name), render(&d, &ttf.fonts(), &o).unwrap()).unwrap();
    }
    let jpeg = image_doc(RGB_JPEG, ImageFormat::Jpeg);
    std::fs::write(
        dir.join("pdfa-a2b-jpeg.pdf"),
        render(&jpeg, &ttf.fonts(), &a2b()).unwrap(),
    )
    .unwrap();
}

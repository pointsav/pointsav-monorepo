// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Binder options (front matter, slip lists, INDEX geometry and placement, masthead, outline
//! shapes): sections rendered by `render_pdf`, joined with `assemble_binder`, and the result read
//! back with the test reader of `common`. Links, destinations and rectangles are checked by parsing
//! the output bytes; no PDF viewer or validator was available.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::panic,
    clippy::expect_used,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::items_after_statements,
    clippy::format_collect,
    clippy::similar_names,
    clippy::float_cmp,
    clippy::needless_range_loop,
    clippy::single_match_else
)]

mod common;

use common::{Pdf, V};
use std::collections::BTreeMap;
use tool_folio_codec::sha256;
use tool_folio_core::Emu;
use tool_folio_ir::{
    Block, Body, BreakKind, Document, Heading, Inline, Meta, PageSetup, Pagination, Para, Section,
};
use tool_folio_layout::{Fonts, Theme};
use tool_folio_pdf::{
    assemble_binder, render_pdf, Binder, BinderOptions, BinderSection, Info, PdfA, RenderOptions,
};

fn pts(n: i64) -> Emu {
    Emu::from_points(n).unwrap()
}

fn t(s: &str) -> Inline {
    Inline::Text(s.into())
}

fn para(i: Vec<Inline>) -> Block {
    Block::Para(Para {
        role: String::new(),
        inlines: i,
        pagination: Pagination::default(),
        align: None,
    })
}

fn heading(level: u8, i: Vec<Inline>) -> Block {
    Block::Heading(Heading {
        level,
        inlines: i,
        pagination: Pagination::default(),
    })
}

/// A synthetic section of `extra` filler paragraphs on a 400 by 500 point page with 60 point
/// margins (the same shape as the sections of `tests/binder.rs`).
fn section_doc(name: &str, extra: usize) -> Document {
    let mut blocks = vec![
        heading(1, vec![t(&format!("Section {name}"))]),
        para(vec![
            t("See the "),
            Inline::Link {
                target: "#note".into(),
                text: "note".into(),
            },
            t("."),
        ]),
    ];
    for k in 0..extra {
        blocks.push(para(vec![t(&format!(
            "Filler paragraph {k} of section {name}: alpha bravo charlie delta echo foxtrot golf."
        ))]));
    }
    blocks.push(heading(
        2,
        vec![Inline::Anchor("note".into()), t(&format!("Note {name}"))],
    ));
    Document {
        meta: Meta {
            title: format!("Synthetic section {name}"),
            author: "Synthetic Author".into(),
            date: "2026-01-02".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: pts(400),
                height: pts(500),
                margin: pts(60),
            },
            blocks,
        )]),
    }
}

fn render(d: &Document, fonts: &Fonts<'_>, opts: &RenderOptions) -> Vec<u8> {
    render_pdf(d, fonts, &Theme::standard(), opts).unwrap()
}

fn three(fonts: &Fonts<'_>, opts: &RenderOptions) -> Vec<Vec<u8>> {
    vec![
        render(&section_doc("A", 0), fonts, opts),
        render(&section_doc("B", 26), fonts, opts),
        render(&section_doc("C", 9), fonts, opts),
    ]
}

fn info() -> Info {
    Info {
        title: Some("Synthetic binder".into()),
        author: Some("Synthetic Author".into()),
        creation_date: Some("2026-02-03".into()),
        lang: Some("en".into()),
        ..Info::default()
    }
}

fn options() -> BinderOptions {
    BinderOptions::default().with_info(info())
}

const NAMES: [&str; 3] = ["Alpha entity", "Beta entity", "Gamma entity"];

fn sections(bytes: &[Vec<u8>]) -> Vec<BinderSection<'_>> {
    vec![
        BinderSection::new(NAMES[0], &bytes[0]).with_subtitle("Opening schedule"),
        BinderSection::new(NAMES[1], &bytes[1])
            .with_label("and Beta partners")
            .with_subtitle("Main schedules"),
        BinderSection::new(NAMES[2], &bytes[2]),
    ]
}

fn build(bytes: &[Vec<u8>], opts: BinderOptions, fonts: &Fonts<'_>) -> Vec<u8> {
    let secs = sections(bytes);
    let binder = Binder::new("Synthetic package", &secs).with_options(opts);
    assemble_binder(&binder, fonts, &Theme::standard()).unwrap()
}

fn hex(bytes: &[u8]) -> String {
    sha256(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// A text string as the writer writes one: UTF-16BE behind a byte-order mark, or else printable
/// ASCII only (PDF doc encoding agrees with ASCII there). A string of other bytes without the mark
/// would be read in the PDF doc encoding by a viewer, so it is refused here rather than decoded as
/// UTF-8, which would hide the missing mark.
fn text_of(v: &V) -> String {
    match v {
        V::Str(s) if s.starts_with(&[0xFE, 0xFF]) => {
            assert!(s.len() % 2 == 0, "odd UTF-16BE string: {s:?}");
            let u: Vec<u16> = s[2..]
                .chunks(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16(&u).unwrap()
        }
        V::Str(s) => {
            assert!(
                s.iter().all(|b| (0x20..=0x7E).contains(b)),
                "a text string without a byte-order mark holds bytes outside printable ASCII: {s:?}"
            );
            String::from_utf8(s.clone()).unwrap()
        }
        other => panic!("not a string: {other:?}"),
    }
}

/// `(title, page index of its destination, children)` of an outline level.
#[derive(Debug, PartialEq)]
struct Mark(String, usize, Vec<Mark>);

fn outline_level(pdf: &Pdf, first: Option<&V>, pages: &[usize]) -> Vec<Mark> {
    let mut out = Vec::new();
    let mut cur = first.map(V::rf);
    while let Some(id) = cur {
        let d = pdf.obj(id);
        let dest = d.get("Dest").unwrap().arr()[0].rf();
        let page = pages.iter().position(|p| *p == dest).unwrap();
        let kids = outline_level(pdf, d.get("First"), pages);
        if !kids.is_empty() {
            assert_eq!(d.get("Count").unwrap().int(), count(&kids) as i64);
        }
        out.push(Mark(text_of(d.get("Title").unwrap()), page, kids));
        cur = d.get("Next").map(V::rf);
    }
    out
}

fn count(m: &[Mark]) -> usize {
    m.iter().map(|k| 1 + count(&k.2)).sum()
}

fn outline(pdf: &Pdf) -> Vec<Mark> {
    let cat = pdf.catalog();
    let Some(root) = cat.get("Outlines") else {
        return Vec::new();
    };
    let r = pdf.obj(root.rf());
    let pages = pdf.pages();
    let marks = outline_level(pdf, r.get("First"), &pages);
    assert_eq!(r.get("Count").unwrap().int(), count(&marks) as i64);
    marks
}

/// Named destinations: name to `(page index, the destination array)`.
fn names_tree(pdf: &Pdf) -> BTreeMap<Vec<u8>, (usize, Vec<V>)> {
    let cat = pdf.catalog();
    let mut out = BTreeMap::new();
    let Some(names) = cat.get("Names") else {
        return out;
    };
    let pages = pdf.pages();
    let tree = pdf.obj(names.get("Dests").unwrap().rf());
    for pair in tree.get("Names").unwrap().arr().chunks(2) {
        let V::Str(k) = &pair[0] else { panic!() };
        let arr = pair[1].arr().to_vec();
        let page = pages.iter().position(|p| *p == arr[0].rf()).unwrap();
        out.insert(k.clone(), (page, arr));
    }
    out
}

/// Every content stream of a page, in order.
fn streams(pdf: &Pdf, page: usize) -> Vec<Vec<u8>> {
    let d = pdf.obj(page);
    match d.get("Contents").unwrap() {
        V::Ref(r) => vec![pdf.stream(*r).to_vec()],
        V::Arr(a) => a.iter().map(|r| pdf.stream(r.rf()).to_vec()).collect(),
        other => panic!("{other:?}"),
    }
}

fn annots(pdf: &Pdf, page: usize) -> Vec<V> {
    pdf.obj(page)
        .get("Annots")
        .map(|a| a.arr().iter().map(|r| pdf.obj(r.rf())).collect())
        .unwrap_or_default()
}

/// The INDEX links of a page: those whose `GoTo` has an explicit destination array.
fn index_links(pdf: &Pdf, page: usize) -> Vec<V> {
    annots(pdf, page)
        .into_iter()
        .filter(|a| matches!(a.get("A").and_then(|x| x.get("D")), Some(V::Arr(_))))
        .collect()
}

/// The slip links of a page: those whose `GoTo` names a destination; returns the names.
fn named_links(pdf: &Pdf, page: usize) -> Vec<Vec<u8>> {
    annots(pdf, page)
        .into_iter()
        .filter_map(|a| match a.get("A").and_then(|x| x.get("D")) {
            Some(V::Str(s)) => Some(s.clone()),
            _ => None,
        })
        .collect()
}

fn num(v: &V) -> f64 {
    match v {
        V::Int(i) => *i as f64,
        V::Real(r) => *r,
        other => panic!("{other:?}"),
    }
}

fn rect(a: &V) -> Vec<f64> {
    a.get("Rect").unwrap().arr().iter().map(num).collect()
}

fn drawn(pdf: &Pdf, page: usize) -> bool {
    streams(pdf, page)
        .iter()
        .any(|b| String::from_utf8_lossy(b).contains("/IdxBtn Do"))
}

fn page_count(part: &[u8]) -> usize {
    Pdf::parse(part.to_vec()).pages().len()
}

/// Rewrite every page dictionary of `bytes` with `/Rotate`, recomputing the offsets and the `/ID`
/// (as `tests/binder.rs` does).
fn with_rotate(bytes: &[u8], rotate: i64) -> Vec<u8> {
    let pdf = Pdf::parse(bytes.to_vec());
    let tail = String::from_utf8_lossy(
        &bytes[bytes.windows(8).rposition(|w| w == b"trailer\n").unwrap()..],
    )
    .to_string();
    let trailer: String = tail.lines().nth(1).unwrap().to_string();
    let field = |key: &str| -> String {
        trailer
            .split(key)
            .nth(1)
            .unwrap()
            .split(" 0 R")
            .next()
            .unwrap()
            .to_string()
    };
    let (roots, info) = (field("/Root "), field("/Info "));
    let mut out = bytes[..15].to_vec();
    let mut offsets = Vec::new();
    for id in 1..pdf.count_objects() {
        let mut body = pdf.body(id).to_vec();
        let is_page = pdf.obj(id).dict().get("Type") == Some(&V::Name("Page".into()));
        if is_page {
            body.truncate(body.len() - 3);
            body.extend_from_slice(format!(" /Rotate {rotate} >>").as_bytes());
        }
        offsets.push(out.len());
        out.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        out.extend_from_slice(&body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let id: String = sha256(&out)[..16]
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect();
    let xref_at = out.len();
    let n = offsets.len() + 1;
    out.extend_from_slice(format!("xref\n0 {n}\n0000000000 65535 f \n").as_bytes());
    for off in offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {n} /Root {roots} 0 R /Info {info} 0 R /ID [<{id}> <{id}>] >>\nstartxref\n{xref_at}\n%%EOF\n"
        )
        .as_bytes(),
    );
    out
}

/// A two-page section on a 300 by 400 point page.
fn two_pages(name: &str, fonts: &Fonts<'_>) -> Vec<u8> {
    let d = Document {
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: pts(300),
                height: pts(400),
                margin: pts(60),
            },
            vec![
                para(vec![t(&format!("First page of {name}"))]),
                Block::Break(BreakKind::Page),
                para(vec![t(&format!("Second page of {name}"))]),
            ],
        )]),
        ..section_doc(name, 0)
    };
    render(&d, fonts, &RenderOptions::default())
}

// ---------------------------------------------------------------------------------------
// Defaults unchanged

/// SHA-256 of the binders the tests of `tests/binder.rs` build, taken before any of the options
/// of this file existed. The defaults must keep writing these bytes.
const PINS: [(&str, &str); 5] = [
    (
        "std14 three sections",
        "0247ecddb172a668c551067ad0f1cb071215cdb83b047c9988036b040a4c7e81",
    ),
    (
        "tinos pdfa-2b pdfua three sections",
        "00b9e177ffbb193e1ee363fa93aa75de4a065c569a3693b245b3da78045d3bb2",
    ),
    (
        "rotated 90 one section",
        "e6aab1d74dd59164b8740bb23286b4e945b690d8eeaea6f12d9a389c062adbf8",
    ),
    (
        "40 sections two-line list",
        "fd79c658f3315e1b8616714de7f60269d90cbf21cd94905fbd027ac2b56fe09b",
    ),
    (
        "labelled and plain sections",
        "3e6b4702bb6c0f56bbf65faa9bed1e78c7738c090bceb0ea6b536f9591bb13d1",
    ),
];

fn pinned_binders() -> Vec<(&'static str, Vec<u8>)> {
    let f = Fonts::std14();
    let bytes = three(&f, &RenderOptions::default());
    let std = build(&bytes, options(), &f);
    let tin = Fonts::tinos(&tool_folio_core::Limits::default()).unwrap();
    let ro = RenderOptions {
        pdfa: Some(PdfA::A2b),
        pdfua: true,
        ..RenderOptions::default()
    };
    let parts = three(&tin, &ro);
    let pdfa = build(
        &parts,
        options().with_pdfa(PdfA::A2b).with_pdfua(true),
        &tin,
    );
    let base = render(&section_doc("A", 0), &f, &RenderOptions::default());
    let part = with_rotate(&base, 90);
    let secs = [BinderSection::new("Rotated", &part)];
    let rotated = assemble_binder(
        &Binder::new("Rotation", &secs).with_options(options()),
        &f,
        &Theme::standard(),
    )
    .unwrap();
    let one = render(&section_doc("A", 0), &f, &RenderOptions::default());
    let names: Vec<String> = (0..40).map(|i| format!("Section number {i}")).collect();
    let secs: Vec<BinderSection<'_>> = names
        .iter()
        .map(|n| BinderSection::new(n, &one).with_subtitle("Subtitle line"))
        .collect();
    let many = assemble_binder(
        &Binder::new("Many", &secs).with_options(options()),
        &f,
        &Theme::standard(),
    )
    .unwrap();
    let sec = |restart: bool| {
        let mut s = Section::new(
            PageSetup {
                width: pts(300),
                height: pts(400),
                margin: pts(60),
            },
            vec![
                para(vec![t("First page")]),
                Block::Break(BreakKind::Page),
                para(vec![t("Second page")]),
            ],
        );
        s.restart_page_numbers = restart;
        s
    };
    let labelled = render(
        &Document {
            meta: section_doc("L", 0).meta,
            body: Body::Flow(vec![sec(false), sec(true)]),
        },
        &f,
        &RenderOptions::default(),
    );
    let plain = render(&section_doc("A", 0), &f, &RenderOptions::default());
    let secs = [
        BinderSection::new("Labelled", &labelled),
        BinderSection::new("Plain", &plain),
    ];
    let labels = assemble_binder(
        &Binder::new("Labels", &secs).with_options(options()),
        &f,
        &Theme::standard(),
    )
    .unwrap();
    vec![
        (PINS[0].0, std),
        (PINS[1].0, pdfa),
        (PINS[2].0, rotated),
        (PINS[3].0, many),
        (PINS[4].0, labels),
    ]
}

// REQ: FOLIO-REQ-218
#[test]
fn the_default_options_write_the_bytes_the_binder_wrote_before_the_options_existed() {
    let got: Vec<(&str, String)> = pinned_binders()
        .iter()
        .map(|(name, bytes)| (*name, hex(bytes)))
        .collect();
    let want: Vec<(&str, String)> = PINS.iter().map(|(n, h)| (*n, (*h).to_string())).collect();
    assert_eq!(got, want);
}

// ---------------------------------------------------------------------------------------
// Front matter

use tool_folio_core::{FolioError, Ink, Limits};
use tool_folio_pdf::{
    merge_pdfs, ActiveRow, IndexPlacement, IndexStyle, IndexTarget, MergeOptions, MergePart,
    OutlineTarget, SlipEntry, SlipKind, SlipStyle, SlipTarget,
};

fn std14() -> Fonts<'static> {
    Fonts::std14()
}

fn assemble(binder: &Binder<'_>, f: &Fonts<'_>) -> Result<Vec<u8>, FolioError> {
    assemble_binder(binder, f, &Theme::standard())
}

/// The text of a content stream as the writer wrote it (standard-14 text is literal strings).
fn text(pdf: &Pdf, page: usize) -> String {
    streams(pdf, page)
        .iter()
        .map(|s| String::from_utf8_lossy(s).to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

/// A cover (two pages, front matter), then the three synthetic sections.
fn covered(f: &Fonts<'_>) -> (Vec<u8>, Vec<Vec<u8>>) {
    (two_pages("Cover", f), three(f, &RenderOptions::default()))
}

// REQ: FOLIO-REQ-220
#[test]
fn front_matter_is_placed_as_it_is_with_no_slip_sheet_no_button_and_no_row() {
    let f = std14();
    let (cover, bytes) = covered(&f);
    let secs = [
        BinderSection::front_matter("Cover", &cover),
        BinderSection::new(NAMES[0], &bytes[0]),
        BinderSection::new(NAMES[1], &bytes[1]),
    ];
    let binder = Binder::new("Synthetic package", &secs).with_options(options());
    let out = assemble(&binder, &f).unwrap();
    let pdf = Pdf::parse(out);
    let pages = pdf.pages();
    let (a, b) = (page_count(&bytes[0]), page_count(&bytes[1]));
    // Cover (2 pages), slip, A, slip, B.
    assert_eq!(pages.len(), 2 + 1 + a + 1 + b);
    let names = names_tree(&pdf);
    assert_eq!(names[b"part1:slip-0".as_slice()].0, 2);
    assert_eq!(names[b"part1:slip-1".as_slice()].0, 3 + a);
    for p in &pages[..2] {
        let b = pdf.obj(*p).get("MediaBox").unwrap().arr().to_vec();
        assert_eq!((num(&b[2]), num(&b[3])), (300.0, 400.0));
        // The cover pages keep their one content stream: no button, no link, no form.
        assert_eq!(streams(&pdf, *p).len(), 1);
        assert!(!drawn(&pdf, *p) && index_links(&pdf, *p).is_empty());
        assert!(pdf
            .obj(*p)
            .get("Resources")
            .unwrap()
            .get("XObject")
            .is_none());
    }
    assert!(text(&pdf, pages[0]).contains("(First page of Cover)"));
    // Every section page has the button; the slip sheets list the two sections, not the cover.
    for at in 3..pages.len() {
        if at == 3 + a {
            continue;
        }
        assert!(drawn(&pdf, pages[at]), "page {at}");
        assert_eq!(index_links(&pdf, pages[at]).len(), 1, "page {at}");
    }
    let slip = text(&pdf, pages[2]);
    assert!(slip.contains("(Alpha entity)") && slip.contains("(Beta entity)"));
    assert!(!slip.contains("Cover"), "{slip}");
    // The viewer opens on the cover; the button leads to the first page (the cover) too.
    let cat = pdf.catalog();
    assert_eq!(cat.get("OpenAction").unwrap().arr()[0].rf(), pages[0]);
    let link = index_links(&pdf, pages[3]).remove(0);
    let d = link.get("A").unwrap().get("D").unwrap().arr().to_vec();
    assert_eq!((d[0].rf(), num(&d[3])), (pages[0], 400.0));
    // The outline: the binder title at the cover, then the two sections; no entry for the cover.
    let marks = outline(&pdf);
    assert_eq!((marks[0].0.as_str(), marks[0].1), ("Synthetic package", 0));
    let titles: Vec<(&str, usize)> = marks[0].2.iter().map(|m| (m.0.as_str(), m.1)).collect();
    assert_eq!(titles, [("Alpha entity", 2), ("Beta entity", 3 + a)]);
    // The tagged structure, in page order: the cover's Part, Sect, Part, Sect, Part.
    let root = pdf.obj(cat.get("StructTreeRoot").unwrap().rf());
    let doc = pdf.obj(root.get("K").unwrap().rf());
    let kinds: Vec<String> = doc
        .get("K")
        .unwrap()
        .arr()
        .iter()
        .map(|k| pdf.obj(k.rf()).get("S").unwrap().name().to_string())
        .collect();
    assert_eq!(kinds, ["Part", "Sect", "Part", "Sect", "Part"]);
    // The page labels continue the plain count over the cover.
    assert_eq!(pdf.catalog().get("PageLabels"), None);
}

// REQ: FOLIO-REQ-220
#[test]
fn front_matter_can_ask_for_an_outline_entry_a_button_and_a_row_of_its_own() {
    let f = std14();
    let (cover, bytes) = covered(&f);
    let secs = [
        BinderSection::front_matter("Cover", &cover)
            .with_outline_entry(true)
            .with_index(IndexPlacement::Right),
        BinderSection::new(NAMES[0], &bytes[0]),
        BinderSection::new(NAMES[1], &bytes[1]),
    ];
    let rows = [
        SlipEntry::section(1),
        SlipEntry::section(2),
        SlipEntry::section(0),
    ];
    let binder = Binder::new("Synthetic package", &secs)
        .with_slip_list(&rows)
        .with_options(options());
    let pdf = Pdf::parse(assemble(&binder, &f).unwrap());
    let pages = pdf.pages();
    // The cover pages carry the button now (300 by 400, upright, default geometry).
    for p in &pages[..2] {
        assert!(drawn(&pdf, *p));
        let a = index_links(&pdf, *p).remove(0);
        assert_eq!(rect(&a), vec![212.0, 24.0, 276.0, 44.0]);
    }
    // Its row on the slip sheets links to its first page through a retargeted destination.
    let names = names_tree(&pdf);
    let (page, arr) = &names[b"part1:tgt-2".as_slice()];
    assert_eq!(*page, 0);
    assert_eq!(
        (arr[1].name(), num(&arr[2]), num(&arr[3])),
        ("XYZ", 0.0, 400.0)
    );
    let slip = text(&pdf, pages[2]);
    assert!(slip.contains("(Cover)"), "{slip}");
    let links = named_links(&pdf, pages[2]);
    assert!(links.contains(&b"part1:tgt-2".to_vec()), "{links:?}");
    // The outline follows the list: the cover's entry comes last, as its row does, at page 0.
    let marks = outline(&pdf);
    let titles: Vec<(&str, usize)> = marks[0].2.iter().map(|m| (m.0.as_str(), m.1)).collect();
    assert_eq!(
        titles,
        [
            ("Alpha entity", 2),
            ("Beta entity", 3 + page_count(&bytes[0])),
            ("Cover", 0)
        ]
    );
    // The cover (two plain paragraphs) has no outline of its own; Alpha's is nested as before.
    assert!(marks[0].2[2].2.is_empty());
    assert_eq!(marks[0].2[0].2[0].0, "Section A");
}

// REQ: FOLIO-REQ-220
#[test]
fn a_binder_of_front_matter_alone_is_refused_and_a_section_needs_a_slip_sheet_to_be_a_target() {
    let f = std14();
    let (cover, bytes) = covered(&f);
    let only = [BinderSection::front_matter("Cover", &cover)];
    assert_eq!(
        assemble(&Binder::new("T", &only).with_options(options()), &f),
        Err(FolioError::Invalid(
            "binder has no section with a slip sheet"
        ))
    );
    let secs = [
        BinderSection::front_matter("Cover", &cover),
        BinderSection::new(NAMES[0], &bytes[0]),
    ];
    let rows = [
        SlipEntry::section(1),
        SlipEntry::line("Back to the cover").with_target(SlipTarget::SlipSheet(0)),
    ];
    assert_eq!(
        assemble(
            &Binder::new("T", &secs)
                .with_slip_list(&rows)
                .with_options(options()),
            &f
        ),
        Err(FolioError::Invalid(
            "slip target names a section without a slip sheet"
        ))
    );
    // A front-matter section listed twice is refused like any other.
    let twice = [
        SlipEntry::section(0),
        SlipEntry::section(1),
        SlipEntry::section(0),
    ];
    assert_eq!(
        assemble(
            &Binder::new("T", &secs)
                .with_slip_list(&twice)
                .with_options(options()),
            &f
        ),
        Err(FolioError::Invalid("a section is listed twice"))
    );
}

// ---------------------------------------------------------------------------------------
// Slip list rows

/// The slip list of the styled binder: a group with a rule, a row with a label and a page
/// column, an indented row with a note, a rule alone, a title-only line with a note, a plain
/// row, and a line linked to a page of the cover.
fn rows() -> [SlipEntry<'static>; 7] {
    [
        SlipEntry::group("Part one").with_rule(),
        SlipEntry::section(1).with_label("01").with_page("3"),
        SlipEntry::section(2)
            .with_label("02")
            .with_indent()
            .with_note("see schedule"),
        SlipEntry::rule(),
        SlipEntry::line("In preparation").with_note("later"),
        SlipEntry::section(3),
        SlipEntry::line("Company page").with_target(SlipTarget::Page {
            section: 0,
            page: 1,
        }),
    ]
}

fn styled() -> SlipStyle {
    SlipStyle::default()
        .with_sub_line("Entity name")
        .with_sub_line("2026-02-03")
        .with_rule(true)
        .with_footer("This is a slip sheet.")
        .with_active(
            ActiveRow::default()
                .with_box(true)
                .with_bold(true)
                .with_tint(Ink::Gray(230))
                .with_lead(None),
        )
}

/// The cover and three sections with the list above and the style given.
fn styled_binder<'a>(
    cover: &'a [u8],
    bytes: &'a [Vec<u8>],
    rows: &'a [SlipEntry<'a>],
    style: SlipStyle,
) -> (Vec<BinderSection<'a>>, BinderOptions) {
    let secs = vec![
        BinderSection::front_matter("Cover", cover),
        BinderSection::new(NAMES[0], &bytes[0]).with_subtitle("Opening schedule"),
        BinderSection::new(NAMES[1], &bytes[1]).with_label("and Beta partners"),
        BinderSection::new(NAMES[2], &bytes[2]),
    ];
    let _ = rows;
    (secs, options().with_slip_style(style))
}

// REQ: FOLIO-REQ-219
#[test]
fn slip_rows_show_group_headers_label_and_page_columns_indents_notes_and_title_only_lines() {
    let f = std14();
    let (cover, bytes) = covered(&f);
    let rows = rows();
    let (secs, opts) = styled_binder(&cover, &bytes, &rows, styled());
    let binder = Binder::new("Synthetic package", &secs)
        .with_slip_list(&rows)
        .with_options(opts);
    let pdf = Pdf::parse(assemble(&binder, &f).unwrap());
    let pages = pdf.pages();
    let slip = text(&pdf, pages[2]);
    // The group label in bold 13 point, its rule and the rule alone (a quarter point, the
    // theme's rule grey) across the content width.
    assert!(
        slip.contains("/F2 13 Tf\n72 623.079 Td\n(Part one) Tj"),
        "{slip}"
    );
    assert_eq!(slip.matches("0.502 G\n0.25 w\n72 ").count(), 2, "{slip}");
    assert!(slip.contains(" m\n540 "), "{slip}");
    // The label column before the title, the page column at the right edge on the same line.
    assert!(slip.contains("(01  ) Tj"), "{slip}");
    assert!(slip.contains("533.884 593.19 Td\n(3) Tj"), "{slip}");
    assert!(slip.contains("593.19 Td\n(Alpha entity) Tj"), "{slip}");
    // The indented row starts 20 points in (72 + 20), its label first, its note after the title
    // in the smaller grey type.
    assert!(slip.contains("92 554.79 Td\n(02  ) Tj"), "{slip}");
    assert!(slip.contains("554.79 Td\n(Beta entity) Tj"), "{slip}");
    assert!(
        slip.contains("/F1 9 Tf\n162.323 554.79 Td\n( see schedule) Tj"),
        "{slip}"
    );
    assert!(
        slip.contains("92 535.59 Td\n(and Beta partners) Tj"),
        "{slip}"
    );
    // The title-only line in grey, with its note; it is no link.
    assert!(
        slip.contains("0.431 g\nBT\n/F1 11 Tf\n72 506.39 Td\n(In preparation) Tj"),
        "{slip}"
    );
    assert!(slip.contains("( later) Tj"), "{slip}");
    let links = named_links(&pdf, pages[2]);
    // Beta (title and label line) to slip 1, Gamma to slip 2, the company page to its target.
    let mut sorted = links.clone();
    sorted.sort();
    assert_eq!(
        sorted,
        [
            b"part1:slip-1".to_vec(),
            b"part1:slip-1".to_vec(),
            b"part1:slip-2".to_vec(),
            b"part1:tgt-6".to_vec(),
        ]
    );
    // On Beta's own sheet, the label column stays and Alpha's two lines link back.
    let beta = pages[3 + page_count(&bytes[0])];
    let sheet = text(&pdf, beta);
    assert!(
        sheet.contains("(02  ) Tj") && sheet.contains("(01  ) Tj"),
        "{sheet}"
    );
    let mut back = named_links(&pdf, beta);
    back.sort();
    assert_eq!(
        back,
        [
            b"part1:slip-0".to_vec(),
            b"part1:slip-0".to_vec(),
            b"part1:slip-2".to_vec(),
            b"part1:tgt-6".to_vec(),
        ]
    );
}

// REQ: FOLIO-REQ-224
#[test]
fn the_masthead_the_footer_and_the_active_row_mark_follow_the_slip_style() {
    let f = std14();
    let (cover, bytes) = covered(&f);
    let rows = rows();
    let (secs, opts) = styled_binder(&cover, &bytes, &rows, styled());
    let binder = Binder::new("Synthetic package", &secs)
        .with_slip_list(&rows)
        .with_options(opts);
    let pdf = Pdf::parse(assemble(&binder, &f).unwrap());
    let pages = pdf.pages();
    let slip = text(&pdf, pages[2]);
    // Masthead: the title heading, two 10 point lines, a heavy (1 point) rule.
    assert!(
        slip.contains("/F2 24 Tf\n72 699.468 Td\n(Synthetic package) Tj"),
        "{slip}"
    );
    assert!(
        slip.contains("/F1 10 Tf\n72 676.645 Td\n(Entity name) Tj"),
        "{slip}"
    );
    assert!(
        slip.contains("/F1 10 Tf\n72 658.645 Td\n(2026-02-03) Tj"),
        "{slip}"
    );
    assert!(
        slip.contains("0.502 G\n1 w\n72 648.7 m\n540 648.7 l\nS"),
        "{slip}"
    );
    // Footer: a 9 point grey sentence in the bottom margin, as a pagination artifact.
    assert!(
        slip.contains("/Artifact << /Type /Pagination /Subtype /Footer >> BDC\n0.431 g\nBT\n/F1 9 Tf\n72 75.101 Td\n(This is a slip sheet.) Tj"),
        "{slip}"
    );
    // Active row (Alpha, on its own sheet): no lead, the tint (grey 230) behind the text, bold;
    // no box, because the row has a page column (its title line is one line of slots).
    assert!(!slip.contains("(> )"), "{slip}");
    assert!(
        slip.contains("0.902 g\n90.348 590.913 62.953 10.175 re\nf"),
        "{slip}"
    );
    assert!(
        slip.contains("/F2 11 Tf\n90.348 593.19 Td\n(Alpha entity) Tj"),
        "{slip}"
    );
    assert!(
        slip.contains("0.902 g\n72 571.713 95.359 10.175 re\nf"),
        "{slip}"
    );
    assert!(
        slip.contains("/F2 11 Tf\n72 573.99 Td\n(Opening schedule) Tj"),
        "{slip}"
    );
    assert!(!slip.contains(" re\nS"), "{slip}");
    // Every slip page carries the footer; a section page does not.
    let gamma_slip = pages[pages.len() - 1 - page_count(&bytes[2])];
    assert!(text(&pdf, gamma_slip).contains("(This is a slip sheet.)"));
    assert!(!text(&pdf, pages[3]).contains("slip sheet"));
    // Gamma's own sheet: its row has no page column, so the box goes round its one line, and the
    // group header and rules are there too.
    let g = text(&pdf, gamma_slip);
    assert!(
        g.contains("0 G\n0.5 w\n72.25 ") && g.contains(" re\nS"),
        "{g}"
    );
    assert!(
        g.contains("/F2 11 Tf\n76.5 ") && g.contains("(Gamma entity) Tj"),
        "{g}"
    );
    assert!(g.contains("(Part one) Tj"), "{g}");
    // Highlight off with a lead of its own: the lead is written, no highlight rectangle.
    let plain = SlipStyle::default().with_active(
        ActiveRow::default()
            .with_highlight(false)
            .with_lead(Some("* ")),
    );
    let (secs, opts) = styled_binder(&cover, &bytes, &rows, plain);
    let binder = Binder::new("Synthetic package", &secs)
        .with_slip_list(&rows)
        .with_options(opts);
    let pdf = Pdf::parse(assemble(&binder, &f).unwrap());
    let slip = text(&pdf, pdf.pages()[2]);
    assert!(slip.contains("(* ) Tj"), "{slip}");
    assert!(
        !slip.contains("1 1 0 rg") && !slip.contains(" re\nf"),
        "{slip}"
    );
    // Three masthead lines are refused.
    let three_lines = styled().with_sub_line("third");
    let (secs, opts) = styled_binder(&cover, &bytes, &rows, three_lines);
    assert_eq!(
        assemble(
            &Binder::new("T", &secs)
                .with_slip_list(&rows)
                .with_options(opts),
            &f
        ),
        Err(FolioError::Invalid("more than two masthead lines"))
    );
}

/// Thirty one-page sections in six labelled groups of five, with rules: more than one Letter
/// page of rows.
fn grouped(f: &Fonts<'_>) -> (Vec<u8>, Vec<String>) {
    let one = render(&section_doc("A", 0), f, &RenderOptions::default());
    let names: Vec<String> = (0..30).map(|i| format!("Section number {i}")).collect();
    (one, names)
}

fn grouped_rows(n: usize) -> Vec<SlipEntry<'static>> {
    const LABELS: [&str; 6] = [
        "Group 1", "Group 2", "Group 3", "Group 4", "Group 5", "Group 6",
    ];
    let mut rows = Vec::new();
    for (g, label) in LABELS.iter().enumerate() {
        rows.push(SlipEntry::group(label).with_rule());
        for k in 0..n / 6 {
            rows.push(SlipEntry::section(g * (n / 6) + k));
        }
    }
    rows
}

// REQ: FOLIO-REQ-219
#[test]
fn a_long_grouped_list_spills_onto_the_next_page_by_whole_groups() {
    let f = std14();
    let (one, names) = grouped(&f);
    let secs: Vec<BinderSection<'_>> = names.iter().map(|n| BinderSection::new(n, &one)).collect();
    let rows = grouped_rows(30);
    let binder = Binder::new("Many", &secs)
        .with_slip_list(&rows)
        .with_options(options());
    let pdf = Pdf::parse(assemble(&binder, &f).unwrap());
    let pages = pdf.pages();
    let names_at = names_tree(&pdf);
    let slips: Vec<usize> = (0..30)
        .map(|k| names_at[format!("part1:slip-{k}").as_bytes()].0)
        .collect();
    // Each sheet is two pages (a slip sheet, its pages, the one-page section: 3 apart).
    assert!(slips.windows(2).all(|w| w[1] - w[0] == 3), "{slips:?}");
    assert_eq!(pages.len(), 30 * 3);
    for (k, at) in slips.iter().enumerate() {
        let (first, second) = (text(&pdf, pages[*at]), text(&pdf, pages[*at + 1]));
        assert!(first.contains("(Many) Tj"), "sheet {k}");
        assert!(
            !second.contains("(Many) Tj"),
            "sheet {k}: the heading is on the first page"
        );
        for g in 0..6 {
            // A group's label and its five titles are all on one page.
            let label = format!("(Group {}) Tj", g + 1);
            let on_first = first.contains(&label);
            let page = if on_first { &first } else { &second };
            assert!(on_first || second.contains(&label), "sheet {k} group {g}");
            for s in g * 5..g * 5 + 5 {
                let title = format!("(Section number {s}) Tj");
                assert!(page.contains(&title), "sheet {k} group {g} section {s}");
                assert!(
                    !(if on_first { &second } else { &first }).contains(&title),
                    "sheet {k} section {s} appears on both pages"
                );
            }
        }
        // Both pages hold rows: the list did spill.
        assert!(second.contains("(Group 6) Tj"), "sheet {k}");
        assert!(first.contains("(Group 1) Tj"), "sheet {k}");
    }
    // Links: on every sheet, one per row of every other section (29).
    assert_eq!(
        named_links(&pdf, pages[0]).len() + named_links(&pdf, pages[1]).len(),
        29
    );
}

// REQ: FOLIO-REQ-225
#[test]
fn the_outline_has_a_group_level_and_can_lead_to_the_slip_page_carrying_the_row() {
    let f = std14();
    let (one, names) = grouped(&f);
    let secs: Vec<BinderSection<'_>> = names.iter().map(|n| BinderSection::new(n, &one)).collect();
    let rows = grouped_rows(30);
    for target in [OutlineTarget::SlipSheet, OutlineTarget::RowPage] {
        let binder = Binder::new("Many", &secs)
            .with_slip_list(&rows)
            .with_options(options().with_outline_target(target));
        let pdf = Pdf::parse(assemble(&binder, &f).unwrap());
        let names_at = names_tree(&pdf);
        let marks = outline(&pdf);
        assert_eq!(marks[0].0, "Many");
        assert_eq!(marks[0].2.len(), 6);
        let mut seen_second = false;
        for (g, group) in marks[0].2.iter().enumerate() {
            assert_eq!(group.0, format!("Group {}", g + 1));
            assert_eq!(group.2.len(), 5);
            // The group leads where its first section does.
            assert_eq!(group.1, group.2[0].1);
            for (i, entry) in group.2.iter().enumerate() {
                let k = g * 5 + i;
                assert_eq!(entry.0, format!("Section number {k}"));
                let start = names_at[format!("part1:slip-{k}").as_bytes()].0;
                // The sheet's rows run over two pages; with `RowPage` the entry leads to the
                // page that carries the section's own row, with `SlipSheet` to the first page.
                let pages = pdf.pages();
                let title = format!("(Section number {k}) Tj");
                let on_second = text(&pdf, pages[start + 1]).contains(&title);
                assert!(on_second || text(&pdf, pages[start]).contains(&title));
                let want = if target == OutlineTarget::RowPage && on_second {
                    start + 1
                } else {
                    start
                };
                assert_eq!(entry.1, want, "{target:?} section {k}");
                if target == OutlineTarget::RowPage {
                    seen_second |= on_second;
                }
                // The section's own outline is nested under its entry.
                assert_eq!(entry.2[0].0, "Section A");
            }
        }
        // With `RowPage` the row anchors are named destinations of the slip part, and at least
        // one entry led to a second page.
        assert_eq!(
            names_at.contains_key(b"part1:row-29".as_slice()),
            target == OutlineTarget::RowPage
        );
        assert_eq!(seen_second, target == OutlineTarget::RowPage);
    }
}

// REQ: FOLIO-REQ-226
#[test]
fn a_row_may_lead_to_a_page_inside_a_section_or_to_a_front_matter_page() {
    let f = std14();
    let (cover, bytes) = covered(&f);
    let secs = [
        BinderSection::front_matter("Cover", &cover),
        BinderSection::new(NAMES[0], &bytes[0]),
        BinderSection::new(NAMES[1], &bytes[1]),
    ];
    let rows = [
        SlipEntry::section(1),
        SlipEntry::section(2),
        SlipEntry::line("Schedule B, page three").with_target(SlipTarget::Page {
            section: 2,
            page: 2,
        }),
        SlipEntry::section(0),
        SlipEntry::line("Company page").with_target(SlipTarget::Page {
            section: 0,
            page: 1,
        }),
        SlipEntry::line("Opening").with_target(SlipTarget::SlipSheet(1)),
    ];
    let binder = Binder::new("Synthetic package", &secs)
        .with_slip_list(&rows)
        .with_options(options());
    let pdf = Pdf::parse(assemble(&binder, &f).unwrap());
    let pages = pdf.pages();
    let a = page_count(&bytes[0]);
    let names = names_tree(&pdf);
    // Page 2 of B: cover (2), slip, A (a), slip, then B's third page; its top is 500.
    let (page, arr) = &names[b"part1:tgt-2".as_slice()];
    assert_eq!(*page, 2 + 1 + a + 1 + 2);
    assert_eq!(
        (arr[1].name(), num(&arr[2]), num(&arr[3]), &arr[4]),
        ("XYZ", 0.0, 500.0, &V::Word("null".into()))
    );
    assert_eq!(
        names[b"part1:tgt-3".as_slice()].0,
        0,
        "the cover row: its first page"
    );
    assert_eq!(names[b"part1:tgt-4".as_slice()].0, 1, "the company page");
    assert_eq!(num(&names[b"part1:tgt-4".as_slice()].1[3]), 400.0);
    // The line linked to a slip sheet is an ordinary slip link (section 1 is sheet 0, the sheet
    // itself: a line may point at the sheet it is on); Beta's row links to sheet 1.
    let mut links = named_links(&pdf, pages[2]);
    links.sort();
    assert_eq!(
        links,
        [
            b"part1:slip-0".to_vec(),
            b"part1:slip-1".to_vec(),
            b"part1:tgt-2".to_vec(),
            b"part1:tgt-3".to_vec(),
            b"part1:tgt-4".to_vec(),
        ]
    );
    // The rectangles of the page links are text lines on the slip sheet.
    for a in annots(&pdf, pages[2]) {
        let r = rect(&a);
        assert!(r[0] >= 72.0 && r[2] <= 540.0 && r[3] - r[1] > 8.0 && r[3] - r[1] < 14.0);
        assert_eq!(a.get("A").unwrap().get("S").unwrap().name(), "GoTo");
    }
    // A page the section does not have, and a page of a section that is not there.
    let past = [
        SlipEntry::section(1),
        SlipEntry::section(2),
        SlipEntry::line("x").with_target(SlipTarget::Page {
            section: 0,
            page: 2,
        }),
    ];
    assert_eq!(
        assemble(
            &Binder::new("T", &secs)
                .with_slip_list(&past)
                .with_options(options()),
            &f
        ),
        Err(FolioError::Invalid(
            "slip target page is past the end of its section"
        ))
    );
    let none = [
        SlipEntry::section(1),
        SlipEntry::section(2),
        SlipEntry::line("x").with_target(SlipTarget::Page {
            section: 3,
            page: 0,
        }),
    ];
    assert_eq!(
        assemble(
            &Binder::new("T", &secs)
                .with_slip_list(&none)
                .with_options(options()),
            &f
        ),
        Err(FolioError::Invalid("slip target names no section"))
    );
}

// ---------------------------------------------------------------------------------------
// INDEX options

// REQ: FOLIO-REQ-221
#[test]
fn the_index_style_sets_the_button_size_insets_radius_and_label_size_on_every_page() {
    let f = std14();
    let bytes = three(&f, &RenderOptions::default());
    let style = IndexStyle::default()
        .with_size(pts(54), pts(14))
        .with_inset_bottom(pts(14))
        .with_radius(pts(2))
        .with_label_size(pts(7));
    let out = build(&bytes, options().with_index_style(style), &f);
    let pdf = Pdf::parse(out);
    let pages = pdf.pages();
    // 400 by 500 upright: 54 by 14, 24 from the right, 14 from the bottom.
    let a = index_links(&pdf, pages[1]).remove(0);
    assert_eq!(rect(&a), vec![322.0, 14.0, 376.0, 28.0]);
    let stamp = String::from_utf8_lossy(&streams(&pdf, pages[1])[1]).to_string();
    assert!(stamp.contains("1 0 0 1 322 14 cm"), "{stamp}");
    let form_id = pdf
        .obj(pages[1])
        .get("Resources")
        .unwrap()
        .get("XObject")
        .unwrap()
        .get("IdxBtn")
        .unwrap()
        .rf();
    let form = pdf.obj(form_id);
    let bbox: Vec<f64> = form.get("BBox").unwrap().arr().iter().map(num).collect();
    assert_eq!(bbox, vec![0.0, 0.0, 54.0, 14.0]);
    let content = String::from_utf8_lossy(pdf.stream(form_id)).to_string();
    assert!(
        content.starts_with("0 0.18 0.39 rg\n2 0 m\n52 0 l\n"),
        "{content}"
    );
    assert!(
        content.contains("/F1 7 Tf\n") && content.contains(" 3.5 Td\n(INDEX) Tj"),
        "{content}"
    );
    // The same style on a page rotated a quarter turn: 28 from the side, 18 from the bottom.
    let base = render(&section_doc("A", 0), &f, &RenderOptions::default());
    let part = with_rotate(&base, 90);
    let secs = [BinderSection::new("Rotated", &part)];
    let binder = Binder::new("Rotation", &secs).with_options(options().with_index_style(style));
    let pdf = Pdf::parse(assemble(&binder, &f).unwrap());
    let a = index_links(&pdf, pdf.pages()[1]).remove(0);
    // Stored 400 by 500; shown 500 wide: x from 500 - 28 - 54 = 418, y 18; stored rect
    // [400 - 18 - 14, 418, 400 - 18, 472].
    assert_eq!(rect(&a), vec![368.0, 418.0, 382.0, 472.0]);
    // Values outside their ranges are refused with the value named.
    let bad = [
        (
            IndexStyle::default().with_size(pts(15), pts(20)),
            "index width must be 16 to 400 points",
        ),
        (
            IndexStyle::default().with_size(pts(64), pts(7)),
            "index height must be 8 to 200 points",
        ),
        (
            IndexStyle::default().with_inset_bottom(pts(201)),
            "index inset must be 0 to 200 points",
        ),
        (
            IndexStyle::default().with_radius(pts(11)),
            "index corner radius must be 0 to half the smaller side",
        ),
        (
            IndexStyle::default().with_label_size(pts(21)),
            "index label size must be 4 to 72 points and not more than the height",
        ),
        (
            IndexStyle::default().with_label_size(pts(3)),
            "index label size must be 4 to 72 points and not more than the height",
        ),
    ];
    for (style, msg) in bad {
        assert_eq!(
            assemble_binder(
                &Binder::new("T", &sections(&bytes))
                    .with_options(options().with_index_style(style)),
                &f,
                &Theme::standard()
            ),
            Err(FolioError::Invalid(msg)),
            "{style:?}"
        );
    }
}

// REQ: FOLIO-REQ-222
#[test]
fn each_section_places_its_button_right_left_at_a_fixed_x_or_not_at_all() {
    let f = std14();
    let bytes = three(&f, &RenderOptions::default());
    let base = render(&section_doc("A", 0), &f, &RenderOptions::default());
    let turned = with_rotate(&base, 90);
    let secs = [
        BinderSection::new("Right", &bytes[0]),
        BinderSection::new("Left", &bytes[1]).with_index(IndexPlacement::Left),
        BinderSection::new("Fixed", &bytes[2]).with_index(IndexPlacement::FixedX(pts(100))),
        BinderSection::new("Off", &bytes[0]).with_index(IndexPlacement::Off),
        BinderSection::new("Turned left", &turned).with_index(IndexPlacement::Left),
        BinderSection::new("Turned fixed", &turned).with_index(IndexPlacement::FixedX(pts(10))),
    ];
    let binder = Binder::new("Placement", &secs).with_options(options());
    let pdf = Pdf::parse(assemble(&binder, &f).unwrap());
    let pages = pdf.pages();
    let names = names_tree(&pdf);
    let first = |k: usize| names[format!("part1:slip-{k}").as_bytes()].0 + 1;
    let want: [(usize, Option<[f64; 4]>, &str); 6] = [
        (0, Some([312.0, 24.0, 376.0, 44.0]), "1 0 0 1 312 24 cm"),
        (1, Some([24.0, 24.0, 88.0, 44.0]), "1 0 0 1 24 24 cm"),
        (2, Some([100.0, 24.0, 164.0, 44.0]), "1 0 0 1 100 24 cm"),
        (3, None, ""),
        // Stored 400 by 500 shown rotated 90: left is x 28, y 28 on the visual page.
        (4, Some([352.0, 28.0, 372.0, 92.0]), "0 1 -1 0 372 28 cm"),
        (5, Some([352.0, 10.0, 372.0, 74.0]), "0 1 -1 0 372 10 cm"),
    ];
    for (k, rect_want, cm) in want {
        let page = pages[first(k)];
        match rect_want {
            Some(r) => {
                let a = index_links(&pdf, page).remove(0);
                assert_eq!(rect(&a), r.to_vec(), "section {k}");
                let stamp = String::from_utf8_lossy(&streams(&pdf, page)[1]).to_string();
                assert!(stamp.contains(cm), "section {k}: {stamp}");
            }
            None => {
                // Off: one content stream, no link, no form among the resources.
                assert_eq!(streams(&pdf, page).len(), 1, "section {k}");
                assert!(index_links(&pdf, page).is_empty(), "section {k}");
                assert!(pdf
                    .obj(page)
                    .get("Resources")
                    .unwrap()
                    .get("XObject")
                    .is_none());
            }
        }
    }
    // Every section off: no form object is written at all.
    let off = [
        BinderSection::new("A", &bytes[0]).with_index(IndexPlacement::Off),
        BinderSection::new("B", &bytes[1]).with_index(IndexPlacement::Off),
    ];
    let out = assemble(&Binder::new("Off", &off).with_options(options()), &f).unwrap();
    assert!(!out.windows(7).any(|w| w == b"/IdxBtn"));
    assert!(!out.windows(12).any(|w| w == b"/Subtype /Form"));
    // A fixed x that does not fit the page, or out of its range, is refused.
    let wide = [BinderSection::new("A", &bytes[0]).with_index(IndexPlacement::FixedX(pts(337)))];
    assert_eq!(
        assemble(&Binder::new("T", &wide).with_options(options()), &f),
        Err(FolioError::Invalid(
            "INDEX button at a fixed x does not fit the page"
        ))
    );
    let fits = [BinderSection::new("A", &bytes[0]).with_index(IndexPlacement::FixedX(pts(336)))];
    assert!(assemble(&Binder::new("T", &fits).with_options(options()), &f).is_ok());
    let far = [BinderSection::new("A", &bytes[0]).with_index(IndexPlacement::FixedX(pts(2001)))];
    assert_eq!(
        assemble(&Binder::new("T", &far).with_options(options()), &f),
        Err(FolioError::Invalid(
            "index fixed x must be 0 to 2000 points"
        ))
    );
    // Left needs the inset's room on the right, like Right needs it on the left.
    let tiny = Document {
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: pts(100),
                height: pts(200),
                margin: pts(10),
            },
            vec![para(vec![t("x")])],
        )]),
        ..section_doc("T", 0)
    };
    let part = render(&tiny, &f, &RenderOptions::default());
    let left = [BinderSection::new("Tiny", &part).with_index(IndexPlacement::Left)];
    assert_eq!(
        assemble(&Binder::new("Tiny", &left).with_options(options()), &f),
        Err(FolioError::Invalid("page too small for the INDEX button"))
    );
    assert!(assemble(
        &Binder::new("Tiny", &left).with_options(options().with_index_inset(pts(12))),
        &f
    )
    .is_ok());
}

// REQ: FOLIO-REQ-223
#[test]
fn the_button_leads_to_the_first_page_the_first_slip_sheet_or_a_named_section() {
    let f = std14();
    let (cover, bytes) = covered(&f);
    let secs = [
        BinderSection::front_matter("Cover", &cover),
        BinderSection::new(NAMES[0], &bytes[0]),
        BinderSection::new(NAMES[1], &bytes[1]),
    ];
    let a = page_count(&bytes[0]);
    for (target, page, top) in [
        (IndexTarget::FirstPage, 0, 400.0),
        (IndexTarget::FirstSlipSheet, 2, 792.0),
        (IndexTarget::Section(0), 0, 400.0),
        (IndexTarget::Section(2), 3 + a + 1, 500.0),
    ] {
        let binder = Binder::new("Synthetic package", &secs)
            .with_options(options().with_index_target(target));
        let pdf = Pdf::parse(assemble(&binder, &f).unwrap());
        let pages = pdf.pages();
        for p in &pages[3..3 + a] {
            let link = index_links(&pdf, *p).remove(0);
            let d = link.get("A").unwrap().get("D").unwrap().arr().to_vec();
            assert_eq!(d[0].rf(), pages[page], "{target:?}");
            assert_eq!(
                (d[1].name(), num(&d[2]), num(&d[3])),
                ("XYZ", 0.0, top),
                "{target:?}"
            );
        }
        // The open action stays the binder's first page.
        assert_eq!(
            pdf.catalog().get("OpenAction").unwrap().arr()[0].rf(),
            pages[0],
            "{target:?}"
        );
    }
    assert_eq!(
        assemble(
            &Binder::new("T", &secs)
                .with_options(options().with_index_target(IndexTarget::Section(3))),
            &f
        ),
        Err(FolioError::Invalid("index target names no section"))
    );
}

// ---------------------------------------------------------------------------------------
// Validation of the list and the texts

// REQ: FOLIO-REQ-227
#[test]
fn a_slip_list_must_name_every_section_with_a_slip_sheet_once_and_nothing_else() {
    let f = std14();
    let bytes = three(&f, &RenderOptions::default());
    let secs = sections(&bytes);
    let run = |rows: &[SlipEntry<'_>]| {
        assemble(
            &Binder::new("T", &secs)
                .with_slip_list(rows)
                .with_options(options()),
            &f,
        )
        .map(drop)
    };
    let inv = |m: &'static str| Err(FolioError::Invalid(m));
    assert!(run(&[
        SlipEntry::section(0),
        SlipEntry::section(1),
        SlipEntry::section(2)
    ])
    .is_ok());
    assert_eq!(run(&[]), inv("slip list is empty"));
    assert_eq!(
        run(&[SlipEntry::section(0), SlipEntry::section(1)]),
        inv("a section with a slip sheet is not in the slip list")
    );
    assert_eq!(
        run(&[
            SlipEntry::section(0),
            SlipEntry::section(1),
            SlipEntry::section(2),
            SlipEntry::section(1)
        ]),
        inv("a section is listed twice")
    );
    assert_eq!(
        run(&[
            SlipEntry::section(0),
            SlipEntry::section(1),
            SlipEntry::section(2),
            SlipEntry::section(3)
        ]),
        inv("slip row names no section")
    );
    let all = [
        SlipEntry::section(0),
        SlipEntry::section(1),
        SlipEntry::section(2),
    ];
    let with = |extra: SlipEntry<'_>| {
        let mut rows = all.to_vec();
        rows.insert(0, extra);
        run(&rows)
    };
    assert_eq!(
        with(SlipEntry::group("G").with_indent()),
        inv("a group header takes no indent, label, page, note or link")
    );
    assert_eq!(
        with(SlipEntry::rule().with_target(SlipTarget::SlipSheet(0))),
        inv("a group header takes no indent, label, page, note or link")
    );
    let mut bare = SlipEntry::rule();
    bare.kind = SlipKind::Group {
        label: None,
        rule: false,
    };
    assert_eq!(with(bare), inv("empty group header"));
    assert_eq!(
        with(SlipEntry::line("x").with_target(SlipTarget::SlipSheet(3))),
        inv("slip target names no section")
    );
    // 512 rows are accepted, 513 are not; a group or line row counts like a section row.
    let mut many = all.to_vec();
    many.extend(std::iter::repeat_n(SlipEntry::line("filler"), 509));
    assert_eq!(many.len(), 512);
    assert!(run(&many).is_ok());
    many.push(SlipEntry::line("one more"));
    assert_eq!(run(&many), Err(FolioError::Limit("slip list rows")));
    // A row with a page column whose title does not fit one line is refused by the layout.
    let long = "A very long section title that runs past the width of a Letter page with its margins, twice over, and then some more";
    let wide = [BinderSection::new(long, &bytes[0])];
    let rows = [SlipEntry::section(0).with_page("1")];
    assert_eq!(
        assemble(
            &Binder::new("T", &wide)
                .with_slip_list(&rows)
                .with_options(options()),
            &f
        ),
        Err(FolioError::Unsupported("a slot wraps onto a second line"))
    );
    // The same title as a paragraph row wraps and is accepted.
    assert!(assemble(&Binder::new("T", &wide).with_options(options()), &f).is_ok());
}

// REQ: FOLIO-REQ-227
#[test]
fn every_new_text_is_refused_when_empty_over_long_or_holding_an_unshown_character() {
    let f = std14();
    let bytes = three(&f, &RenderOptions::default());
    let secs = sections(&bytes);
    let max = Limits::default().max_name_bytes() * 8;
    let long = "x".repeat(max + 1);
    let at_max = "x".repeat(max);
    type Make = Box<dyn Fn(&'static str) -> (Vec<SlipEntry<'static>>, BinderOptions)>;
    fn all() -> Vec<SlipEntry<'static>> {
        vec![
            SlipEntry::section(0),
            SlipEntry::section(1),
            SlipEntry::section(2),
        ]
    }
    fn with_row(row: SlipEntry<'static>) -> Vec<SlipEntry<'static>> {
        let mut rows = all();
        rows.insert(0, row);
        rows
    }
    let cases: Vec<(&str, Make)> = vec![
        (
            "group label",
            Box::new(move |s| (with_row(SlipEntry::group(s)), options())),
        ),
        (
            "slip line",
            Box::new(move |s| (with_row(SlipEntry::line(s)), options())),
        ),
        (
            "slip row label",
            Box::new(move |s| (with_row(SlipEntry::line("x").with_label(s)), options())),
        ),
        (
            "slip row page number",
            Box::new(move |s| (with_row(SlipEntry::line("x").with_page(s)), options())),
        ),
        (
            "slip row note",
            Box::new(move |s| (with_row(SlipEntry::line("x").with_note(s)), options())),
        ),
        (
            "masthead line",
            Box::new(move |s| {
                (
                    all(),
                    options().with_slip_style(SlipStyle::default().with_sub_line(s)),
                )
            }),
        ),
        (
            "slip footer",
            Box::new(move |s| {
                (
                    all(),
                    options().with_slip_style(SlipStyle::default().with_footer(s)),
                )
            }),
        ),
        (
            "active row lead",
            Box::new(move |s| {
                (
                    all(),
                    options().with_slip_style(
                        SlipStyle::default().with_active(ActiveRow::default().with_lead(Some(s))),
                    ),
                )
            }),
        ),
    ];
    for (what, make) in &cases {
        let run = |s: &'static str| {
            let (rows, o) = make(s);
            assemble(
                &Binder::new("T", &secs)
                    .with_slip_list(&rows)
                    .with_options(o),
                &f,
            )
            .map(drop)
        };
        let empty: &'static str = Box::leak(format!("empty {what}").into_boxed_str());
        let length: &'static str = Box::leak(format!("{what} length").into_boxed_str());
        let bad: &'static str =
            Box::leak(format!("{what} has a control or invisible character").into_boxed_str());
        assert_eq!(run(""), Err(FolioError::Invalid(empty)), "{what}");
        assert_eq!(run(" \u{a0} "), Err(FolioError::Invalid(empty)), "{what}");
        let long: &'static str = Box::leak(long.clone().into_boxed_str());
        assert_eq!(run(long), Err(FolioError::Limit(length)), "{what}");
        for s in ["a\nb", "a\u{202e}b", "a\u{200b}b", "a\u{feff}b", "a\u{ad}b"] {
            assert_eq!(run(s), Err(FolioError::Invalid(bad)), "{what} {s:?}");
        }
        // Ordinary text passes, at the length limit too (the page column and the label too).
        let ok: &'static str = Box::leak(at_max.clone().into_boxed_str());
        let r = run(ok);
        assert!(
            r.is_ok() || r == Err(FolioError::Unsupported("a slot wraps onto a second line")),
            "{what}: {r:?}"
        );
        assert!(run("Caf\u{e9} (Q1) \\").is_ok(), "{what}");
    }
}

// ---------------------------------------------------------------------------------------
// Determinism, merge, PDF/A, escaping

/// The full-featured binder: cover, list, style, geometry, placements, target, row pages.
fn featured<'a>(
    cover: &'a [u8],
    bytes: &'a [Vec<u8>],
    rows: &'a [SlipEntry<'a>],
    pdfa: Option<PdfA>,
) -> (Vec<BinderSection<'a>>, BinderOptions) {
    let secs = vec![
        BinderSection::front_matter("Cover", cover).with_outline_entry(true),
        BinderSection::new(NAMES[0], &bytes[0]).with_subtitle("Opening (schedule) \\"),
        BinderSection::new(NAMES[1], &bytes[1])
            .with_label("and Beta partners")
            .with_index(IndexPlacement::Left),
        BinderSection::new(NAMES[2], &bytes[2]).with_index(IndexPlacement::FixedX(pts(40))),
    ];
    let mut o = options()
        .with_slip_style(styled())
        .with_index_style(
            IndexStyle::default()
                .with_size(pts(54), pts(14))
                .with_inset_bottom(pts(14)),
        )
        .with_index_target(IndexTarget::FirstSlipSheet)
        .with_outline_target(OutlineTarget::RowPage);
    if let Some(level) = pdfa {
        o = o.with_pdfa(level).with_pdfua(true);
    }
    let _ = rows;
    (secs, o)
}

// REQ: FOLIO-REQ-228
#[test]
fn the_featured_binder_is_deterministic_a_part_a_merge_accepts_and_escapes_its_texts() {
    let f = std14();
    let (cover, bytes) = covered(&f);
    let rows = rows();
    let (secs, o) = featured(&cover, &bytes, &rows, None);
    let binder = Binder::new("Binder (draft) \\ \u{e9}", &secs)
        .with_slip_list(&rows)
        .with_options(o);
    let first = assemble(&binder, &f).unwrap();
    let second = assemble(&binder, &f).unwrap();
    assert_eq!(first, second);
    // Another row order changes the bytes.
    let mut other = rows.to_vec();
    other.swap(1, 2);
    let swapped = Binder::new("Binder (draft) \\ \u{e9}", &secs)
        .with_slip_list(&other)
        .with_options(binder.options.clone());
    assert_ne!(first, assemble(&swapped, &f).unwrap());
    // The output is a part a merge accepts, and its outline nests one level deeper.
    let again = merge_pdfs(
        &[MergePart {
            title: "Whole",
            bytes: &first,
        }],
        &MergeOptions {
            info: info(),
            ..MergeOptions::default()
        },
    )
    .unwrap();
    let merged = Pdf::parse(again);
    let marks = outline(&merged);
    assert_eq!(marks[0].2[0].0, "Binder (draft) \\ \u{e9}");
    assert_eq!(marks[0].2[0].2[0].0, "Cover");
    assert_eq!(marks[0].2[0].2[1].0, "Part one");
    // Outline titles and the group label read back as written; the subtitle with parentheses
    // and a backslash is on the slip sheet as an escaped literal string.
    let pdf = Pdf::parse(first);
    let marks = outline(&pdf);
    assert_eq!(marks[0].0, "Binder (draft) \\ \u{e9}");
    assert_eq!(marks[0].2[1].2[0].0, "Alpha entity");
    let slip = text(&pdf, pdf.pages()[2]);
    assert!(slip.contains("(Opening \\(schedule\\) \\\\) Tj"), "{slip}");
    // The retargeted names and the row anchors are fixed ASCII names.
    for name in names_tree(&pdf).keys() {
        assert!(name.iter().all(u8::is_ascii_graphic), "{name:?}");
    }
}

// REQ: FOLIO-REQ-228
#[test]
fn the_featured_binder_is_written_as_pdfa_and_pdfua_with_its_structure_in_page_order() {
    let f = Fonts::tinos(&Limits::default()).unwrap();
    let ro = RenderOptions {
        pdfa: Some(PdfA::A2b),
        pdfua: true,
        ..RenderOptions::default()
    };
    let cover = {
        let d = Document {
            body: Body::Flow(vec![Section::new(
                PageSetup {
                    width: pts(300),
                    height: pts(400),
                    margin: pts(60),
                },
                vec![
                    para(vec![t("First page of Cover")]),
                    Block::Break(BreakKind::Page),
                    para(vec![t("Second page of Cover")]),
                ],
            )]),
            ..section_doc("Cover", 0)
        };
        render(&d, &f, &ro)
    };
    let bytes = three(&f, &ro);
    let rows = rows();
    let (secs, o) = featured(&cover, &bytes, &rows, Some(PdfA::A2b));
    let binder = Binder::new("Synthetic package", &secs)
        .with_slip_list(&rows)
        .with_options(o);
    let pdf = Pdf::parse(assemble(&binder, &f).unwrap());
    let cat = pdf.catalog();
    assert!(cat.get("Metadata").is_some() && cat.get("OutputIntents").is_some());
    let root = pdf.obj(cat.get("StructTreeRoot").unwrap().rf());
    let doc = pdf.obj(root.get("K").unwrap().rf());
    let kinds: Vec<String> = doc
        .get("K")
        .unwrap()
        .arr()
        .iter()
        .map(|k| pdf.obj(k.rf()).get("S").unwrap().name().to_string())
        .collect();
    assert_eq!(
        kinds,
        ["Part", "Sect", "Part", "Sect", "Part", "Sect", "Part"]
    );
    // Every section page has a print-flagged link with a structure parent; the cover has none.
    let pages = pdf.pages();
    for (at, p) in pages.iter().enumerate() {
        for a in annots(&pdf, *p) {
            assert_eq!(a.get("F").unwrap().int(), 4, "page {at}");
            assert!(a.get("StructParent").is_some(), "page {at}");
        }
        assert_eq!(
            index_links(&pdf, *p).is_empty(),
            at < 3
                || at == 3 + page_count(&bytes[0])
                || at == pages.len() - 1 - page_count(&bytes[2]),
            "page {at}"
        );
    }
    // The slip sheets' own links are tagged (Link elements with OBJRs) like any part's.
    let slip_links: Vec<V> = annots(&pdf, pages[2]);
    assert!(slip_links.len() >= 4);
    for a in slip_links {
        assert_eq!(a.get("F").unwrap().int(), 4);
    }
}

/// Write the binder seed of the fuzz corpus for the option paths
/// (`cargo test -p tool-folio-pdf --test binder_options -- --ignored`).
#[test]
#[ignore = "writes the seed corpus"]
fn write_binder_options_seed() {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assurance/fuzz-corpus/pdf");
    std::fs::create_dir_all(&dir).unwrap();
    let f = std14();
    let mk =
        |name: &str, extra: usize| render(&section_doc(name, extra), &f, &RenderOptions::default());
    let (cover, a, b) = (two_pages("Cover", &f), mk("A", 0), mk("B", 3));
    let secs = [
        BinderSection::front_matter("Cover", &cover).with_outline_entry(true),
        BinderSection::new("One", &a).with_subtitle("First"),
        BinderSection::new("Two", &b).with_index(IndexPlacement::Left),
    ];
    let rows = [
        SlipEntry::group("Group").with_rule(),
        SlipEntry::section(1).with_label("1").with_page("3"),
        SlipEntry::section(2).with_indent().with_note("note"),
        SlipEntry::line("Cover page").with_target(SlipTarget::Page {
            section: 0,
            page: 1,
        }),
    ];
    let o = options()
        .with_slip_style(styled())
        .with_index_style(IndexStyle::default().with_size(pts(54), pts(14)))
        .with_index_target(IndexTarget::FirstSlipSheet)
        .with_outline_target(OutlineTarget::RowPage);
    let out = assemble(
        &Binder::new("Seed", &secs)
            .with_slip_list(&rows)
            .with_options(o),
        &f,
    )
    .unwrap();
    std::fs::write(dir.join("binder-options.bin"), out).unwrap();
}

/// The corpus seed of a binder with options is read back by the strict reader like any part.
// REQ: FOLIO-REQ-230
#[test]
fn the_binder_options_seed_of_the_fuzz_corpus_is_a_part_the_reader_accepts() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assurance/fuzz-corpus/pdf/binder-options.bin");
    let bytes = std::fs::read(path).unwrap();
    let merged = merge_pdfs(
        &[MergePart {
            title: "Seed",
            bytes: &bytes,
        }],
        &MergeOptions {
            info: info(),
            ..MergeOptions::default()
        },
    )
    .unwrap();
    assert!(merged.starts_with(b"%PDF-"));
    // It carries the retargeted destination and the row anchor of the option paths.
    let pdf = Pdf::parse(bytes);
    let names = names_tree(&pdf);
    assert!(names.contains_key(b"part1:tgt-3".as_slice()));
    assert!(names.contains_key(b"part1:row-0".as_slice()));
}

// ---------------------------------------------------------------------------------------
// Review 22 fixes and test gaps

/// The raw bytes of a text string object (to see its encoding).
fn raw_str(v: &V) -> Vec<u8> {
    match v {
        V::Str(s) => s.clone(),
        other => panic!("not a string: {other:?}"),
    }
}

// REQ: FOLIO-REQ-268
#[test]
fn a_non_ascii_group_label_reaches_the_outline_as_utf16_and_the_strict_reader_checks_it() {
    let f = std14();
    let bytes = three(&f, &RenderOptions::default());
    let secs = sections(&bytes);
    let label = "Caf\u{e9} \u{dc}bersicht \u{2014} 2026";
    let rows = [
        SlipEntry::group(label),
        SlipEntry::section(0),
        SlipEntry::section(1),
        SlipEntry::group("Plain (ASCII) \\ label"),
        SlipEntry::section(2),
    ];
    let binder = Binder::new("Synthetic package", &secs)
        .with_slip_list(&rows)
        .with_options(options());
    let pdf = Pdf::parse(assemble(&binder, &f).unwrap());
    let marks = outline(&pdf);
    assert_eq!(marks[0].2[0].0, label);
    assert_eq!(marks[0].2[1].0, "Plain (ASCII) \\ label");
    // The non-ASCII title is UTF-16BE behind the mark; the ASCII one is a plain literal.
    let root = pdf.obj(pdf.catalog().get("Outlines").unwrap().rf());
    let top = pdf.obj(root.get("First").unwrap().rf());
    let group = pdf.obj(top.get("First").unwrap().rf());
    let raw = raw_str(group.get("Title").unwrap());
    let mut want = vec![0xFE, 0xFF];
    for u in label.encode_utf16() {
        want.extend_from_slice(&u.to_be_bytes());
    }
    assert_eq!(raw, want);
    let plain = pdf.obj(group.get("Next").unwrap().rf());
    assert_eq!(
        raw_str(plain.get("Title").unwrap()),
        b"Plain (ASCII) \\ label".to_vec()
    );
    // The helper refuses a string of other bytes without the mark.
    let r = std::panic::catch_unwind(|| text_of(&V::Str("Caf\u{e9}".as_bytes().to_vec())));
    assert!(r.is_err());
}

/// A two-page section whose own heading carries the anchor `name` and links to it.
fn anchored(name: &str, fonts: &Fonts<'_>) -> Vec<u8> {
    let d = Document {
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: pts(400),
                height: pts(500),
                margin: pts(60),
            },
            vec![
                heading(1, vec![Inline::Anchor(name.into()), t("Own heading")]),
                para(vec![Inline::Link {
                    target: format!("#{name}"),
                    text: "back to the heading".into(),
                }]),
                Block::Break(BreakKind::Page),
                para(vec![t("Second page")]),
            ],
        )]),
        ..section_doc("Anchored", 0)
    };
    render(&d, fonts, &RenderOptions::default())
}

// REQ: FOLIO-REQ-268
#[test]
fn an_anchor_named_like_a_row_anchor_inside_a_section_keeps_its_own_page() {
    let f = std14();
    let own = anchored("tgt-1", &f);
    let secs = [BinderSection::new("Anchored", &own)];
    // Row 1 leads to page 1 of the section: the slip part's `tgt-1` is retargeted there; the
    // section's own `tgt-1` (its first page) is not.
    let rows = [
        SlipEntry::section(0),
        SlipEntry::line("Second page").with_target(SlipTarget::Page {
            section: 0,
            page: 1,
        }),
    ];
    let binder = Binder::new("Anchors", &secs)
        .with_slip_list(&rows)
        .with_options(options());
    let pdf = Pdf::parse(assemble(&binder, &f).unwrap());
    let names = names_tree(&pdf);
    // Slip sheet (page 0), then the section's pages 1 and 2.
    assert_eq!(names[b"part1:tgt-1".as_slice()].0, 2);
    assert_eq!(names[b"part2:tgt-1".as_slice()].0, 1);
    // The section's own link still leads to its own heading.
    let pages = pdf.pages();
    assert!(named_links(&pdf, pages[1]).contains(&b"part2:tgt-1".to_vec()));
}

// REQ: FOLIO-REQ-264
#[test]
fn an_active_row_with_a_target_of_its_own_keeps_its_mark_on_its_own_sheet() {
    let f = std14();
    let bytes = three(&f, &RenderOptions::default());
    let secs = sections(&bytes);
    let rows = [
        SlipEntry::section(0).with_target(SlipTarget::Page {
            section: 0,
            page: 0,
        }),
        SlipEntry::section(1),
        SlipEntry::section(2),
    ];
    let run = |active: ActiveRow| {
        let binder = Binder::new("Synthetic package", &secs)
            .with_slip_list(&rows)
            .with_options(
                options().with_slip_style(SlipStyle::default().with_active(active.with_box(true))),
            );
        Pdf::parse(assemble(&binder, &f).unwrap())
    };
    let pdf = run(ActiveRow::default());
    let pages = pdf.pages();
    let names = names_tree(&pdf);
    let sheet = |k: usize| pages[names[format!("part1:slip-{k}").as_bytes()].0];
    // Its own sheet: the lead, the highlight and the box; the row is the mark, not a link.
    let own = text(&pdf, sheet(0));
    assert!(own.contains("(> ) Tj"), "{own}");
    assert!(own.contains("1 1 0 rg"), "highlight: {own}");
    assert!(own.contains(" re\nS"), "box: {own}");
    assert!(!named_links(&pdf, sheet(0)).contains(&b"part1:tgt-0".to_vec()));
    // Every other sheet links the row to its target.
    assert!(named_links(&pdf, sheet(1)).contains(&b"part1:tgt-0".to_vec()));
    assert!(named_links(&pdf, sheet(2)).contains(&b"part1:tgt-0".to_vec()));
    // With the highlight off, the target's link is kept on its own sheet too (and the lead).
    let pdf = run(ActiveRow::default().with_highlight(false));
    let pages = pdf.pages();
    let own_page = pages[names_tree(&pdf)[b"part1:slip-0".as_slice()].0];
    assert!(named_links(&pdf, own_page).contains(&b"part1:tgt-0".to_vec()));
    assert!(text(&pdf, own_page).contains("(> ) Tj"));
}

// REQ: FOLIO-REQ-266
#[test]
fn lengths_too_large_to_convert_are_refused_with_the_value_named() {
    let f = std14();
    let bytes = three(&f, &RenderOptions::default());
    let secs = sections(&bytes);
    let run = |o: BinderOptions| assemble(&Binder::new("T", &secs).with_options(o), &f).map(drop);
    let inv = |m: &'static str| Err(FolioError::Invalid(m));
    for e in [i64::MAX, i64::MIN] {
        let e = Emu::from_raw(e);
        let ok = pts(20);
        assert_eq!(
            run(options().with_index_style(IndexStyle::default().with_size(e, ok))),
            inv("index width must be 16 to 400 points")
        );
        assert_eq!(
            run(options().with_index_style(IndexStyle::default().with_size(pts(64), e))),
            inv("index height must be 8 to 200 points")
        );
        assert_eq!(
            run(options().with_index_style(IndexStyle::default().with_inset_bottom(e))),
            inv("index inset must be 0 to 200 points")
        );
        assert_eq!(
            run(options().with_index_inset(e)),
            inv("index inset must be 0 to 200 points")
        );
        assert_eq!(
            run(options().with_index_style(IndexStyle::default().with_radius(e))),
            inv("index corner radius must be 0 to half the smaller side")
        );
        assert_eq!(
            run(options().with_index_style(IndexStyle::default().with_label_size(e))),
            inv("index label size must be 4 to 72 points and not more than the height")
        );
        let fixed = [BinderSection::new("A", &bytes[0]).with_index(IndexPlacement::FixedX(e))];
        assert_eq!(
            assemble(&Binder::new("T", &fixed).with_options(options()), &f).map(drop),
            inv("index fixed x must be 0 to 2000 points")
        );
    }
}

// REQ: FOLIO-REQ-267
#[test]
fn a_page_target_on_a_taller_page_leads_to_the_top_of_that_page() {
    let f = std14();
    let mut d = section_doc("Mixed", 0);
    if let Body::Flow(s) = &mut d.body {
        s.push(Section::new(
            PageSetup {
                width: pts(400),
                height: pts(900),
                margin: pts(60),
            },
            vec![para(vec![t("A taller page")])],
        ));
    }
    let mixed = render(&d, &f, &RenderOptions::default());
    let secs = [BinderSection::new("Mixed", &mixed)];
    let rows = [
        SlipEntry::section(0),
        SlipEntry::line("Tall page").with_target(SlipTarget::Page {
            section: 0,
            page: 1,
        }),
        SlipEntry::line("First page").with_target(SlipTarget::Page {
            section: 0,
            page: 0,
        }),
    ];
    let binder = Binder::new("Mixed sizes", &secs)
        .with_slip_list(&rows)
        .with_options(options().with_index_target(IndexTarget::Section(0)));
    let pdf = Pdf::parse(assemble(&binder, &f).unwrap());
    let pages = pdf.pages();
    let names = names_tree(&pdf);
    let (page, arr) = &names[b"part1:tgt-1".as_slice()];
    assert_eq!(*page, 2);
    let tall = pdf.obj(pages[2]).get("MediaBox").unwrap().arr().to_vec();
    assert_eq!(num(&tall[3]), 900.0);
    assert_eq!((arr[1].name(), num(&arr[3])), ("XYZ", 900.0));
    // The first page keeps its own top; the button to the section's first page too.
    assert_eq!(num(&names[b"part1:tgt-2".as_slice()].1[3]), 500.0);
    let link = index_links(&pdf, pages[2]).remove(0);
    let dest = link.get("A").unwrap().get("D").unwrap().arr().to_vec();
    assert_eq!((dest[0].rf(), num(&dest[3])), (pages[1], 500.0));
}

/// Sixteen one-page sections.
fn sixteen(f: &Fonts<'_>) -> (Vec<u8>, Vec<String>) {
    let one = render(&section_doc("A", 0), f, &RenderOptions::default());
    (one, (0..16).map(|i| format!("Section {i}")).collect())
}

const MAX_SLIP_TEXT: usize = 4 * 1024 * 1024;

// REQ: FOLIO-REQ-265
#[test]
fn the_active_row_lead_counts_against_the_slip_text_cap_on_every_sheet() {
    let f = std14();
    let (one, names) = sixteen(&f);
    let secs: Vec<BinderSection<'_>> = names.iter().map(|n| BinderSection::new(n, &one)).collect();
    let limits = Limits::default().with_max_name_bytes(1 << 17);
    let lead = "> ".repeat(200_000);
    let with_lead = |lead: &str| {
        Binder::new("Lead", &secs).with_options(options().with_limits(limits).with_slip_style(
            SlipStyle::default().with_active(ActiveRow::default().with_lead(Some(lead))),
        ))
    };
    // 400 000 bytes of lead on each of 16 sheets is 6.4 MB: refused before any layout.
    assert_eq!(
        assemble(&with_lead(&lead), &f).map(drop),
        Err(FolioError::Limit("slip sheet text"))
    );
    // A short lead is fine.
    assert!(assemble(&with_lead("* "), &f).is_ok());
}

// REQ: FOLIO-REQ-219
#[test]
fn a_note_counts_against_the_slip_text_cap() {
    let f = std14();
    let bytes = three(&f, &RenderOptions::default());
    let secs = [BinderSection::new("A", &bytes[0])];
    let limits = Limits::default().with_max_name_bytes(1 << 20);
    let note = "n".repeat(MAX_SLIP_TEXT);
    let rows = [SlipEntry::section(0).with_note(&note)];
    let binder = Binder::new("T", &secs)
        .with_slip_list(&rows)
        .with_options(options().with_limits(limits));
    assert_eq!(
        assemble(&binder, &f).map(drop),
        Err(FolioError::Limit("slip sheet text"))
    );
}

// REQ: FOLIO-REQ-222
#[test]
fn a_page_too_short_for_the_button_and_its_room_above_is_refused() {
    let f = std14();
    let short = Document {
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: pts(400),
                height: pts(60),
                margin: pts(10),
            },
            vec![para(vec![t("x")])],
        )]),
        ..section_doc("Short", 0)
    };
    let part = render(&short, &f, &RenderOptions::default());
    let secs = [BinderSection::new("Short", &part)];
    let run = |o: BinderOptions| assemble(&Binder::new("Short", &secs).with_options(o), &f);
    // Default: 24 below, 20 high, 24 above needed: 68 > 60.
    assert_eq!(
        run(options()).map(drop),
        Err(FolioError::Invalid("page too small for the INDEX button"))
    );
    // A bottom inset of 20 leaves exactly 20 above (60 - 20 - 20); 21 leaves 19, short of 21.
    let at = |b: i64| options().with_index_style(IndexStyle::default().with_inset_bottom(pts(b)));
    let pdf = Pdf::parse(run(at(20)).unwrap());
    let a = index_links(&pdf, pdf.pages()[1]).remove(0);
    assert_eq!(rect(&a), vec![312.0, 20.0, 376.0, 40.0]);
    assert_eq!(
        run(at(21)).map(drop),
        Err(FolioError::Invalid("page too small for the INDEX button"))
    );
}

// REQ: FOLIO-REQ-268
#[test]
fn the_combining_grapheme_joiner_is_refused_in_every_binder_text() {
    let f = std14();
    let bytes = three(&f, &RenderOptions::default());
    let secs = sections(&bytes);
    let rows = [
        SlipEntry::group("a\u{34f}b"),
        SlipEntry::section(0),
        SlipEntry::section(1),
        SlipEntry::section(2),
    ];
    assert_eq!(
        assemble(
            &Binder::new("T", &secs)
                .with_slip_list(&rows)
                .with_options(options()),
            &f
        )
        .map(drop),
        Err(FolioError::Invalid(
            "group label has a control or invisible character"
        ))
    );
    let bad = [BinderSection::new("a\u{34f}b", &bytes[0])];
    assert_eq!(
        assemble(&Binder::new("T", &bad).with_options(options()), &f).map(drop),
        Err(FolioError::Invalid(
            "section title has a control or invisible character"
        ))
    );
}

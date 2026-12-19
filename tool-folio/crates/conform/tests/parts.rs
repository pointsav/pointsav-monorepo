// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! A synthetic binder of four parts (a contents page and three tabs, each tab numbered from 1)
//! rendered to PDF and DOCX (F7.3): every page's footer reads `Page n of N` with N its own part's
//! page count, the contents page shows the resolved page of each target, and the DOCX carries the
//! same fields as `SECTIONPAGES` and `PAGEREF`.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]

use tool_folio_codec::{Level, ZipArchive};
use tool_folio_core::{Emu, Limits};
use tool_folio_docx::render_docx_themed;
use tool_folio_ir::{
    Block, Body, BreakKind, Document, FieldKind, Inline, Meta, PageSetup, Pagination, Para, Section,
};
use tool_folio_layout::{layout, Fonts, Options, Theme};
use tool_folio_pdf::{render_pdf, RenderOptions};

fn para(inlines: Vec<Inline>) -> Block {
    Block::Para(Para {
        role: String::new(),
        inlines,
        pagination: Pagination::default(),
        align: None,
    })
}

fn t(s: &str) -> Inline {
    Inline::Text(s.into())
}

fn section(blocks: Vec<Block>, restart: bool) -> Section {
    let p = |n: i64| Emu::from_points(n).unwrap();
    let mut s = Section::new(
        PageSetup {
            width: p(612),
            height: p(792),
            margin: p(72),
        },
        blocks,
    );
    s.footer = vec![para(vec![
        t("Page "),
        Inline::FieldRef(FieldKind::Page),
        t(" of "),
        Inline::FieldRef(FieldKind::PartPages),
    ])];
    s.restart_page_numbers = restart;
    s
}

/// A tab of `pages` pages with the anchor `name` on page `at` (1-based).
fn tab(title: &str, pages: usize, name: &str, at: usize) -> Section {
    let mut blocks = Vec::new();
    for p in 1..=pages {
        if p > 1 {
            blocks.push(Block::Break(BreakKind::Page));
        }
        let mut inl = vec![t(&format!("{title} sheet {p}"))];
        if p == at {
            inl.push(Inline::Anchor(name.into()));
        }
        blocks.push(para(inl));
    }
    section(blocks, true)
}

fn binder() -> Document {
    let line = |label: &str, name: &str| para(vec![t(label), Inline::PageRef(name.into())]);
    let contents = section(
        vec![
            para(vec![t("Example Co binder")]),
            line("Tab 1 opening, page ", "tab1_open"),
            line("Tab 2 schedule, page ", "tab2_schedule"),
            line("Tab 3 closing, page ", "tab3_close"),
        ],
        false,
    );
    Document {
        meta: Meta {
            title: "Example Co binder".into(),
            author: "Example Co".into(),
            date: "2026-01-01".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![
            contents,
            tab("Tab 1", 2, "tab1_open", 1),
            tab("Tab 2", 4, "tab2_schedule", 3),
            tab("Tab 3", 3, "tab3_close", 3),
        ]),
    }
}

/// The text each page content stream shows (`(...) Tj` literal strings joined), in page order.
fn page_texts(pdf: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = pdf;
    while let Some(a) = rest.windows(7).position(|w| w == b"stream\n") {
        let body = &rest[a + 7..];
        let Some(b) = body.windows(10).position(|w| w == b"\nendstream") else {
            break;
        };
        if let Ok(s) = std::str::from_utf8(&body[..b]) {
            if s.contains("BT\n") {
                out.push(shown(s));
            }
        }
        rest = &body[b..];
    }
    out
}

fn shown(stream: &str) -> String {
    let mut text = String::new();
    for line in stream.lines().filter(|l| l.ends_with(") Tj")) {
        let Some(start) = line.find('(') else {
            continue;
        };
        let lit = &line[start + 1..line.len() - 4];
        let mut chars = lit.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                text.extend(chars.next());
            } else {
                text.push(c);
            }
        }
    }
    text
}

const TOTALS: [(u32, u32); 10] = [
    (1, 1),
    (1, 2),
    (2, 2),
    (1, 4),
    (2, 4),
    (3, 4),
    (4, 4),
    (1, 3),
    (2, 3),
    (3, 3),
];

// REQ: FOLIO-REQ-172
#[test]
fn every_part_footer_in_the_pdf_counts_its_own_pages_and_the_contents_resolve() {
    let fonts = Fonts::std14();
    let tree = layout(&binder(), &fonts, &Theme::standard(), &Options::default()).unwrap();
    let labels: Vec<u32> = tree.pages.iter().map(|p| p.label).collect();
    assert_eq!(labels, TOTALS.map(|(n, _)| n));
    for tagged in [false, true] {
        let opts = RenderOptions {
            tagged,
            ..RenderOptions::default()
        };
        let pdf = render_pdf(&binder(), &fonts, &Theme::standard(), &opts).unwrap();
        let pages = page_texts(&pdf);
        assert_eq!(pages.len(), TOTALS.len(), "tagged {tagged}");
        for (i, (n, total)) in TOTALS.iter().enumerate() {
            let want = format!("Page {n} of {total}");
            assert!(pages[i].contains(&want), "page {i}: {}", pages[i]);
            assert!(!pages[i].contains(" of 10"), "never the document total");
        }
        for want in [
            "Tab 1 opening, page 1",
            "Tab 2 schedule, page 3",
            "Tab 3 closing, page 3",
        ] {
            assert!(pages[0].contains(want), "{want}: {}", pages[0]);
        }
    }
}

// REQ: FOLIO-REQ-172
#[test]
fn the_docx_binder_has_a_part_total_per_section_and_a_pageref_per_target() {
    let bytes = render_docx_themed(
        &binder(),
        &Theme::standard(),
        &Limits::default(),
        Level::Store,
    )
    .unwrap();
    let z = ZipArchive::parse(&bytes, &Limits::default()).unwrap();
    let read = |name: &str| String::from_utf8(z.read(z.find(name).unwrap()).unwrap()).unwrap();
    let doc = read("word/document.xml");
    for name in ["tab1_open", "tab2_schedule", "tab3_close"] {
        assert!(doc.contains(&format!(" PAGEREF {name} \\h ")), "{name}");
        assert!(doc.contains(&format!("w:name=\"{name}\"")), "{name}");
    }
    assert_eq!(doc.matches("<w:pgNumType w:start=\"1\"/>").count(), 3);
    let footers: usize = (1..=4)
        .filter_map(|i| z.find(&format!("word/footer{i}.xml")))
        .map(|e| {
            String::from_utf8(z.read(e).unwrap())
                .unwrap()
                .matches(" SECTIONPAGES ")
                .count()
        })
        .sum();
    assert_eq!(footers, 4, "one part-total field in each section's footer");
}

// REQ: FOLIO-REQ-173
#[test]
fn a_single_part_total_renders_the_bytes_of_the_document_total() {
    // In a document of one part the part total is the document total: the layout and the PDF
    // bytes are those of the same document with `NUMPAGES`, so resolving part totals adds nothing.
    let with = |total: FieldKind| {
        let mut s = tab("Tab 1", 3, "tab1_open", 1);
        s.restart_page_numbers = false;
        s.footer = vec![para(vec![
            t("Page "),
            Inline::FieldRef(FieldKind::Page),
            t(" of "),
            Inline::FieldRef(total),
        ])];
        let mut d = binder();
        d.body = Body::Flow(vec![s]);
        d
    };
    let fonts = Fonts::std14();
    let theme = Theme::standard();
    let opts = RenderOptions::default();
    let part = render_pdf(&with(FieldKind::PartPages), &fonts, &theme, &opts).unwrap();
    let whole = render_pdf(&with(FieldKind::NumPages), &fonts, &theme, &opts).unwrap();
    assert_eq!(part, whole);
    assert!(page_texts(&part)[2].contains("Page 3 of 3"));
}

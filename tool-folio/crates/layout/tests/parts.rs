// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Per-part page totals and page references (F7.3): a `PartPages` field counts the pages of its own
//! part (a part starts at the first section and at every section that restarts its numbering), and
//! an `Inline::PageRef` shows the page label of its anchor, both found by a further layout pass.

#![allow(
    clippy::panic,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]

mod common;

use common::{doc, para, para_in, section, setup, text, try_lay};
use tool_folio_core::FolioError;
use tool_folio_ir::{Block, BreakKind, Document, FieldKind, Inline, Section};
use tool_folio_layout::{ItemKind, PageTree};

/// The text of one page, its text items joined in paint order.
fn joined(t: &PageTree, page: usize) -> String {
    t.pages[page]
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::Text(x) => Some(x.text.as_str()),
            _ => None,
        })
        .collect()
}

/// `Page n of N` with N the part's total (or the document's, with `total` `NumPages`).
fn footer(total: FieldKind) -> Vec<Block> {
    vec![para_in(vec![
        Inline::Text("Page ".into()),
        Inline::FieldRef(FieldKind::Page),
        Inline::Text(" of ".into()),
        Inline::FieldRef(total),
    ])]
}

/// A tab of `pages` pages; the anchor `name` is on page `at` (1-based) when given.
fn tab(title: &str, pages: usize, anchor: Option<(&str, usize)>, restart: bool) -> Section {
    let mut blocks = Vec::new();
    for p in 1..=pages {
        if p > 1 {
            blocks.push(Block::Break(BreakKind::Page));
        }
        let mut inl = text(&format!("{title} sheet {p}"));
        if let Some((name, at)) = anchor {
            if at == p {
                inl.push(Inline::Anchor(name.into()));
            }
        }
        blocks.push(para_in(inl));
    }
    let mut s = section(setup(300, 400, 30), blocks);
    s.footer = footer(FieldKind::PartPages);
    s.restart_page_numbers = restart;
    s
}

fn contents_line(label: &str, anchor: &str) -> Block {
    para_in(vec![
        Inline::Text(format!("{label} page ")),
        Inline::PageRef(anchor.into()),
    ])
}

/// A contents page, then Tab 1 (2 pages), Tab 2 (3 pages, the detail on its third) and Tab 3
/// (1 page), each tab numbered from 1.
fn binder() -> Document {
    let mut contents = section(
        setup(300, 400, 30),
        vec![
            para("Example Co binder contents"),
            contents_line("Tab 1", "tab1_start"),
            contents_line("Tab 2 detail", "tab2_detail"),
            contents_line("Tab 3", "tab3_start"),
        ],
    );
    contents.footer = footer(FieldKind::PartPages);
    doc(vec![
        contents,
        tab("Tab 1", 2, Some(("tab1_start", 1)), true),
        tab("Tab 2", 3, Some(("tab2_detail", 3)), true),
        tab("Tab 3", 1, Some(("tab3_start", 1)), true),
    ])
}

// REQ: FOLIO-REQ-168
#[test]
fn each_part_footer_counts_its_own_pages() {
    let t = try_lay(&binder()).unwrap();
    let labels: Vec<u32> = t.pages.iter().map(|p| p.label).collect();
    assert_eq!(labels, [1, 1, 2, 1, 2, 3, 1]);
    let totals = [1, 2, 2, 3, 3, 3, 1];
    for (i, (l, n)) in labels.iter().zip(totals).enumerate() {
        assert!(
            joined(&t, i).contains(&format!("Page {l} of {n}")),
            "page {i}: {}",
            joined(&t, i)
        );
    }
}

// REQ: FOLIO-REQ-168
#[test]
fn an_empty_restarting_section_starts_no_part_so_no_page_n_of_less() {
    let a = tab("A", 2, None, false);
    let mut b = section(setup(300, 400, 30), Vec::new());
    b.restart_page_numbers = true;
    let c = tab("C", 2, None, false);
    let t = try_lay(&doc(vec![a, b, c])).unwrap();
    assert_eq!(t.pages.len(), 4);
    for i in 0..4 {
        assert!(
            joined(&t, i).contains(&format!("Page {} of 4", i + 1)),
            "page {i}: {}",
            joined(&t, i)
        );
    }
}

// REQ: FOLIO-REQ-168
#[test]
fn the_document_total_is_unchanged_beside_part_totals() {
    let mut d = binder();
    let tool_folio_ir::Body::Flow(secs) = &mut d.body else {
        panic!("flow");
    };
    secs[2].footer = footer(FieldKind::NumPages);
    let t = try_lay(&d).unwrap();
    assert!(joined(&t, 3).contains("Page 1 of 7"));
    assert!(joined(&t, 1).contains("Page 1 of 2"));
}

// REQ: FOLIO-REQ-168
#[test]
fn a_part_of_two_sections_counts_both_and_settles_on_two_digits() {
    let first = tab("Tab 1", 4, None, false);
    let second = tab("Tab 1 annex", 8, None, false);
    let t = try_lay(&doc(vec![first, second])).unwrap();
    assert_eq!(t.pages.len(), 12);
    assert!(joined(&t, 0).contains("Page 1 of 12"));
    assert!(joined(&t, 11).contains("Page 12 of 12"));
}

// REQ: FOLIO-REQ-169
#[test]
fn a_page_reference_shows_the_label_of_its_anchor_page() {
    let t = try_lay(&binder()).unwrap();
    let c = joined(&t, 0);
    assert!(c.contains("Tab 1 page 1"), "{c}");
    assert!(c.contains("Tab 2 detail page 3"), "{c}");
    assert!(c.contains("Tab 3 page 1"), "{c}");
}

// REQ: FOLIO-REQ-169
#[test]
fn a_page_reference_to_an_anchor_that_is_never_placed_is_invalid() {
    let d = doc(vec![section(
        setup(300, 400, 30),
        vec![contents_line("Tab 9", "nowhere")],
    )]);
    assert_eq!(
        try_lay(&d),
        Err(FolioError::Invalid("page reference to unknown anchor"))
    );
    let d = doc(vec![section(
        setup(300, 400, 30),
        vec![contents_line("Tab 9", "")],
    )]);
    assert_eq!(
        try_lay(&d),
        Err(FolioError::Invalid("page reference names no anchor"))
    );
}

// REQ: FOLIO-REQ-169
#[test]
fn a_page_reference_in_a_footer_and_later_in_the_body_resolves() {
    let mut s = tab("Tab 1", 3, Some(("tab1_end", 3)), false);
    s.footer = vec![para_in(vec![
        Inline::Text("Ends on ".into()),
        Inline::PageRef("tab1_end".into()),
    ])];
    let t = try_lay(&doc(vec![s])).unwrap();
    for i in 0..3 {
        assert!(joined(&t, i).contains("Ends on 3"), "page {i}");
    }
}

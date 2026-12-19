// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The coloured tab edge across writers, on the synthetic binder: each part steps its band down the
//! outer edge in its own colour. Layout places one band per page on the edge its position chooses
//! and changes nothing else; DOCX and HTML write the same bytes as without the band and report the
//! loss; the output is deterministic and pinned.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines
)]

mod fixtures;

use fixtures::binder::{binder_doc, binder_theme};
use fixtures::pts;
use tool_folio_codec::{sha256_hex, Level};
use tool_folio_core::{Ink, Limits};
use tool_folio_docx::render_docx_themed;
use tool_folio_html::{render_html_with_notes, RenderOptions as HtmlOptions};
use tool_folio_ir::{Body, Document, EdgeBand, EdgeSide};
use tool_folio_layout::{dump as layout_dump, layout, Fonts, Options, PageTree};
use tool_folio_pdf::{render_pdf, RenderOptions};

/// The binder with a band per part: 18 points on the outer edge, 50 high, 30, 90 and 150 points
/// down the page, red, green and blue.
fn tabbed() -> Document {
    let mut d = binder_doc();
    let Body::Flow(sections) = &mut d.body else {
        unreachable!()
    };
    let inks = [
        Ink::Rgb(204, 51, 51),
        Ink::Rgb(51, 153, 51),
        Ink::Rgb(51, 51, 204),
    ];
    for (i, (s, ink)) in sections.iter_mut().zip(inks).enumerate() {
        let i = i64::try_from(i).unwrap();
        s.edge_band = Some(EdgeBand {
            side: EdgeSide::Outer,
            width: pts(18),
            top: pts(30 + 60 * i),
            height: pts(50),
            ink,
        });
    }
    d
}

fn tree(d: &Document) -> PageTree {
    let fonts = Fonts::tinos(&Limits::default()).unwrap();
    layout(d, &fonts, &binder_theme(), &Options::default()).unwrap()
}

// REQ: FOLIO-REQ-175
#[test]
fn every_page_gets_its_parts_band_on_the_outer_edge_and_nothing_else_moves() {
    let with = tree(&tabbed());
    let without = tree(&binder_doc());
    assert_eq!(with.pages.len(), without.pages.len());
    assert!(with.pages.len() >= 4, "{}", with.pages.len());
    for (i, (p, q)) in with.pages.iter().zip(&without.pages).enumerate() {
        assert_eq!(p.items, q.items, "page {i}");
        assert_eq!(p.links, q.links, "page {i}");
        assert!(q.edge_band.is_none());
        let b = p.edge_band.unwrap();
        // The outer edge: right on the first, third ... page of the file, left on the others.
        if i % 2 == 0 {
            assert_eq!(b.right(), p.width, "page {i}");
        } else {
            assert_eq!(b.x(), tool_folio_core::Emu::ZERO, "page {i}");
        }
        assert_eq!(b.w(), pts(18));
        assert_eq!(b.h(), pts(50));
        let down = pts(30 + 60 * i64::try_from(p.section).unwrap());
        assert_eq!(b.top(), p.height.checked_sub(down).unwrap(), "page {i}");
        assert!(b.within(p.width, p.height));
        // Never over the text area.
        let c = p.content_box().unwrap();
        assert!(b.right() <= c.x || b.x() >= c.x.checked_add(c.w).unwrap());
    }
    assert_eq!(with.blocks, without.blocks);
    assert_eq!(with.dests, without.dests);
}

// REQ: FOLIO-REQ-178
#[test]
fn docx_and_html_write_the_same_bytes_as_without_the_band_and_say_so() {
    let docx = |d: &Document| {
        render_docx_themed(d, &binder_theme(), &Limits::default(), Level::Store).unwrap()
    };
    assert_eq!(docx(&tabbed()), docx(&binder_doc()));
    let (html, notes) =
        render_html_with_notes(&tabbed(), &binder_theme(), &HtmlOptions::default()).unwrap();
    let (plain, plain_notes) =
        render_html_with_notes(&binder_doc(), &binder_theme(), &HtmlOptions::default()).unwrap();
    assert_eq!(html, plain);
    let extra: Vec<_> = notes.iter().filter(|n| !plain_notes.contains(n)).collect();
    assert_eq!(extra.len(), 1, "{notes:?}");
    assert!(extra[0].contains("edge band"), "{extra:?}");
}

/// Digests of the tabbed binder, taken when the tab edge was added.
const PINNED_TAB: [(&str, &str); 3] = [
    (
        "layout-tinos",
        "fa1fa47367c46f61d4ec63efd597ae7e73dbb2f4eff8cfda314eee9fe7d89225",
    ),
    (
        "pdf-tinos-tagged",
        "25f0b4eccf07d7ef9dfd9b999d0a54b7edd8104bf981c1592f94e4686dc71db2",
    ),
    (
        "pdf-tinos-untagged",
        "090238863113e979029b9407a72f03ae78ec0ab592a998682e360f50ad02e041",
    ),
];

// REQ: FOLIO-REQ-177
#[test]
fn the_tabbed_binder_is_deterministic_and_pinned() {
    let fonts = Fonts::tinos(&Limits::default()).unwrap();
    let pdf = |tagged: bool| {
        let o = RenderOptions {
            tagged,
            ..RenderOptions::default()
        };
        render_pdf(&tabbed(), &fonts, &binder_theme(), &o).unwrap()
    };
    let got = [
        (
            "layout-tinos",
            sha256_hex(layout_dump(&tree(&tabbed())).as_bytes()),
        ),
        ("pdf-tinos-tagged", sha256_hex(&pdf(true))),
        ("pdf-tinos-untagged", sha256_hex(&pdf(false))),
    ];
    // Twice from scratch: the same bytes.
    assert_eq!(pdf(true), pdf(true));
    assert_eq!(layout_dump(&tree(&tabbed())), layout_dump(&tree(&tabbed())));
    for ((name, h), (pin_name, pin)) in got.iter().zip(PINNED_TAB.iter()) {
        assert_eq!(name, pin_name);
        assert_eq!(h, pin, "{name}");
    }
}

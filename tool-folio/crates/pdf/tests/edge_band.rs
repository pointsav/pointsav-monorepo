// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The coloured tab edge in the PDF writer: one filled rectangle per page in its own graphics
//! state, painted first, an `/Artifact` sequence in tagged output (never in the structure tree),
//! at the page edge its side chooses, RGB or gray under PDF/A and CMYK refused there. Synthetic
//! pages only.

#![allow(
    clippy::float_cmp,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines
)]

mod common;

use common::Pdf;
use tool_folio_core::{Emu, FolioError, Ink, Limits};
use tool_folio_ir::{
    Block, Body, Document, EdgeBand, EdgeSide, Inline, Meta, PageSetup, Pagination, Para, Section,
};
use tool_folio_layout::{Fonts, Theme};
use tool_folio_pdf::{render_pdf, PdfA, RenderOptions};

fn pts(n: i64) -> Emu {
    Emu::from_points(n).unwrap()
}

fn para(s: &str) -> Block {
    Block::Para(Para {
        role: String::new(),
        inlines: vec![Inline::Text(s.into())],
        pagination: Pagination::default(),
        align: None,
    })
}

fn page() -> PageSetup {
    PageSetup {
        width: pts(300),
        height: pts(200),
        margin: pts(20),
    }
}

fn band(side: EdgeSide, ink: Ink) -> EdgeBand {
    EdgeBand {
        side,
        width: pts(12),
        top: pts(30),
        height: pts(50),
        ink,
    }
}

/// `n` short paragraphs in one section (enough of them run over several pages).
fn doc(n: usize, band: Option<EdgeBand>) -> Document {
    let blocks = (0..n).map(|i| para(&format!("Part line {i}"))).collect();
    let mut s = Section::new(page(), blocks);
    s.edge_band = band;
    Document {
        meta: Meta {
            title: "Tab edge".into(),
            author: "Synthetic".into(),
            date: "2026-03-04".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![s]),
    }
}

fn opts(tagged: bool) -> RenderOptions {
    RenderOptions {
        tagged,
        ..RenderOptions::default()
    }
}

fn render(d: &Document, tagged: bool) -> Pdf {
    Pdf::parse(render_pdf(d, &Fonts::std14(), &Theme::standard(), &opts(tagged)).unwrap())
}

fn nums(line: &str) -> Vec<f64> {
    line.split_whitespace()
        .take(4)
        .map(|v| v.parse().unwrap())
        .collect()
}

// REQ: FOLIO-REQ-176
#[test]
fn the_band_is_a_filled_rectangle_in_its_own_graphics_state_painted_first() {
    let d = doc(1, Some(band(EdgeSide::Right, Ink::Rgb(204, 51, 51))));
    let pdf = render(&d, false);
    let c = pdf.content(pdf.pages()[0]);
    // Untagged: nothing but the band precedes the text, in exactly these operators.
    assert_eq!(
        &c[..5],
        ["q", "0.8 0.2 0.2 rg", "288 120 12 50 re", "f", "Q"]
    );
    // Right edge: x + w is the page width; top 30 below the top of the page, 50 high.
    let n = nums(&c[2]);
    assert_eq!(n[0] + n[2], 300.0);
    assert_eq!(n[1] + n[3], 200.0 - 30.0);
    // One rectangle, no stroke, no marked content without tags.
    assert_eq!(c.iter().filter(|l| l.ends_with(" re")).count(), 1);
    assert!(c.iter().all(|l| l != "S" && l != "B" && !l.ends_with(" w")));
    assert!(c.iter().all(|l| !l.contains("BMC") && !l.contains("BDC")));
}

// REQ: FOLIO-REQ-176
#[test]
fn in_a_tagged_file_the_band_is_an_artifact_outside_the_structure_tree() {
    let with = render(&doc(1, Some(band(EdgeSide::Right, Ink::Gray(64)))), true);
    let without = render(&doc(1, None), true);
    let c = with.content(with.pages()[0]);
    assert_eq!(
        &c[..7],
        [
            "/Artifact BMC",
            "q",
            "0.251 g",
            "288 120 12 50 re",
            "f",
            "Q",
            "EMC"
        ]
    );
    // The band has no MCID: the marked-content ids and the structure tree are those of the page
    // without a band.
    let mcids = |p: &Pdf| {
        p.content(p.pages()[0])
            .iter()
            .filter(|l| l.contains("/MCID"))
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(mcids(&with), mcids(&without));
    let root = |p: &Pdf| {
        let r = p.catalog().get("StructTreeRoot").unwrap().rf();
        p.body(r).to_vec()
    };
    assert_eq!(root(&with), root(&without));
    // Everything after the band is the page without it.
    let rest = without.content(without.pages()[0]);
    assert_eq!(&c[7..], &rest[..]);
}

// REQ: FOLIO-REQ-175, FOLIO-REQ-176
#[test]
fn an_outer_band_alternates_right_and_left_and_a_left_band_starts_at_zero() {
    let d = doc(40, Some(band(EdgeSide::Outer, Ink::Rgb(0, 102, 204))));
    let pdf = render(&d, false);
    let pages = pdf.pages();
    assert!(pages.len() >= 3, "{}", pages.len());
    for (i, p) in pages.iter().enumerate() {
        let c = pdf.content(*p);
        let re = c.iter().find(|l| l.ends_with(" re")).unwrap();
        let x = if i % 2 == 0 { "288" } else { "0" };
        assert_eq!(re, &format!("{x} 120 12 50 re"), "page {i}");
    }
    let left = render(&doc(1, Some(band(EdgeSide::Left, Ink::Gray(0)))), false);
    let c = left.content(left.pages()[0]);
    assert_eq!(c[2], "0 120 12 50 re");
}

// REQ: FOLIO-REQ-176
#[test]
fn under_pdfa_an_rgb_band_is_written_and_a_cmyk_band_is_refused() {
    let fonts = Fonts::tinos(&Limits::default()).unwrap();
    let a2b = RenderOptions {
        pdfa: Some(PdfA::A2b),
        ..RenderOptions::default()
    };
    let rgb = doc(1, Some(band(EdgeSide::Right, Ink::Rgb(204, 51, 51))));
    let bytes = render_pdf(&rgb, &fonts, &Theme::standard(), &a2b).unwrap();
    let pdf = Pdf::parse(bytes);
    let c = pdf.content(pdf.pages()[0]);
    assert_eq!(c[2], "0.8 0.2 0.2 rg");
    let cmyk = doc(1, Some(band(EdgeSide::Right, Ink::Cmyk(0, 255, 255, 0))));
    let r = render_pdf(&cmyk, &fonts, &Theme::standard(), &a2b);
    assert!(
        matches!(&r, Err(FolioError::Unsupported(m)) if m.contains("CMYK")),
        "{:?}",
        r.map(|b| b.len())
    );
    // Without PDF/A a CMYK band is written as DeviceCMYK.
    let plain = render_pdf(&cmyk, &fonts, &Theme::standard(), &RenderOptions::default()).unwrap();
    let pdf = Pdf::parse(plain);
    assert!(pdf.content(pdf.pages()[0]).iter().any(|l| l == "0 1 1 0 k"));
}

// REQ: FOLIO-REQ-177
#[test]
fn the_band_renders_to_the_same_bytes_every_time_and_a_document_without_one_is_unchanged() {
    let d = doc(40, Some(band(EdgeSide::Outer, Ink::Rgb(0, 102, 204))));
    for tagged in [true, false] {
        let a = render_pdf(&d, &Fonts::std14(), &Theme::standard(), &opts(tagged)).unwrap();
        let b = render_pdf(&d, &Fonts::std14(), &Theme::standard(), &opts(tagged)).unwrap();
        assert_eq!(a, b);
    }
    // A band-free document has no rectangle and no artifact sequence for one.
    let plain = render(&doc(1, None), true);
    let c = plain.content(plain.pages()[0]);
    assert!(c.iter().all(|l| !l.ends_with(" re")));
    assert_ne!(c[0], "/Artifact BMC");
}

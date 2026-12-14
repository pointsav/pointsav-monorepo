// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Paragraph boxes in the PDF writer (F5.12): a stroked rectangle as an artifact, black only for the
//! formal theme, no fill, nothing for a document without a box, per-side margins in the media box offsets.

#![allow(
    clippy::float_cmp,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines
)]

mod common;

use common::Pdf;
use tool_folio_core::Emu;
use tool_folio_ir::{
    Block, Body, Document, Inline, Margins, Meta, PageSetup, Pagination, Para, Section,
};
use tool_folio_layout::{Fonts, ParaStyle, RoleStyle, Theme};
use tool_folio_pdf::{render_pdf, RenderOptions};

fn pts(n: i64) -> Emu {
    Emu::from_points(n).unwrap()
}

fn doc(margins: Option<Margins>, blocks: Vec<Block>) -> Document {
    let mut s = Section::new(
        PageSetup {
            width: pts(300),
            height: pts(200),
            margin: pts(20),
        },
        blocks,
    );
    s.margins = margins;
    Document {
        meta: Meta {
            title: "Box".into(),
            author: "Synthetic".into(),
            date: "2026-03-04".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![s]),
    }
}

fn para(role: &str, s: &str) -> Block {
    Block::Para(Para {
        role: role.into(),
        inlines: vec![Inline::Text(s.into())],
        pagination: Pagination::default(),
        align: None,
    })
}

fn theme() -> Theme {
    let mut t = Theme::formal();
    t.roles.insert(
        "boxed".into(),
        RoleStyle {
            para: ParaStyle {
                boxed: true,
                ..ParaStyle::default()
            },
            ..RoleStyle::default()
        },
    );
    t
}

fn render(d: &Document, t: &Theme, tagged: bool) -> Pdf {
    let opts = RenderOptions {
        tagged,
        ..RenderOptions::default()
    };
    Pdf::parse(render_pdf(d, &Fonts::std14(), t, &opts).unwrap())
}

// REQ: FOLIO-REQ-137
#[test]
fn a_box_is_one_stroked_rectangle_in_black_and_nothing_is_filled() {
    let d = doc(None, vec![para("boxed", "Alpha"), para("", "Beta")]);
    let pdf = render(&d, &theme(), false);
    let page = pdf.pages()[0];
    let c = pdf.content(page);
    let at = c.iter().position(|l| l.ends_with(" re")).unwrap();
    assert_eq!(c.iter().filter(|l| l.ends_with(" re")).count(), 1, "{c:?}");
    // q, stroke colour, line width, the rectangle, S, Q: a stroke in its own graphics state.
    assert_eq!(c[at - 3], "q");
    assert_eq!(c[at - 2], "0 G");
    assert_eq!(c[at - 1], "0.5 w");
    assert_eq!(c[at + 1], "S");
    assert_eq!(c[at + 2], "Q");
    // The rectangle: 0.25 pt in from the text area on every side (half the 0.5 pt rule).
    let nums: Vec<f64> = c[at]
        .split_whitespace()
        .take(4)
        .map(|n| n.parse().unwrap())
        .collect();
    assert_eq!(nums[0], 20.25);
    assert_eq!(nums[2], 259.5);
    // The formal page has black text and no fill, no colour other than gray 0, no other rectangle.
    for l in &c {
        assert!(l != "f" && l != "B" && l != "f*", "{l}");
        assert!(
            !(l.ends_with(" rg") || l.ends_with(" RG") || l.ends_with(" k")),
            "{l}"
        );
    }
    for l in c.iter().filter(|l| l.ends_with(" g") || l.ends_with(" G")) {
        assert!(l == "0 g" || l == "0 G", "{l}");
    }
}

// REQ: FOLIO-REQ-137
#[test]
fn in_a_tagged_file_the_box_is_an_artifact_and_the_text_stays_tagged() {
    let d = doc(None, vec![para("boxed", "Alpha")]);
    let pdf = render(&d, &theme(), true);
    let c = pdf.content(pdf.pages()[0]);
    let at = c.iter().position(|l| l.ends_with(" re")).unwrap();
    let open = c[..at]
        .iter()
        .rposition(|l| l.contains("BMC") || l.contains("BDC"))
        .unwrap();
    assert!(c[open].contains("/Artifact"), "{}", c[open]);
    assert!(c[at..].iter().any(|l| l == "EMC"));
    assert!(
        c.iter().any(|l| l.contains("/P <<") || l.contains("/P ")),
        "{c:?}"
    );
}

// REQ: FOLIO-REQ-137
#[test]
fn a_document_without_a_box_has_no_rectangle_even_with_a_boxed_role_in_the_theme() {
    let d = doc(None, vec![para("", "Alpha")]);
    let with = render(&d, &theme(), true);
    let without = render(&d, &Theme::formal(), true);
    assert!(with
        .content(with.pages()[0])
        .iter()
        .all(|l| !l.ends_with(" re")));
    assert_eq!(with.bytes, without.bytes, "the same bytes");
}

// REQ: FOLIO-REQ-141
#[test]
fn per_side_margins_move_the_text_and_the_box_in_the_page() {
    let m = Margins {
        top: pts(10),
        right: pts(30),
        bottom: pts(50),
        left: pts(70),
    };
    let d = doc(Some(m), vec![para("boxed", "Alpha")]);
    let pdf = render(&d, &theme(), false);
    let c = pdf.content(pdf.pages()[0]);
    let re = c.iter().find(|l| l.ends_with(" re")).unwrap();
    let n: Vec<f64> = re
        .split_whitespace()
        .take(4)
        .map(|v| v.parse().unwrap())
        .collect();
    // Left edge 70 pt (plus a quarter of the rule), width 300 - 70 - 30 less the rule; top edge 10 pt down.
    assert_eq!(n[0], 70.25);
    assert_eq!(n[2], 199.5);
    assert!((n[1] + n[3] + 0.25 - (200.0 - 10.0)).abs() < 1e-9, "{n:?}");
}

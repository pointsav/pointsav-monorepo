// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The coloured tab edge in the IR: `Section::edge_band` is optional, bounded by the page and by the
//! margin it sits in, shows in the dump and the feature list only when set, can be set for the whole
//! document, and is native in PDF, degraded with a note in DOCX and HTML, rejected for sheets.

#![allow(clippy::unwrap_used, clippy::arithmetic_side_effects)]

use tool_folio_core::{Emu, FolioError, Ink, Limits};
use tool_folio_ir::{
    check_target, dump, features, support, validate, Block, Body, Document, EdgeBand, EdgeSide,
    Feature, Inline, Margins, Meta, PageSetup, Pagination, Para, Section, Support, Target,
};

fn pts(n: i64) -> Emu {
    Emu::from_points(n).unwrap()
}

fn doc(sections: Vec<Section>) -> Document {
    Document {
        meta: Meta {
            title: "T".into(),
            author: "A".into(),
            date: "2026-01-01".into(),
            lang: "en".into(),
        },
        body: Body::Flow(sections),
    }
}

fn section() -> Section {
    Section::new(
        PageSetup {
            width: pts(400),
            height: pts(300),
            margin: pts(36),
        },
        vec![Block::Para(Para {
            role: String::new(),
            inlines: vec![Inline::Text("x".into())],
            pagination: Pagination::default(),
            align: None,
        })],
    )
}

fn band(side: EdgeSide, width: i64, top: i64, height: i64) -> EdgeBand {
    EdgeBand {
        side,
        width: pts(width),
        top: pts(top),
        height: pts(height),
        ink: Ink::Rgb(10, 20, 30),
    }
}

fn check(s: Section) -> Result<(), FolioError> {
    validate(&doc(vec![s]), &Limits::default())
}

fn invalid(r: Result<(), FolioError>, why: &str) {
    assert!(
        matches!(&r, Err(FolioError::Invalid(m)) if m.contains(why)),
        "{r:?}"
    );
}

// REQ: FOLIO-REQ-174
#[test]
fn a_band_inside_the_margin_and_the_page_validates() {
    for side in [EdgeSide::Right, EdgeSide::Left, EdgeSide::Outer] {
        check(section().with_edge_band(band(side, 12, 30, 50))).unwrap();
        // As wide as the margin, as high as the page.
        check(section().with_edge_band(band(side, 36, 0, 300))).unwrap();
    }
}

// REQ: FOLIO-REQ-174
#[test]
fn a_band_off_the_page_empty_or_over_the_text_is_refused() {
    let s = || section();
    invalid(
        check(s().with_edge_band(band(EdgeSide::Right, 0, 0, 10))),
        "size",
    );
    invalid(
        check(s().with_edge_band(band(EdgeSide::Right, 10, 0, 0))),
        "size",
    );
    invalid(
        check(s().with_edge_band(band(EdgeSide::Right, -1, 0, 10))),
        "size",
    );
    invalid(
        check(s().with_edge_band(band(EdgeSide::Right, 10, -1, 10))),
        "size",
    );
    invalid(
        check(s().with_edge_band(band(EdgeSide::Right, 10, 260, 41))),
        "off the page",
    );
    invalid(
        check(s().with_edge_band(band(EdgeSide::Right, 37, 0, 10))),
        "wider than the margin",
    );
    // The margin of the band's own side counts; the outer edge needs room on both sides.
    let m = Margins {
        top: pts(36),
        right: pts(20),
        bottom: pts(36),
        left: pts(60),
    };
    check(
        s().with_margins(m)
            .with_edge_band(band(EdgeSide::Left, 50, 0, 10)),
    )
    .unwrap();
    invalid(
        check(
            s().with_margins(m)
                .with_edge_band(band(EdgeSide::Right, 21, 0, 10)),
        ),
        "wider than the margin",
    );
    invalid(
        check(
            s().with_margins(m)
                .with_edge_band(band(EdgeSide::Outer, 21, 0, 10)),
        ),
        "wider than the margin",
    );
    check(
        s().with_margins(m)
            .with_edge_band(band(EdgeSide::Outer, 20, 0, 10)),
    )
    .unwrap();
}

// REQ: FOLIO-REQ-174
#[test]
fn the_dump_and_the_feature_list_name_the_band_only_when_set() {
    let plain = doc(vec![section()]);
    assert!(!dump(&plain).contains("edge_band"));
    assert!(!features(&plain).contains(&Feature::EdgeBand));
    let set = doc(vec![section().with_edge_band(band(
        EdgeSide::Outer,
        12,
        30,
        50,
    ))]);
    let d = dump(&set);
    let want = format!(
        "edge_band side=Outer width={} top={} height={} ink=rgb:10,20,30",
        pts(12).raw(),
        pts(30).raw(),
        pts(50).raw()
    );
    assert!(d.contains(&want), "{d}");
    assert!(features(&set).contains(&Feature::EdgeBand));
    let without: Vec<&str> = d.lines().filter(|l| !l.contains("edge_band")).collect();
    assert_eq!(without.join("\n") + "\n", dump(&plain));
}

// REQ: FOLIO-REQ-174
#[test]
fn a_document_wide_band_fills_every_section_that_has_none_of_its_own() {
    let own = band(EdgeSide::Right, 12, 0, 40);
    let all = band(EdgeSide::Outer, 10, 50, 40);
    let d = doc(vec![section(), section().with_edge_band(own), section()]).with_edge_band(all);
    let Body::Flow(s) = &d.body else {
        unreachable!()
    };
    assert_eq!(s[0].edge_band, Some(all));
    assert_eq!(s[1].edge_band, Some(own));
    assert_eq!(s[2].edge_band, Some(all));
    validate(&d, &Limits::default()).unwrap();
}

// REQ: FOLIO-REQ-178
#[test]
fn the_band_is_native_in_pdf_degraded_in_docx_and_html_and_rejected_for_sheets() {
    let d = doc(vec![section().with_edge_band(band(
        EdgeSide::Right,
        12,
        30,
        50,
    ))]);
    assert_eq!(support(Feature::EdgeBand, Target::Pdf), Support::Native);
    assert_eq!(check_target(&d, Target::Pdf).unwrap(), Vec::<&str>::new());
    for t in [Target::Docx, Target::Html] {
        assert!(
            matches!(support(Feature::EdgeBand, t), Support::Degraded(_)),
            "{t:?}"
        );
        let notes = check_target(&d, t).unwrap();
        assert_eq!(notes.len(), 1, "{t:?}: {notes:?}");
        assert!(notes[0].contains("edge band"), "{notes:?}");
    }
    for t in [Target::Xlsx, Target::Csv] {
        assert!(matches!(
            support(Feature::EdgeBand, t),
            Support::Rejected(_)
        ));
    }
}

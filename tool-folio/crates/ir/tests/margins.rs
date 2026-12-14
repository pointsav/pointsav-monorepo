// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Per-side page margins in the IR (F5.12): the override is optional and leaves a document that does not use
//! it as it was, is bounded, leaves a minimum text area, shows in the dump and in the feature list only when
//! set, and is a native feature of the flow writers.

#![allow(clippy::unwrap_used, clippy::arithmetic_side_effects)]

use tool_folio_core::{Emu, FolioError, Limits};
use tool_folio_ir::{
    check_target, dump, features, support, validate, Block, Body, Document, Feature, Inline,
    Margins, Meta, PageSetup, Pagination, Para, Section, Support, Target, MIN_TEXT_POINTS,
};

fn pts(n: i64) -> Emu {
    Emu::from_points(n).unwrap()
}

fn doc(section: Section) -> Document {
    Document {
        meta: Meta {
            title: "T".into(),
            author: "A".into(),
            date: "2026-01-01".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![section]),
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

fn sides(top: i64, right: i64, bottom: i64, left: i64) -> Margins {
    Margins {
        top: pts(top),
        right: pts(right),
        bottom: pts(bottom),
        left: pts(left),
    }
}

fn check(m: Margins) -> Result<(), FolioError> {
    validate(&doc(section().with_margins(m)), &Limits::default())
}

// REQ: FOLIO-REQ-140
#[test]
fn the_margins_in_force_are_the_override_or_the_uniform_margin() {
    let s = section();
    assert_eq!(s.margins(), Margins::uniform(pts(36)));
    assert!(s.margins().is_uniform());
    assert_eq!(s.margins, None, "a section starts with no override");
    let s = s.with_margins(sides(30, 24, 40, 60));
    assert_eq!(s.margins(), sides(30, 24, 40, 60));
    assert!(!s.margins().is_uniform());
    assert_eq!(s.page.margin, pts(36), "the single margin field is kept");
    let m = s.margins();
    assert_eq!(m.text_width(s.page.width).unwrap(), pts(400 - 24 - 60));
    assert_eq!(m.text_height(s.page.height).unwrap(), pts(300 - 30 - 40));
}

// REQ: FOLIO-REQ-140
#[test]
fn per_side_margins_are_bounded_and_leave_a_minimum_text_area() {
    assert_eq!(check(sides(30, 24, 40, 60)), Ok(()));
    assert_eq!(
        check(sides(0, 0, 0, 0)),
        Ok(()),
        "no margin at all is allowed"
    );
    // The text area is exactly the minimum: allowed; one EMU less: refused.
    let min = MIN_TEXT_POINTS;
    assert_eq!(check(sides(30, 24, 300 - 30 - min, 400 - 24 - min)), Ok(()));
    let mut tight = sides(30, 24, 300 - 30 - min, 400 - 24 - min);
    tight.left = Emu::from_raw(tight.left.raw() + 1);
    assert!(matches!(check(tight), Err(FolioError::Invalid(_))));
    let mut tight = sides(30, 24, 300 - 30 - min, 400 - 24 - min);
    tight.bottom = Emu::from_raw(tight.bottom.raw() + 1);
    assert!(matches!(check(tight), Err(FolioError::Invalid(_))));
    // A negative side, a side wider than the page and sides that overflow are errors, not panics.
    for m in [
        Margins {
            top: Emu::from_raw(-1),
            ..Margins::uniform(pts(10))
        },
        Margins {
            left: pts(1000),
            ..Margins::uniform(pts(10))
        },
        Margins {
            left: Emu::from_raw(i64::MAX),
            right: Emu::from_raw(i64::MAX),
            ..Margins::uniform(pts(10))
        },
        Margins::uniform(pts(200)),
    ] {
        assert!(check(m).is_err(), "{m:?}");
    }
    // The uniform margin of the setup is not checked once the override replaces it.
    let mut s = section().with_margins(sides(30, 24, 40, 60));
    s.page.margin = pts(1000);
    assert_eq!(validate(&doc(s), &Limits::default()), Ok(()));
    // Without an override it is checked as before.
    let mut s = section();
    s.page.margin = pts(1000);
    assert!(validate(&doc(s), &Limits::default()).is_err());
}

// REQ: FOLIO-REQ-140
#[test]
fn the_dump_and_the_feature_list_name_side_margins_only_when_set() {
    let plain = doc(section());
    assert!(!dump(&plain).contains("margins"));
    assert!(!features(&plain).contains(&Feature::SideMargins));
    let set = doc(section().with_margins(sides(30, 24, 40, 60)));
    let d = dump(&set);
    let want = format!(
        "margins top={} right={} bottom={} left={}",
        pts(30).raw(),
        pts(24).raw(),
        pts(40).raw(),
        pts(60).raw()
    );
    assert!(d.contains(&want), "{d}");
    assert!(features(&set).contains(&Feature::SideMargins));
    // Every other line of the dump is as it was.
    let without: Vec<&str> = d.lines().filter(|l| !l.contains("margins top=")).collect();
    assert_eq!(without.join("\n") + "\n", dump(&plain));
}

// REQ: FOLIO-REQ-139
#[test]
fn side_margins_and_paragraph_boxes_are_native_in_the_flow_writers_and_not_a_sheet_feature() {
    for t in [Target::Pdf, Target::Docx, Target::Html] {
        assert_eq!(support(Feature::SideMargins, t), Support::Native, "{t:?}");
        assert_eq!(support(Feature::ParaBox, t), Support::Native, "{t:?}");
        let notes = check_target(&doc(section().with_margins(sides(30, 24, 40, 60))), t).unwrap();
        assert!(notes.is_empty(), "{t:?}: {notes:?}");
    }
    for t in [Target::Xlsx, Target::Csv] {
        assert!(matches!(
            support(Feature::SideMargins, t),
            Support::Rejected(_)
        ));
        assert!(matches!(support(Feature::ParaBox, t), Support::Rejected(_)));
    }
}

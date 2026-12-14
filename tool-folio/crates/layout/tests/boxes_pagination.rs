// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Pagination of paragraph boxes (F5.12, review 14): a box that exactly fits the page body and one a point
//! short of it, widow and orphan control for each paragraph of a merged box, keep rules across a box, and
//! the height of a box in a header and a footer. Most tests sweep the page height one point at a time, so a
//! change to a fitting rule shows at the height where it matters.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    clippy::many_single_char_names,
    clippy::panic
)]

mod common;

use std::collections::BTreeMap;

use common::{check_invariants, doc, pts, section, setup, text};
use tool_folio_core::{Emu, FolioError};
use tool_folio_ir::{Block, Document, PageSetup, Pagination, Para, Section};
use tool_folio_layout::{
    layout, Fonts, Item, ItemKind, Options, PageTree, ParaStyle, RoleStyle, Theme,
};

const WEIGHT: i64 = 6350;
/// Distance from a box edge to the text: the weight and four points.
const INSET: i64 = WEIGHT + 4 * 12700;
const PT: i64 = 12700;

fn theme() -> Theme {
    let mut t = Theme::formal();
    let role = |boxed: bool, keep_lines: bool| RoleStyle {
        para: ParaStyle {
            boxed,
            keep_lines,
            space_after: Some(pts(4)),
            ..ParaStyle::default()
        },
        ..RoleStyle::default()
    };
    t.roles.insert("boxed".into(), role(true, false));
    t.roles.insert("kept".into(), role(true, true));
    t.roles.insert("plain".into(), role(false, false));
    t
}

fn lay(d: &Document) -> PageTree {
    layout(d, &Fonts::std14(), &theme(), &Options::default()).unwrap()
}

fn para_of(role: &str, s: &str, p: Pagination) -> Block {
    Block::Para(Para {
        role: role.into(),
        inlines: text(s),
        pagination: p,
        align: None,
    })
}

fn plain(role: &str, s: &str) -> Block {
    para_of(role, s, Pagination::default())
}

/// `n` words each too wide to share a line in a 130 pt text area: `n` lines.
fn lines(n: usize) -> String {
    vec!["mmmmmmmmmm"; n].join(" ")
}

fn page_of(h: Emu) -> PageSetup {
    PageSetup {
        width: pts(160),
        height: h,
        margin: pts(10),
    }
}

/// Text lines per (page, block).
fn counts(t: &PageTree) -> BTreeMap<(usize, u32), usize> {
    let mut m = BTreeMap::new();
    for (pi, p) in t.pages.iter().enumerate() {
        for it in &p.items {
            if matches!(it.kind, ItemKind::Text(_)) {
                *m.entry((pi, it.node.path()[2])).or_insert(0) += 1;
            }
        }
    }
    m
}

fn pages_of(t: &PageTree, block: u32) -> Vec<usize> {
    counts(t)
        .keys()
        .filter(|(_, b)| *b == block)
        .map(|(p, _)| *p)
        .collect()
}

/// The height of one line of the body text.
fn line_height() -> i64 {
    let d = doc(vec![section(
        setup(300, 400, 20),
        vec![plain("plain", "One"), plain("plain", "Two")],
    )]);
    let t = lay(&d);
    let y = |s: &str| -> i64 {
        t.pages[0]
            .items
            .iter()
            .find(|i| matches!(&i.kind, ItemKind::Text(x) if x.text == s))
            .unwrap()
            .y
            .raw()
    };
    y("One") - y("Two") - 4 * PT
}

fn rect_of(t: &PageTree, page: usize) -> &Item {
    t.pages[page]
        .items
        .iter()
        .find(|i| matches!(i.kind, ItemKind::Rect(_)))
        .unwrap()
}

// REQ: FOLIO-REQ-135
#[test]
fn a_box_that_exactly_fits_the_page_body_is_laid_out_and_one_point_short_is_a_clear_error() {
    let l = line_height();
    let body = l + 2 * INSET;
    let at = |body: i64| {
        let d = doc(vec![section(
            page_of(Emu::from_raw(body + 20 * PT)),
            vec![plain("boxed", "Alpha")],
        )]);
        layout(&d, &Fonts::std14(), &theme(), &Options::default())
    };
    let t = at(body).unwrap();
    check_invariants(&t);
    assert_eq!(t.pages.len(), 1);
    // The rectangle fills the body exactly: its outer bottom edge is on the bottom margin.
    let r = rect_of(&t, 0);
    assert_eq!(r.y.raw() - WEIGHT / 2, 10 * PT);
    // A point short: the box and its padding cannot be placed, and the error says so.
    assert_eq!(
        at(body - PT),
        Err(FolioError::Invalid(
            "a paragraph box with its padding is taller than the page body"
        ))
    );
    // Two lines on a body that holds one line and its padding: cut after the first line is not possible
    // either (a box needs a line and its padding on each page), so a page with room for one line takes it.
    let two = doc(vec![section(
        page_of(Emu::from_raw(body + 20 * PT)),
        vec![plain("boxed", &lines(2))],
    )]);
    let t = layout(&two, &Fonts::std14(), &theme(), &Options::default()).unwrap();
    check_invariants(&t);
    assert_eq!(t.pages.len(), 2, "one boxed line on each page");
}

// REQ: FOLIO-REQ-135
#[test]
fn a_line_that_fits_the_body_unboxed_but_not_with_its_padding_is_invalid_not_unsupported() {
    let mut t = theme();
    for r in ["boxed", "plain"] {
        t.roles.get_mut(r).unwrap().size = Some(pts(30));
    }
    let d = |role: &str| doc(vec![section(setup(300, 60, 12), vec![plain(role, "Big")])]);
    assert!(layout(&d("plain"), &Fonts::std14(), &t, &Options::default()).is_ok());
    assert!(matches!(
        layout(&d("boxed"), &Fonts::std14(), &t, &Options::default()),
        Err(FolioError::Invalid(_))
    ));
}

// REQ: FOLIO-REQ-136
#[test]
fn each_paragraph_of_a_merged_box_keeps_its_own_widow_and_orphan_control() {
    let wo = Pagination {
        widow_orphan: true,
        ..Pagination::default()
    };
    let (mut split_a, mut split_b, mut laid) = (0, 0, 0);
    // Heights from 70 pt up: a smaller page cannot hold two lines and the padding on each side of a cut.
    for h in 70..=170 {
        let d = doc(vec![section(
            page_of(pts(h)),
            vec![
                para_of("boxed", &lines(5), wo),
                para_of("boxed", &lines(4), wo),
            ],
        )]);
        let Ok(t) = layout(&d, &Fonts::std14(), &theme(), &Options::default()) else {
            continue;
        };
        laid += 1;
        check_invariants(&t);
        let c = counts(&t);
        for ((p, b), n) in &c {
            assert!(
                *n != 1,
                "height {h}: one line of paragraph {b} alone on page {p}: {c:?}"
            );
        }
        split_a += usize::from(pages_of(&t, 0).len() > 1);
        split_b += usize::from(pages_of(&t, 1).len() > 1);
    }
    assert!(laid > 90, "{laid}");
    assert!(
        split_a > 10 && split_b > 10,
        "{split_a} {split_b}: both paragraphs get cut"
    );
}

// REQ: FOLIO-REQ-136
#[test]
fn a_paragraph_without_widow_control_may_leave_one_line_beside_one_with_it() {
    // Control is per paragraph: the first paragraph has none and the second has, so a cut inside the first
    // may leave a single line while the second never does.
    let wo = Pagination {
        widow_orphan: true,
        ..Pagination::default()
    };
    let (mut lone_a, mut lone_b) = (0, 0);
    for h in 70..=170 {
        let d = doc(vec![section(
            page_of(pts(h)),
            vec![
                para_of("boxed", &lines(5), Pagination::default()),
                para_of("boxed", &lines(4), wo),
            ],
        )]);
        let Ok(t) = layout(&d, &Fonts::std14(), &theme(), &Options::default()) else {
            continue;
        };
        for ((_, b), n) in counts(&t) {
            if n == 1 {
                if b == 0 {
                    lone_a += 1;
                } else {
                    lone_b += 1;
                }
            }
        }
    }
    assert!(lone_a > 0, "the first paragraph is cut without a minimum");
    assert_eq!(lone_b, 0, "the second keeps its two lines");
}

// REQ: FOLIO-REQ-136
#[test]
fn a_box_with_keep_with_next_inside_it_stays_on_one_page_and_a_chain_follows_its_next_block() {
    let kwn = Pagination {
        keep_with_next: true,
        ..Pagination::default()
    };
    let (mut moved, mut moved_after) = (0, 0);
    for h in 100..=300 {
        let filler: Vec<Block> = (0..4)
            .map(|i| plain("plain", &format!("filler {i}")))
            .collect();
        // Inside the box: the first paragraph keeps with the second.
        let mut blocks = filler.clone();
        blocks.push(para_of("boxed", "Alpha", kwn));
        blocks.push(plain("boxed", "Beta"));
        let t = lay(&doc(vec![section(page_of(pts(h)), blocks)]));
        check_invariants(&t);
        let (a, b) = (pages_of(&t, 4), pages_of(&t, 5));
        assert_eq!(
            a, b,
            "height {h}: the two paragraphs of the box are on one page"
        );
        moved += usize::from(a != [0]);
        // After the box: the last paragraph keeps with the plain paragraph that follows.
        let mut blocks = filler;
        blocks.push(plain("boxed", "Alpha"));
        blocks.push(para_of("boxed", "Beta", kwn));
        blocks.push(plain("plain", "After"));
        let t = lay(&doc(vec![section(page_of(pts(h)), blocks)]));
        check_invariants(&t);
        assert_eq!(
            pages_of(&t, 5),
            pages_of(&t, 6),
            "height {h}: the box and the paragraph it keeps with"
        );
        moved_after += usize::from(pages_of(&t, 6) != [0]);
    }
    assert!(
        moved > 5 && moved_after > 5,
        "{moved} {moved_after}: some heights move the box"
    );
}

// REQ: FOLIO-REQ-136
#[test]
fn a_box_with_a_paragraph_that_keeps_its_lines_together_is_never_cut() {
    let mut cut_plain = 0;
    for h in 100..=300 {
        let filler: Vec<Block> = (0..3)
            .map(|i| plain("plain", &format!("filler {i}")))
            .collect();
        // The second paragraph keeps its lines together, so the whole box does.
        let mut blocks = filler.clone();
        blocks.push(plain("boxed", &lines(2)));
        blocks.push(plain("kept", &lines(2)));
        let t = lay(&doc(vec![section(page_of(pts(h)), blocks)]));
        check_invariants(&t);
        let used: std::collections::BTreeSet<usize> = counts(&t)
            .keys()
            .filter(|(_, b)| *b >= 3)
            .map(|(p, _)| *p)
            .collect();
        assert_eq!(
            used.len(),
            1,
            "height {h}: one page for the whole box: {used:?}"
        );
        // The same box without the keep rule is cut at some of these heights.
        let mut blocks = filler;
        blocks.push(plain("boxed", &lines(2)));
        blocks.push(plain("boxed", &lines(2)));
        let t = lay(&doc(vec![section(page_of(pts(h)), blocks)]));
        let free: std::collections::BTreeSet<usize> = counts(&t)
            .keys()
            .filter(|(_, b)| *b >= 3)
            .map(|(p, _)| *p)
            .collect();
        cut_plain += usize::from(free.len() > 1);
    }
    assert!(cut_plain > 0, "without the rule the box is cut");
}

fn header_footer_doc(role: &str, header: bool, footer: bool) -> Document {
    let mut s: Section = section(setup(300, 400, 20), vec![plain("plain", "body")]);
    if header {
        s.header = vec![plain(role, "head")];
    }
    if footer {
        s.footer = vec![plain(role, "foot")];
    }
    doc(vec![s])
}

fn baseline(t: &PageTree, s: &str) -> i64 {
    t.pages[0]
        .items
        .iter()
        .find(|i| matches!(&i.kind, ItemKind::Text(x) if x.text == s))
        .unwrap()
        .y
        .raw()
}

// REQ: FOLIO-REQ-136
#[test]
fn the_rectangle_of_a_box_in_a_header_or_footer_is_as_high_as_the_space_it_takes() {
    let gap = Theme::formal().chrome_gap.raw();
    let none = lay(&header_footer_doc("plain", false, false));
    let plain_head = lay(&header_footer_doc("plain", true, false));
    let boxed_head = lay(&header_footer_doc("boxed", true, false));
    // The header takes its lines, the gap, and for a box its two insets: the body moves down by that.
    let line = baseline(&none, "body") - baseline(&plain_head, "body") - gap;
    assert_eq!(
        baseline(&plain_head, "body") - baseline(&boxed_head, "body"),
        2 * INSET
    );
    // The rectangle is as high as that space, less the gap: its stroke edges are on the box edges.
    let r = rect_of(&boxed_head, 0);
    let ItemKind::Rect(rect) = &r.kind else {
        panic!()
    };
    assert_eq!(rect.h.raw() + WEIGHT, line + 2 * INSET, "header rectangle");
    assert_eq!(
        r.y.raw() + rect.h.raw() + WEIGHT / 2,
        400 * PT - 20 * PT,
        "top edge on the top margin"
    );
    // The footer sits on the bottom margin: the outer bottom edge of its rectangle is the margin.
    let boxed_foot = lay(&header_footer_doc("boxed", false, true));
    let r = rect_of(&boxed_foot, 0);
    let ItemKind::Rect(rect) = &r.kind else {
        panic!()
    };
    assert_eq!(r.y.raw() - WEIGHT / 2, 20 * PT, "footer rectangle bottom");
    assert_eq!(
        r.y.raw() + rect.h.raw() + WEIGHT / 2,
        20 * PT + line + 2 * INSET,
        "footer rectangle top: a line and two insets above the margin"
    );
    check_invariants(&boxed_head);
    check_invariants(&boxed_foot);
}

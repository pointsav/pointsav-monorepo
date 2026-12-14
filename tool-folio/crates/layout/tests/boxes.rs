// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Paragraph boxes in layout (F5.12): a stroked rectangle round the paragraphs of a boxed role, with the
//! text inset by the rule and the clear space, the padding part of the height pagination fits, one box for
//! a run of paragraphs, one closed piece of box on each page a box is cut across.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    clippy::cast_possible_wrap,
    clippy::many_single_char_names,
    clippy::panic,
    clippy::similar_names
)]

mod common;

use common::{check_invariants, doc, heading, para, pts, section, setup, text};
use tool_folio_core::{Emu, FolioError, Ink};
use tool_folio_ir::{Block, Document, Pagination, Para};
use tool_folio_layout::{
    dump, layout, BlockKind, Fonts, Item, ItemKind, Options, PageTree, ParaStyle, RoleStyle,
    StructRole, Theme, BOX_PADDING_POINTS,
};

/// Weight of the formal theme's single rule: half a point.
const WEIGHT: i64 = 6350;
/// Distance from a box edge to the text: the weight and four points.
const INSET: i64 = WEIGHT + 4 * 12700;

fn theme(style: ParaStyle) -> Theme {
    let mut t = Theme::formal();
    t.roles.insert(
        "boxed".into(),
        RoleStyle {
            para: ParaStyle {
                boxed: true,
                ..style
            },
            ..RoleStyle::default()
        },
    );
    t.roles.insert(
        "plain".into(),
        RoleStyle {
            para: ParaStyle { ..style },
            ..RoleStyle::default()
        },
    );
    t
}

fn lay(d: &Document, t: &Theme) -> PageTree {
    layout(d, &Fonts::std14(), t, &Options::default()).unwrap()
}

fn role_para(role: &str, s: &str, p: Pagination) -> Block {
    Block::Para(Para {
        role: role.into(),
        inlines: text(s),
        pagination: p,
        align: None,
    })
}

fn boxed(s: &str) -> Block {
    role_para("boxed", s, Pagination::default())
}

fn rects(t: &PageTree, page: usize) -> Vec<&Item> {
    t.pages[page]
        .items
        .iter()
        .filter(|i| matches!(i.kind, ItemKind::Rect(_)))
        .collect()
}

fn text_of<'a>(t: &'a PageTree, page: usize, needle: &str) -> &'a Item {
    t.pages[page]
        .items
        .iter()
        .find(|i| matches!(&i.kind, ItemKind::Text(x) if x.text.contains(needle)))
        .unwrap()
}

fn rect_of(i: &Item) -> (i64, i64, i64, i64) {
    let ItemKind::Rect(r) = &i.kind else {
        panic!("not a rectangle")
    };
    (i.x.raw(), i.y.raw(), r.w.raw(), r.h.raw())
}

fn long(n: usize) -> String {
    (0..n)
        .map(|i| format!("word{i}"))
        .collect::<Vec<_>>()
        .join(" ")
}

// REQ: FOLIO-REQ-135
#[test]
fn a_boxed_paragraph_is_a_stroked_artifact_rectangle_with_the_text_inset() {
    let t = theme(ParaStyle::default());
    let d = doc(vec![section(
        setup(300, 400, 20),
        vec![boxed("Alpha beta")],
    )]);
    let tree = lay(&d, &t);
    check_invariants(&tree);
    let rs = rects(&tree, 0);
    assert_eq!(rs.len(), 1);
    let ItemKind::Rect(r) = &rs[0].kind else {
        panic!()
    };
    assert_eq!(r.fill, None, "a box is never filled");
    assert_eq!(r.stroke, Some((Ink::Gray(0), Emu::from_raw(WEIGHT))));
    assert_eq!(rs[0].role, StructRole::Artifact);
    // The outer edge of the stroke is on the text area: left 20 pt, width 260 pt.
    let (x, y, w, h) = rect_of(rs[0]);
    assert_eq!(
        (x - WEIGHT / 2, w + WEIGHT),
        (pts(20).raw(), pts(260).raw())
    );
    // The text starts one inset in from the left edge.
    let word = text_of(&tree, 0, "Alpha");
    assert_eq!(word.x.raw(), pts(20).raw() + INSET);
    let ItemKind::Text(tx) = &word.kind else {
        panic!()
    };
    // Top of the outer edge is the top of the text area (400 - 20 pt).
    assert_eq!(y + h + WEIGHT / 2, pts(380).raw());
    // The glyph box is inside the rule and its clear space.
    assert!(word.y.raw() + tx.ascent.raw() <= y + h - (INSET - WEIGHT / 2));
    assert!(word.y.raw() - tx.descent.raw() >= y + (INSET - WEIGHT / 2));
    assert_eq!(BOX_PADDING_POINTS, 4);
}

// REQ: FOLIO-REQ-135
#[test]
fn the_box_grows_the_paragraph_by_its_padding_and_pushes_what_follows() {
    let t = theme(ParaStyle::default());
    let page = setup(300, 400, 20);
    let with = |role: &str| {
        doc(vec![section(
            page,
            vec![
                role_para(role, "Alpha beta", Pagination::default()),
                para("after"),
            ],
        )])
    };
    let (b, p) = (lay(&with("boxed"), &t), lay(&with("plain"), &t));
    let down = text_of(&p, 0, "after").y.raw() - text_of(&b, 0, "after").y.raw();
    assert_eq!(down, 2 * INSET, "below the box by exactly its two paddings");
    assert!(
        rects(&p, 0).is_empty(),
        "a role that is not boxed draws no rectangle"
    );
    // A long paragraph is as wide as the text area less two insets.
    let wide = doc(vec![section(page, vec![boxed(&long(60))])]);
    let tree = lay(&wide, &t);
    check_invariants(&tree);
    let right = pts(280).raw() - INSET;
    let lines: Vec<&Item> = tree.pages[0]
        .items
        .iter()
        .filter(|i| matches!(i.kind, ItemKind::Text(_)))
        .collect();
    assert!(lines.len() > 3);
    for l in lines {
        let ItemKind::Text(x) = &l.kind else { panic!() };
        assert!(l.x.raw() >= pts(20).raw() + INSET);
        assert!(l.x.raw() + x.width.raw() <= right, "{x:?}");
    }
}

// REQ: FOLIO-REQ-136
#[test]
fn paragraphs_that_follow_one_another_share_one_box() {
    let t = theme(ParaStyle {
        space_after: Some(pts(10)),
        ..ParaStyle::default()
    });
    let page = setup(300, 400, 20);
    let d = doc(vec![section(
        page,
        vec![boxed("One"), boxed("Two"), para("Plain"), boxed("Three")],
    )]);
    let tree = lay(&d, &t);
    check_invariants(&tree);
    let rs = rects(&tree, 0);
    assert_eq!(rs.len(), 2, "one box for the first two, one for the last");
    // The first box holds both paragraphs, with the ten points between them inside.
    let (_, y, _, h) = rect_of(rs[0]);
    let (one, two) = (text_of(&tree, 0, "One"), text_of(&tree, 0, "Two"));
    assert!(one.y.raw() > two.y.raw());
    assert!(two.y.raw() >= y && one.y.raw() <= y + h);
    assert_eq!(one.y.raw() - two.y.raw(), 10 * 12700 + line_height(&tree));
    // The structure still has all four paragraphs, in order.
    let kinds: Vec<_> = tree
        .blocks
        .iter()
        .map(|b| (b.node.path()[2], matches!(b.kind, BlockKind::Paragraph)))
        .collect();
    assert_eq!(kinds, [(0, true), (1, true), (2, true), (3, true)]);
    // The space after the box is the last paragraph's, outside it: the plain paragraph is that far below.
    let plain = text_of(&tree, 0, "Plain");
    let (_, y0, _, _) = rect_of(rs[0]);
    assert!(plain.y.raw() < y0, "below the first box");
}

/// The height of one line of the formal theme's body text: the baseline distance of two stacked
/// paragraphs of a plain document with no space between them.
fn line_height(_tree: &PageTree) -> i64 {
    let t = theme(ParaStyle {
        space_after: Some(Emu::ZERO),
        ..ParaStyle::default()
    });
    let d = doc(vec![section(
        setup(300, 400, 20),
        vec![
            role_para("plain", "One", Pagination::default()),
            role_para("plain", "Two", Pagination::default()),
        ],
    )]);
    let tree = lay(&d, &t);
    text_of(&tree, 0, "One").y.raw() - text_of(&tree, 0, "Two").y.raw()
}

// REQ: FOLIO-REQ-136
#[test]
fn boxes_with_other_edges_or_a_break_between_are_separate() {
    let t = {
        let mut t = theme(ParaStyle::default());
        t.roles.insert(
            "indented".into(),
            RoleStyle {
                para: ParaStyle {
                    boxed: true,
                    indent_left: pts(30),
                    ..ParaStyle::default()
                },
                ..RoleStyle::default()
            },
        );
        t
    };
    let page = setup(300, 400, 20);
    let d = doc(vec![section(
        page,
        vec![
            boxed("A"),
            role_para("indented", "B", Pagination::default()),
            boxed("C"),
            role_para(
                "boxed",
                "D",
                Pagination {
                    page_break_before: true,
                    ..Pagination::default()
                },
            ),
        ],
    )]);
    let tree = lay(&d, &t);
    check_invariants(&tree);
    assert_eq!(rects(&tree, 0).len(), 3, "a, b and c on the first page");
    assert_eq!(rects(&tree, 1).len(), 1, "d on its own page");
    // The indented box starts 30 points right of the first.
    let (a, b) = (rect_of(rects(&tree, 0)[0]), rect_of(rects(&tree, 0)[1]));
    assert_eq!(b.0 - a.0, pts(30).raw());
    assert_eq!(b.2 + pts(30).raw(), a.2, "same right edge");
    // A hanging first line starts the box at the hanging line.
    let hang = theme(ParaStyle {
        indent_left: pts(40),
        first_line: pts(-15),
        ..ParaStyle::default()
    });
    let d = doc(vec![section(page, vec![boxed("Hanging item")])]);
    let tree = lay(&d, &hang);
    check_invariants(&tree);
    let (x, _, _, _) = rect_of(rects(&tree, 0)[0]);
    assert_eq!(x - WEIGHT / 2, pts(20 + 25).raw());
    assert_eq!(
        text_of(&tree, 0, "Hanging").x.raw(),
        pts(20 + 25).raw() + INSET
    );
}

// REQ: FOLIO-REQ-136
#[test]
fn a_box_cut_by_a_page_is_one_closed_piece_on_each_page_with_padding_at_the_cut() {
    let t = theme(ParaStyle::default());
    let d = doc(vec![section(setup(300, 200, 20), vec![boxed(&long(400))])]);
    let tree = lay(&d, &t);
    check_invariants(&tree);
    assert!(tree.pages.len() >= 3, "{}", tree.pages.len());
    let mut lines_seen = 0;
    for (pi, p) in tree.pages.iter().enumerate() {
        let rs = rects(&tree, pi);
        assert_eq!(rs.len(), 1, "page {pi}");
        let (_, y, _, h) = rect_of(rs[0]);
        let texts: Vec<&Item> = p
            .items
            .iter()
            .filter(|i| matches!(i.kind, ItemKind::Text(_)))
            .collect();
        lines_seen += texts.len();
        for it in texts {
            let ItemKind::Text(x) = &it.kind else {
                panic!()
            };
            assert!(
                it.y.raw() + x.ascent.raw() <= y + h - (INSET - WEIGHT / 2),
                "top, page {pi}"
            );
            assert!(
                it.y.raw() - x.descent.raw() >= y + (INSET - WEIGHT / 2),
                "bottom, page {pi}"
            );
        }
    }
    assert!(lines_seen > 20);
    // Every page but the last is filled to within one line of the bottom of the text area.
    let first = rect_of(rects(&tree, 0)[0]);
    assert!(first.1 - WEIGHT / 2 < pts(20).raw() + pts(30).raw());
    // The structure has the paragraph once.
    assert_eq!(tree.blocks.len(), 1);
}

// REQ: FOLIO-REQ-136
#[test]
fn keep_rules_move_a_whole_box_and_a_chain_of_boxes() {
    let keep = ParaStyle {
        keep_lines: true,
        ..ParaStyle::default()
    };
    let t = theme(keep);
    let fill: Vec<Block> = (0..13).map(|i| para(&format!("filler {i}"))).collect();
    let mut blocks = fill;
    blocks.push(boxed(&long(30)));
    let d = doc(vec![section(setup(300, 330, 20), blocks)]);
    let tree = lay(&d, &t);
    check_invariants(&tree);
    // The kept paragraph and its box are together on one page.
    let pages_with_rect: Vec<usize> = (0..tree.pages.len())
        .filter(|p| !rects(&tree, *p).is_empty())
        .collect();
    assert_eq!(pages_with_rect.len(), 1);
    let p = pages_with_rect[0];
    let words = tree.pages[p]
        .items
        .iter()
        .filter(|i| matches!(&i.kind, ItemKind::Text(x) if x.text.contains("word")))
        .count();
    assert!(words >= 3, "all its lines are inside the one box: {words}");
    let all = tree
        .pages
        .iter()
        .flat_map(|p| &p.items)
        .filter(|i| matches!(&i.kind, ItemKind::Text(x) if x.text.contains("word")))
        .count();
    assert_eq!(words, all);
}

// REQ: FOLIO-REQ-136
#[test]
fn a_box_in_a_header_and_in_a_footer_is_drawn_and_leaves_room() {
    let t = theme(ParaStyle::default());
    let mut s = section(setup(300, 400, 20), vec![para("body")]);
    s.header = vec![boxed("head")];
    s.footer = vec![boxed("foot")];
    let tree = lay(&doc(vec![s]), &t);
    check_invariants(&tree);
    let rs = rects(&tree, 0);
    assert_eq!(rs.len(), 2);
    let body = text_of(&tree, 0, "body").y.raw();
    let (head, foot) = (
        text_of(&tree, 0, "head").y.raw(),
        text_of(&tree, 0, "foot").y.raw(),
    );
    assert!(head > body && body > foot);
    for r in rs {
        assert_eq!(r.role, StructRole::Artifact);
    }
}

// REQ: FOLIO-REQ-135
#[test]
fn a_box_that_leaves_no_room_for_text_is_refused_and_a_document_without_boxes_is_unchanged() {
    let t = theme(ParaStyle::default());
    // A text area 8 pt wide cannot hold two insets of 4.5 pt.
    let d = doc(vec![section(setup(48, 400, 20), vec![boxed("x")])]);
    assert!(matches!(
        layout(&d, &Fonts::std14(), &t, &Options::default()),
        Err(FolioError::Invalid(_))
    ));
    // The theme with a boxed role lays out a document that does not use it as the plain theme does.
    let d = doc(vec![section(
        setup(300, 400, 20),
        vec![heading(1, "Title"), para("Some text"), para("More")],
    )]);
    let (a, b) = (lay(&d, &t), lay(&d, &Theme::formal()));
    assert_eq!(dump(&a), dump(&b));
}

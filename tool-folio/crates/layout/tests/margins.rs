// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Per-side margins in layout (F5.12): the content box, the first line, wrapping, headers and footers,
//! table columns and page breaks all follow the margin of their own side.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::many_single_char_names,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::too_many_lines
)]

mod common;

use common::{check_invariants, doc, lay, paras, pts, section, setup, table};
use tool_folio_ir::{Block, ColWidth, ColumnSpec, Inline, Margins, Pagination, Para, Table};
use tool_folio_layout::{dump, ItemKind, PageTree};

fn sides(top: i64, right: i64, bottom: i64, left: i64) -> Margins {
    Margins {
        top: pts(top),
        right: pts(right),
        bottom: pts(bottom),
        left: pts(left),
    }
}

fn first_text(t: &PageTree, page: usize) -> (i64, i64, i64) {
    t.pages[page]
        .items
        .iter()
        .find_map(|i| match &i.kind {
            ItemKind::Text(x) => Some((i.x.raw(), i.y.raw(), x.width.raw())),
            _ => None,
        })
        .unwrap()
}

fn long() -> Block {
    Block::Para(Para {
        role: String::new(),
        inlines: vec![Inline::Text(
            (0..80)
                .map(|i| format!("w{i}"))
                .collect::<Vec<_>>()
                .join(" "),
        )],
        pagination: Pagination::default(),
        align: None,
    })
}

// REQ: FOLIO-REQ-141
#[test]
fn each_side_has_its_own_margin_in_the_content_box_and_the_first_line() {
    let m = sides(30, 24, 40, 60);
    let a = doc(vec![
        section(setup(400, 300, 36), vec![long()]).with_margins(m)
    ]);
    let t = lay(&a);
    check_invariants(&t);
    let p = &t.pages[0];
    assert_eq!((p.margin, p.margins), (pts(36), m));
    let b = p.content_box().unwrap();
    assert_eq!(
        (b.x, b.y, b.w, b.h),
        (pts(60), pts(40), pts(400 - 24 - 60), pts(300 - 30 - 40))
    );
    // The first line starts at the left margin and as far down as a uniform 30 pt top margin puts it.
    let u = lay(&doc(vec![section(setup(400, 300, 30), vec![long()])]));
    let (x, y, _) = first_text(&t, 0);
    assert_eq!(x, pts(60).raw());
    assert_eq!(y, first_text(&u, 0).1);
    // No line reaches past the right margin.
    for it in &p.items {
        if let ItemKind::Text(tx) = &it.kind {
            assert!(it.x.raw() + tx.width.raw() <= pts(400 - 24).raw());
        }
    }
    // Margins that are equal everywhere lay out exactly as the single margin.
    let same = doc(vec![
        section(setup(400, 300, 36), vec![long()]).with_margins(Margins::uniform(pts(36)))
    ]);
    let plain = doc(vec![section(setup(400, 300, 36), vec![long()])]);
    assert_eq!(dump(&lay(&same)), dump(&lay(&plain)));
    // The dump names the sides only when they differ.
    assert!(dump(&t).contains("margins top="));
    assert!(!dump(&lay(&plain)).contains("margins top="));
}

// REQ: FOLIO-REQ-141
#[test]
fn headers_footers_and_page_breaks_follow_the_top_and_bottom_margins() {
    let m = sides(20, 20, 80, 20);
    let mut s = section(setup(300, 300, 36), paras(40, 12)).with_margins(m);
    s.header = vec![common::para("head")];
    s.footer = vec![common::para("foot")];
    let t = lay(&doc(vec![s]));
    check_invariants(&t);
    assert!(t.pages.len() > 2);
    let low = pts(80).raw();
    for p in &t.pages {
        for it in &p.items {
            if let ItemKind::Text(x) = &it.kind {
                assert!(it.y.raw() - x.descent.raw() >= low, "{}", x.text);
                assert!(it.y.raw() + x.ascent.raw() <= pts(280).raw());
            }
        }
    }
}

// REQ: FOLIO-REQ-141
#[test]
fn table_columns_resolve_against_the_text_width_between_the_side_margins() {
    let Block::Table(mut t) = table(
        3,
        1,
        vec![
            common::row(vec![
                common::cell("a"),
                common::cell("b"),
                common::cell("c"),
            ]),
            common::row(vec![
                common::cell("d"),
                common::cell("e"),
                common::cell("f"),
            ]),
        ],
    ) else {
        unreachable!()
    };
    t.column_specs = [4000, 3000, 3000]
        .iter()
        .map(|p| ColumnSpec {
            width: ColWidth::Percent(*p),
            align: None,
        })
        .collect();
    let d = doc(vec![section(
        setup(400, 300, 36),
        vec![Block::Table(Table { ..t })],
    )
    .with_margins(sides(30, 24, 40, 60))]);
    let tree = lay(&d);
    check_invariants(&tree);
    let text_w = pts(400 - 24 - 60).raw();
    let tool_folio_layout::BlockKind::Table(info) = &tree.blocks[0].kind else {
        panic!()
    };
    assert_eq!(info.widths.iter().map(|w| w.raw()).sum::<i64>(), text_w);
    // The rectangles of the cells run from the left margin to the right one.
    let rects: Vec<(i64, i64)> = tree.pages[0]
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::Rect(r) => Some((i.x.raw(), i.x.raw() + r.w.raw())),
            _ => None,
        })
        .collect();
    // Half a 0.5 pt rule is inset on each side.
    let left = rects.iter().map(|r| r.0).min().unwrap() - 3175;
    let right = rects.iter().map(|r| r.1).max().unwrap() + 3175;
    assert_eq!((left, right), (pts(60).raw(), pts(400 - 24).raw()));
}

// REQ: FOLIO-REQ-141
#[test]
fn a_second_section_has_its_own_margins() {
    let a = section(setup(400, 300, 36), vec![long()]).with_margins(sides(30, 24, 40, 60));
    let b = section(setup(400, 300, 36), vec![long()]);
    let t = lay(&doc(vec![a, b]));
    check_invariants(&t);
    let by_section = |s: usize| t.pages.iter().find(|p| p.section == s).unwrap();
    assert_eq!(by_section(0).margins, sides(30, 24, 40, 60));
    assert_eq!(by_section(1).margins, Margins::uniform(pts(36)));
}

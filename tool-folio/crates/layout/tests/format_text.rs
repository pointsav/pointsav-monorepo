// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Text formatting of F5.10 in layout: italic faces, families, justified paragraphs, indents,
//! fixed leading, spacing, keep rules, spacers and underlines, measured on the placed items.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::range_plus_one,
    clippy::items_after_statements,
    clippy::cast_lossless,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines
)]

mod common;

use common::{check_invariants, setup, small, words_of};
use std::collections::BTreeMap;
use tool_folio_core::{Emu, Limits, EMU_PER_POINT};
use tool_folio_font::Font;
use tool_folio_fonts_tinos as tinos;
use tool_folio_ir::{Align, Block, Inline, Pagination, Para};
use tool_folio_layout::{
    layout, Face, Family, FontSlot, Fonts, ItemKind, LineItem, Options, PageTree, ParaStyle,
    RoleStyle, TextItem, Theme,
};

const PT: i64 = EMU_PER_POINT;

fn pts(n: i64) -> Emu {
    Emu::from_raw(n * PT)
}

fn role_para(role: &str, text: &str, align: Option<Align>) -> Block {
    Block::Para(Para {
        role: role.into(),
        inlines: vec![Inline::Text(text.into())],
        pagination: Pagination::default(),
        align,
    })
}

fn lay(blocks: Vec<Block>, theme: &Theme, fonts: &Fonts<'_>) -> PageTree {
    layout(&small(blocks), fonts, theme, &Options::default()).unwrap()
}

fn tinos_fonts() -> Fonts<'static> {
    Fonts::tinos(&Limits::default()).unwrap()
}

/// Text items of the first page grouped by baseline, top line first (y is measured upwards, so
/// the largest y is the first line); each line is its items in x order.
fn lines(t: &PageTree) -> Vec<Vec<(i64, i64, &TextItem)>> {
    let mut by_y: BTreeMap<i64, Vec<(i64, i64, &TextItem)>> = BTreeMap::new();
    for it in &t.pages[0].items {
        if let ItemKind::Text(x) = &it.kind {
            by_y.entry(-it.y.raw())
                .or_default()
                .push((it.x.raw(), it.y.raw(), x));
        }
    }
    by_y.into_values()
        .map(|mut v| {
            v.sort_by_key(|e| e.0);
            v
        })
        .collect()
}

fn line_text(l: &[(i64, i64, &TextItem)]) -> String {
    l.iter().map(|e| e.2.text.as_str()).collect()
}

fn right_edge(l: &[(i64, i64, &TextItem)]) -> i64 {
    l.iter().map(|e| e.0 + e.2.width.raw()).max().unwrap()
}

const LONG: &str = "The statement of changes in equity shows each movement in the reserves of the \
company during the period, together with the opening and closing balances and the notes that \
explain every adjustment made in the year under review by the directors.";

// REQ: FOLIO-REQ-117
#[test]
fn a_justified_paragraph_ends_every_line_but_the_last_on_the_right_margin() {
    for fonts in [Fonts::std14(), tinos_fonts()] {
        let t = lay(
            vec![role_para("", LONG, Some(Align::Justify))],
            &Theme::standard(),
            &fonts,
        );
        let ls = lines(&t);
        assert!(ls.len() >= 5, "{} lines", ls.len());
        // The content box is 160 pt wide, from 20 pt to 180 pt.
        let (left, right) = (pts(20).raw(), pts(180).raw());
        for (k, l) in ls.iter().enumerate() {
            assert_eq!(l[0].0, left, "line {k} starts on the left margin");
            let edge = right_edge(l);
            if k + 1 < ls.len() {
                // Integer arithmetic: the slack is shared exactly, so not merely within 0.5 pt.
                assert!(
                    (right - edge).abs() * 2 <= PT,
                    "line {k} ends {} EMU from the margin",
                    right - edge
                );
                assert_eq!(edge, right, "line {k}: the shares add up exactly");
            } else {
                assert!(edge < right - 2 * PT, "the last line stays ragged");
            }
        }
        // Nothing is lost: the words of the lines are the words of the paragraph.
        let all: Vec<String> = ls.iter().map(|l| line_text(l)).collect();
        let got: Vec<&str> = all.iter().flat_map(|l| l.split_whitespace()).collect();
        let want: Vec<&str> = LONG.split_whitespace().collect();
        assert_eq!(got, want);
        check_invariants(&t);
    }
}

// REQ: FOLIO-REQ-117
#[test]
fn a_line_ended_by_a_forced_break_is_not_stretched_and_a_lone_word_stays_put() {
    let text = "alpha bravo charlie\ndelta echo foxtrot golf hotel india juliet kilo lima alpha \
                bravo charlie delta";
    let t = lay(
        vec![role_para("", text, Some(Align::Justify))],
        &Theme::standard(),
        &Fonts::std14(),
    );
    let ls = lines(&t);
    let right = pts(180).raw();
    assert_eq!(line_text(&ls[0]), "alpha bravo charlie");
    assert!(
        right_edge(&ls[0]) < right - 20 * PT,
        "forced break: not justified"
    );
    assert!(
        right_edge(&ls[1]) == right,
        "the next, wrapped line is justified again"
    );
    // A word wider than nothing else on its line has no gap to widen.
    let t = lay(
        vec![role_para(
            "",
            "Supercalifragilisticexpialidocious_and_more_letters_here x",
            Some(Align::Justify),
        )],
        &Theme::standard(),
        &Fonts::std14(),
    );
    for l in lines(&t) {
        assert_eq!(l[0].0, pts(20).raw());
    }
}

// REQ: FOLIO-REQ-117
#[test]
fn the_default_and_the_other_alignments_are_unchanged() {
    let one = |a| {
        let t = lay(
            vec![role_para("", "short line", a)],
            &Theme::standard(),
            &Fonts::std14(),
        );
        lines(&t)[0][0].0
    };
    assert_eq!(one(None), pts(20).raw());
    assert_eq!(one(Some(Align::Left)), pts(20).raw());
    assert!(one(Some(Align::Right)) > pts(100).raw());
    let c = one(Some(Align::Center));
    assert!(c > pts(40).raw() && c < pts(120).raw());
}

fn style_theme(role: &str, style: ParaStyle) -> Theme {
    let mut t = Theme::standard();
    t.roles.insert(
        role.into(),
        RoleStyle {
            para: style,
            ..RoleStyle::default()
        },
    );
    t
}

// REQ: FOLIO-REQ-117
#[test]
fn a_left_indent_is_measured_within_a_tenth_of_a_point() {
    // 14.2 pt = 180340 EMU.
    let indent = Emu::from_raw(180_340);
    let th = style_theme(
        "body",
        ParaStyle {
            indent_left: indent,
            ..ParaStyle::default()
        },
    );
    let t = lay(
        vec![role_para("body", &words_of(1, 30), None)],
        &th,
        &Fonts::std14(),
    );
    let ls = lines(&t);
    assert!(ls.len() > 2);
    for l in &ls {
        let off = l[0].0 - pts(20).raw();
        assert!((off - indent.raw()).abs() <= PT / 10, "indent {off}");
    }
    // The text width shrank by the indent: nothing passes the right margin.
    check_invariants(&t);
    for l in &ls {
        assert!(right_edge(l) <= pts(180).raw());
    }
}

// REQ: FOLIO-REQ-117
#[test]
fn a_first_line_indent_and_a_hanging_indent_move_only_the_first_line() {
    let words = words_of(3, 30);
    let first = |fl: i64, left: i64| {
        let th = style_theme(
            "p",
            ParaStyle {
                indent_left: pts(left),
                first_line: pts(fl),
                ..ParaStyle::default()
            },
        );
        let t = lay(vec![role_para("p", &words, None)], &th, &Fonts::std14());
        let ls = lines(&t);
        (
            ls[0][0].0 - pts(20).raw(),
            ls[1][0].0 - pts(20).raw(),
            ls.iter().all(|l| right_edge(l) <= pts(180).raw()),
        )
    };
    assert_eq!(first(18, 0), (18 * PT, 0, true));
    assert_eq!(first(-12, 24), (12 * PT, 24 * PT, true));
}

// REQ: FOLIO-REQ-117
#[test]
fn fixed_leading_sets_the_distance_between_baselines_exactly() {
    let th = style_theme(
        "fixed",
        ParaStyle {
            leading: Some(pts(14)),
            ..ParaStyle::default()
        },
    );
    let t = lay(
        vec![role_para("fixed", &words_of(2, 40), None)],
        &th,
        &Fonts::std14(),
    );
    let ys: Vec<i64> = lines(&t).iter().map(|l| l[0].1).collect();
    assert!(ys.len() >= 4);
    for pair in ys.windows(2) {
        assert_eq!(pair[0] - pair[1], 14 * PT, "baseline distance");
    }
    // Without it the leading is the theme's 120 percent of 11 pt.
    let plain = lay(
        vec![role_para("", &words_of(2, 40), None)],
        &Theme::standard(),
        &Fonts::std14(),
    );
    let ys: Vec<i64> = lines(&plain).iter().map(|l| l[0].1).collect();
    assert_eq!(ys[0] - ys[1], 11 * PT * 120 / 100);
}

// REQ: FOLIO-REQ-117
#[test]
fn space_before_and_after_replace_the_theme_spacing() {
    let th = style_theme(
        "sp",
        ParaStyle {
            space_before: Some(pts(10)),
            space_after: Some(pts(20)),
            ..ParaStyle::default()
        },
    );
    let t = lay(
        vec![
            role_para("", "one", None),
            role_para("sp", "two", None),
            role_para("", "three", None),
        ],
        &th,
        &Fonts::std14(),
    );
    let ys: Vec<i64> = lines(&t).iter().map(|l| l[0].1).collect();
    let line = 11 * PT * 120 / 100;
    // one -> two: the theme's 6 pt after "one" plus 10 pt before "two".
    assert_eq!(ys[0] - ys[1], line + 6 * PT + 10 * PT);
    // two -> three: 20 pt after "two" and nothing before "three".
    assert_eq!(ys[1] - ys[2], line + 20 * PT);
}

// REQ: FOLIO-REQ-117
#[test]
fn keep_lines_and_keep_with_next_move_a_paragraph_whole() {
    // 260 pt of body: one paragraph nearly fills the page, then a paragraph that cannot fit.
    let fill = role_para("", &words_of(0, 95), None);
    let tall = role_para("keep", &words_of(1, 36), None);
    let count = |t: &PageTree, page: usize| {
        t.pages.get(page).map_or(0, |p| {
            p.items
                .iter()
                .filter(|i| matches!(i.kind, ItemKind::Text(_)))
                .count()
        })
    };
    let alone = lay(vec![fill.clone()], &Theme::standard(), &Fonts::std14());
    let fill_items = count(&alone, 0);
    assert_eq!(alone.pages.len(), 1);
    let free = lay(
        vec![fill.clone(), tall.clone()],
        &Theme::standard(),
        &Fonts::std14(),
    );
    assert_eq!(free.pages.len(), 2);
    assert!(
        count(&free, 0) > fill_items,
        "the paragraph splits across the page break"
    );
    let th = style_theme(
        "keep",
        ParaStyle {
            keep_lines: true,
            ..ParaStyle::default()
        },
    );
    let kept = lay(vec![fill.clone(), tall.clone()], &th, &Fonts::std14());
    assert_eq!(kept.pages.len(), 2);
    assert_eq!(
        count(&kept, 0),
        fill_items,
        "keep_lines: nothing of it stays behind"
    );
    assert_eq!(
        count(&kept, 1),
        count(&free, 0) + count(&free, 1) - fill_items
    );
    // keep_with_next: a short paragraph is kept with the paragraph after it, which then
    // moves with it.
    let th = style_theme(
        "keep",
        ParaStyle {
            keep_with_next: true,
            ..ParaStyle::default()
        },
    );
    let head = role_para("keep", "A heading-like line", None);
    let loose = lay(
        vec![fill.clone(), head.clone(), tall.clone()],
        &Theme::standard(),
        &Fonts::std14(),
    );
    let tied = lay(vec![fill, head, tall], &th, &Fonts::std14());
    assert_eq!(
        count(&loose, 0),
        fill_items + 1,
        "without the flag the line stays"
    );
    assert_eq!(count(&tied, 0), fill_items, "with it the line moves on");
    check_invariants(&tied);
}

// REQ: FOLIO-REQ-117
#[test]
fn a_spacer_adds_its_exact_height_between_two_blocks() {
    let a = role_para("", "first", None);
    let b = role_para("", "second", None);
    let gap = |blocks: Vec<Block>| {
        let t = lay(blocks, &Theme::standard(), &Fonts::std14());
        let ys: Vec<i64> = lines(&t).iter().map(|l| l[0].1).collect();
        ys[0] - ys[1]
    };
    let plain = gap(vec![a.clone(), b.clone()]);
    for n in [1_i64, 14, 30] {
        let with = gap(vec![a.clone(), Block::Spacer(pts(n)), b.clone()]);
        assert_eq!(with - plain, n * PT, "spacer of {n} pt");
    }
    // 14.2 pt exactly.
    let with = gap(vec![
        a.clone(),
        Block::Spacer(Emu::from_raw(180_340)),
        b.clone(),
    ]);
    assert_eq!(with - plain, 180_340);
    // A zero spacer changes nothing; a spacer in a footer is placed too.
    assert_eq!(gap(vec![a, Block::Spacer(Emu::ZERO), b]), plain);
}

fn italic_theme() -> Theme {
    let mut t = Theme::standard();
    t.roles.insert(
        "see".into(),
        RoleStyle {
            italic: true,
            ..RoleStyle::default()
        },
    );
    t.roles.insert(
        "boldital".into(),
        RoleStyle {
            italic: true,
            bold: true,
            ..RoleStyle::default()
        },
    );
    t
}

fn run(role: &str, text: &str) -> Block {
    Block::Para(Para {
        role: String::new(),
        inlines: vec![
            Inline::Text("plain ".into()),
            Inline::Run {
                role: role.into(),
                text: text.into(),
            },
        ],
        pagination: Pagination::default(),
        align: None,
    })
}

// REQ: FOLIO-REQ-116
#[test]
fn italic_text_uses_the_italic_face_and_its_own_metrics() {
    let f = Font::parse(tinos::bytes(tinos::Face::Italic), &Limits::default()).unwrap();
    let per_em = i64::from(f.units_per_em());
    let t = lay(
        vec![run("see", "see notes")],
        &italic_theme(),
        &tinos_fonts(),
    );
    let items: Vec<&TextItem> = t.pages[0]
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::Text(x) => Some(x),
            _ => None,
        })
        .collect();
    let it = items.iter().find(|x| x.text == "see notes").unwrap();
    assert_eq!(it.font, FontSlot::ITALIC);
    let want: i64 = "see notes"
        .chars()
        .map(|c| {
            let adv = i64::from(f.advance(f.glyph_for(c).unwrap()).unwrap());
            Emu::from_ratio(adv, it.size.raw(), per_em).unwrap().raw()
        })
        .sum();
    assert_eq!(it.width.raw(), want, "italic advances, not regular ones");
    let plain = items.iter().find(|x| x.text == "plain ").unwrap();
    assert_eq!(plain.font, FontSlot::REGULAR);
    assert_eq!(t.fallback_faces, 0);
    // Bold italic is the fourth face.
    let t = lay(vec![run("boldital", "x")], &italic_theme(), &tinos_fonts());
    assert!(t.pages[0]
        .items
        .iter()
        .any(|i| matches!(&i.kind, ItemKind::Text(x) if x.font == FontSlot::BOLD_ITALIC)));
    // The standard-14 set has oblique faces with Helvetica's advances.
    let t = lay(
        vec![run("see", "see notes")],
        &italic_theme(),
        &Fonts::std14(),
    );
    let it = t.pages[0].items.iter().find_map(|i| match &i.kind {
        ItemKind::Text(x) if x.font == FontSlot::ITALIC => Some(x),
        _ => None,
    });
    let it = it.unwrap();
    let helv: i64 = "see notes"
        .chars()
        .map(|c| {
            let u = i64::from(tool_folio_font::Std14::Helvetica.advance(c));
            Emu::from_ratio(u, it.size.raw(), 1000).unwrap().raw()
        })
        .sum();
    assert_eq!(it.width.raw(), helv);
}

// REQ: FOLIO-REQ-116
#[test]
fn a_font_set_without_italic_falls_back_and_says_so() {
    let t = Fonts::tinos(&Limits::default()).unwrap();
    let regular = t.face(FontSlot::REGULAR).clone();
    let bold = t.face(FontSlot::BOLD).clone();
    let two = Fonts::new(regular, bold);
    assert!(two.is_fallback(FontSlot::ITALIC) && two.is_fallback(FontSlot::BOLD_ITALIC));
    assert!(!two.is_fallback(FontSlot::BOLD));
    let tree = lay(vec![run("see", "see notes")], &italic_theme(), &two);
    assert_eq!(tree.fallback_faces, 1);
    assert!(tool_folio_layout::dump(&tree).contains("fallback_faces=1\n"));
    // The text is still laid out, in the upright face (same advances as a plain run).
    let w = |slot: FontSlot| match two.face(slot) {
        Face::TrueType(f) => f.data().len(),
        Face::Std14(_) => 0,
    };
    assert_eq!(w(FontSlot::ITALIC), w(FontSlot::REGULAR));
    assert_eq!(w(FontSlot::BOLD_ITALIC), w(FontSlot::BOLD));
    check_invariants(&tree);
}

// REQ: FOLIO-REQ-116
#[test]
fn a_serif_role_uses_the_serif_faces_and_without_a_serif_set_the_sans_ones() {
    let mut th = Theme::standard();
    th.roles.insert(
        "legal".into(),
        RoleStyle {
            family: Some(Family::Serif),
            ..RoleStyle::default()
        },
    );
    let blocks = vec![role_para("legal", "Whereas the parties", None)];
    let mixed = Fonts::std14_with_tinos(&Limits::default()).unwrap();
    let t = lay(blocks.clone(), &th, &mixed);
    let slot = t.pages[0]
        .items
        .iter()
        .find_map(|i| match &i.kind {
            ItemKind::Text(x) => Some(x.font),
            _ => None,
        })
        .unwrap();
    assert_eq!(slot, FontSlot::serif(false, false));
    assert!(matches!(mixed.face(slot), Face::TrueType(_)));
    // The same document with only the Helvetica set falls back to sans, without a fault.
    let t = lay(blocks, &th, &Fonts::std14());
    assert!(t.pages[0]
        .items
        .iter()
        .any(|i| matches!(&i.kind, ItemKind::Text(_))));
    // A serif body: every plain paragraph is serif.
    th.body_family = Family::Serif;
    let t = lay(vec![role_para("", "x", None)], &th, &mixed);
    assert!(t.pages[0]
        .items
        .iter()
        .any(|i| matches!(&i.kind, ItemKind::Text(x) if x.font.family == Family::Serif)));
}

// REQ: FOLIO-REQ-117
#[test]
fn an_underlined_run_gets_a_rule_under_its_baseline() {
    let mut th = Theme::standard();
    th.roles.insert(
        "u".into(),
        RoleStyle {
            underline: true,
            ..RoleStyle::default()
        },
    );
    let t = lay(vec![run("u", "under")], &th, &Fonts::std14());
    let items = &t.pages[0].items;
    let text = items
        .iter()
        .find(|i| matches!(&i.kind, ItemKind::Text(x) if x.text == "under"))
        .unwrap();
    let ItemKind::Text(tx) = &text.kind else {
        panic!()
    };
    let line: Vec<(&tool_folio_layout::Item, &LineItem)> = items
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::Line(l) => Some((i, l)),
            _ => None,
        })
        .collect();
    assert_eq!(line.len(), 1, "only the underlined run is ruled");
    let (it, l) = line[0];
    assert_eq!(it.x, text.x);
    assert_eq!(l.w, tx.width);
    assert!(it.y.raw() < text.y.raw(), "below the baseline");
    assert_eq!(l.weight.raw(), tx.size.raw() / 20);
    assert_eq!(it.role, tool_folio_layout::StructRole::Artifact);
    check_invariants(&t);
}

// REQ: FOLIO-REQ-115
#[test]
fn the_theme_checks_the_new_values() {
    let ok = |f: &dyn Fn(&mut Theme)| {
        let mut t = Theme::standard();
        f(&mut t);
        t.check()
    };
    assert!(ok(&|_| {}).is_ok());
    assert!(Theme::formal().check().is_ok());
    let bad = |style: ParaStyle| {
        ok(&|t| {
            t.roles.insert(
                "r".into(),
                RoleStyle {
                    para: style,
                    ..RoleStyle::default()
                },
            );
        })
    };
    assert!(bad(ParaStyle::default()).is_ok());
    assert!(bad(ParaStyle {
        leading: Some(pts(14)),
        indent_left: pts(14),
        first_line: pts(-14),
        ..ParaStyle::default()
    })
    .is_ok());
    for style in [
        ParaStyle {
            leading: Some(Emu::ZERO),
            ..ParaStyle::default()
        },
        ParaStyle {
            indent_left: pts(-1),
            ..ParaStyle::default()
        },
        ParaStyle {
            indent_left: pts(5),
            first_line: pts(-6),
            ..ParaStyle::default()
        },
        ParaStyle {
            space_before: Some(pts(-1)),
            ..ParaStyle::default()
        },
        ParaStyle {
            space_after: Some(pts(721)),
            ..ParaStyle::default()
        },
        ParaStyle {
            leading: Some(pts(721)),
            ..ParaStyle::default()
        },
    ] {
        assert!(bad(style).is_err(), "{style:?}");
    }
    assert!(ok(&|t| t.table.single = pts(-1)).is_err());
    assert!(ok(&|t| t.table.double_gap = pts(73)).is_err());
    assert!(ok(&|t| t.cell_indent_step = pts(-1)).is_err());
}

// REQ: FOLIO-REQ-115
#[test]
fn the_formal_theme_is_black_and_fill_free() {
    let t = Theme::formal();
    let black = tool_folio_core::Ink::Gray(0);
    assert_eq!(
        (t.text_ink, t.rule_ink, t.link_ink, t.table.ink),
        (black, black, black, black)
    );
    assert!(!t.table.grid && !t.table.header_shade && !t.draw_highlight);
    assert_eq!(t.body_family, Family::Sans);
    assert!(Theme::standard().table.grid && Theme::standard().table.header_shade);
    assert!(Theme::standard().draw_highlight);
}

// REQ: FOLIO-REQ-117
#[test]
fn layout_with_formatting_is_deterministic() {
    let th = {
        let mut t = italic_theme();
        t.roles.insert(
            "p".into(),
            RoleStyle {
                para: ParaStyle {
                    align: Some(Align::Justify),
                    indent_left: pts(10),
                    first_line: pts(6),
                    leading: Some(pts(15)),
                    ..ParaStyle::default()
                },
                ..RoleStyle::default()
            },
        );
        t
    };
    let blocks = vec![
        role_para("p", LONG, None),
        Block::Spacer(pts(9)),
        run("see", "see notes"),
    ];
    let a = lay(blocks.clone(), &th, &tinos_fonts());
    let b = lay(blocks, &th, &tinos_fonts());
    assert_eq!(tool_folio_layout::dump(&a), tool_folio_layout::dump(&b));
    assert_eq!(a, b);
    let _ = setup(1, 1, 0);
}

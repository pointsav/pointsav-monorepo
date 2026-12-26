// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The hanging-indent tab (REQ-240 to 244): in the first line of a paragraph whose role hangs
//! its first line, a tab advances to the left indent, or past it to the next 36 point stop from
//! the left margin; every other tab stays a space. Measured on the placed items and the dump.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::panic
)]

mod common;

use common::{cell, check_invariants, doc, row, section, setup, small, table};
use std::collections::BTreeMap;
use tool_folio_core::{Emu, EMU_PER_POINT};
use tool_folio_ir::{Align, Block, Inline, Pagination, Para};
use tool_folio_layout::{
    dump, layout, Face, Family, FontSlot, Fonts, ItemKind, Options, PageTree, ParaStyle, RoleStyle,
    TextItem, Theme,
};

const PT: i64 = EMU_PER_POINT;
/// The content box of `small` starts 20 points from the page edge.
const LEFT: i64 = 20 * PT;

fn hanging(left: i64, first: i64, align: Option<Align>) -> Theme {
    let mut t = Theme::standard();
    t.roles.insert(
        "clause".into(),
        RoleStyle {
            para: ParaStyle {
                indent_left: Emu::from_raw(left),
                first_line: Emu::from_raw(first),
                align,
                ..ParaStyle::default()
            },
            ..RoleStyle::default()
        },
    );
    t
}

fn clause(text: &str) -> Block {
    Block::Para(Para {
        role: "clause".into(),
        inlines: vec![Inline::Text(text.into())],
        pagination: Pagination::default(),
        align: None,
    })
}

fn lay(blocks: Vec<Block>, theme: &Theme) -> PageTree {
    layout(&small(blocks), &Fonts::std14(), theme, &Options::default()).unwrap()
}

/// Text items of the first page by line, top line first, each line in x order.
fn lines(t: &PageTree) -> Vec<Vec<(i64, TextItem)>> {
    let mut by_y: BTreeMap<i64, Vec<(i64, TextItem)>> = BTreeMap::new();
    for it in &t.pages[0].items {
        if let ItemKind::Text(x) = &it.kind {
            by_y.entry(-it.y.raw())
                .or_default()
                .push((it.x.raw(), x.clone()));
        }
    }
    by_y.into_values()
        .map(|mut v| {
            v.sort_by_key(|e| e.0);
            v
        })
        .collect()
}

/// The x of the first item on line `l` whose text starts with `word`.
fn x_of(t: &PageTree, l: usize, word: &str) -> i64 {
    lines(t)[l]
        .iter()
        .find(|e| e.1.text.starts_with(word))
        .map(|e| e.0)
        .unwrap()
}

/// The advance of `s` in regular Helvetica at the body size, rounded per character as layout
/// rounds it.
fn width(s: &str) -> i64 {
    let fonts = Fonts::std14();
    let slot = FontSlot {
        family: Family::Sans,
        bold: false,
        italic: false,
    };
    let Face::Std14(f) = fonts.face(slot) else {
        panic!("standard 14 face expected")
    };
    s.chars()
        .map(|c| {
            Emu::from_ratio(i64::from(f.width(c).unwrap()), 11 * PT, 1000)
                .unwrap()
                .raw()
        })
        .sum()
}

// REQ: FOLIO-REQ-240
#[test]
fn a_typed_clause_label_and_tab_put_the_text_at_the_hanging_indent() {
    for (left, label) in [(36, "1.1"), (36, "(a)"), (54, "10.12"), (24, "(iv)")] {
        let th = hanging(left * PT, -left * PT, None);
        let t = lay(vec![clause(&format!("{label}\tText of the clause."))], &th);
        check_invariants(&t);
        assert_eq!(x_of(&t, 0, "Text") - LEFT, left * PT, "{label}");
        let l0 = &lines(&t)[0];
        assert_eq!(l0[0].0, LEFT);
        assert_eq!(
            l0[0].1.text,
            format!("{label} "),
            "the tab is drawn as a space"
        );
        assert_eq!(l0[0].1.width.raw(), width(&format!("{label} ")));
    }
}

// REQ: FOLIO-REQ-240
#[test]
fn every_wrapped_line_starts_at_the_indent_like_the_text_after_the_tab() {
    let th = hanging(36 * PT, -36 * PT, None);
    let words = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu";
    let t = lay(vec![clause(&format!("1.1\t{words} {words}"))], &th);
    check_invariants(&t);
    let ls = lines(&t);
    assert!(ls.len() >= 3);
    assert_eq!(x_of(&t, 0, "alpha") - LEFT, 36 * PT);
    for l in ls.iter().skip(1) {
        assert_eq!(l[0].0 - LEFT, 36 * PT);
    }
}

// REQ: FOLIO-REQ-241
#[test]
fn a_label_past_the_indent_goes_to_the_next_36_point_stop_from_the_margin() {
    // Indent 18: "Schedule 12" is wider, so the text goes to the next stop past the label.
    let label = "Schedule 12";
    let pen = width(label);
    assert!(pen > 18 * PT);
    let th = hanging(18 * PT, -18 * PT, None);
    let t = lay(vec![clause(&format!("{label}\tText"))], &th);
    let stop = (pen / (36 * PT) + 1) * 36 * PT;
    assert_eq!(x_of(&t, 0, "Text") - LEFT, stop);
    // Counted from the margin, not from the first line: a first line starting 12 points in
    // (indent 48, hanging 36) puts the next stop at 72 from the margin.
    let th = hanging(48 * PT, -36 * PT, None);
    let t = lay(vec![clause("Schedule 12345\tText")], &th);
    let pen = 12 * PT + width("Schedule 12345");
    assert!(pen > 48 * PT && pen < 108 * PT);
    let stop = (pen / (36 * PT) + 1) * 36 * PT;
    assert_eq!(x_of(&t, 0, "Text") - LEFT, stop);
}

// REQ: FOLIO-REQ-241
// REQ: FOLIO-REQ-262
#[test]
fn a_tab_narrower_than_a_space_reaches_its_stop_and_keeps_a_space_glyph() {
    // "1.1" is about 15.3 points: an indent of 17 leaves less than a space (3.06 points).
    let pen = width("1.1");
    let indent = 17 * PT;
    assert!(indent - pen < width(" ") && indent > pen);
    let th = hanging(indent, -indent, None);
    let t = lay(vec![clause("1.1\tText")], &th);
    check_invariants(&t);
    let l0 = &lines(&t)[0];
    // The space glyph is drawn (so the text layer reads "1.1 Text"), its item only as wide as
    // the tab's advance, and the text starts at the stop.
    assert_eq!(l0[0].1.text, "1.1 ");
    assert_eq!(l0[0].1.width.raw(), indent);
    assert_eq!(x_of(&t, 0, "Text") - LEFT, indent);
    let d = dump(&t);
    assert!(d.contains("\"1.1 \""), "{d}");
    assert!(!d.contains("\"1.1\""), "{d}");
    // The words of the dump's text items joined in order keep the break.
    let joined: String = l0.iter().map(|e| e.1.text.as_str()).collect();
    assert_eq!(joined, "1.1 Text");
    // The label in a run of its own: the narrow tab starts the next run and leaves no empty
    // text item behind.
    let p = Block::Para(Para {
        role: "clause".into(),
        inlines: vec![
            Inline::Text("1.1".into()),
            Inline::Run {
                role: "plain".into(),
                text: "\tText".into(),
            },
        ],
        pagination: Pagination::default(),
        align: None,
    });
    let t = lay(vec![p], &th);
    check_invariants(&t);
    assert_eq!(x_of(&t, 0, "Text") - LEFT, indent);
    assert!(lines(&t)[0].iter().all(|e| !e.1.text.is_empty()));
    let joined: String = lines(&t)[0].iter().map(|e| e.1.text.as_str()).collect();
    assert_eq!(joined, "1.1 Text");
    // A tab wide enough for a space is unchanged: the glyph and the rest as extra width.
    let th = hanging(36 * PT, -36 * PT, None);
    let t = lay(vec![clause("1.1\tText")], &th);
    assert_eq!(lines(&t)[0][0].1.width.raw(), width("1.1 "));
}

// REQ: FOLIO-REQ-241
#[test]
fn a_tab_in_a_boxed_hanging_paragraph_counts_its_stops_from_the_inset_margin() {
    let boxed = |left: i64| {
        let mut th = hanging(left, -left, None);
        th.roles.get_mut("clause").unwrap().para.boxed = true;
        th
    };
    let th = boxed(18 * PT);
    let words = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu";
    let label = "Schedule 12";
    assert!(width(label) > 18 * PT);
    let t = lay(vec![clause(&format!("{label}\t{words} {words}"))], &th);
    check_invariants(&t);
    let ls = lines(&t);
    assert!(ls.len() >= 2);
    // The wrapped lines start at the indent inside the box: that gives the box inset.
    let inset = ls[1][0].0 - LEFT - 18 * PT;
    assert!(inset > 0, "{inset}");
    // The first line hangs back to the inset margin, and the label past the indent goes to the
    // next 36 point stop counted from that margin, not from the box edge.
    assert_eq!(ls[0][0].0 - LEFT, inset);
    let stop = (width(label) / (36 * PT) + 1) * 36 * PT;
    assert_eq!(x_of(&t, 0, "alpha") - LEFT, inset + stop);
    // A short label goes to the indent inside the box.
    let t = lay(vec![clause("1.1\tText")], &boxed(36 * PT));
    check_invariants(&t);
    assert_eq!(x_of(&t, 0, "Text") - LEFT, inset + 36 * PT);
}

// REQ: FOLIO-REQ-241
#[test]
fn a_second_tab_in_the_first_line_goes_to_the_next_default_stop() {
    let th = hanging(36 * PT, -36 * PT, None);
    let t = lay(vec![clause("1.1\tAlpha\tBeta")], &th);
    check_invariants(&t);
    assert_eq!(x_of(&t, 0, "Alpha") - LEFT, 36 * PT);
    assert_eq!(x_of(&t, 0, "Beta") - LEFT, 72 * PT);
    // Two tabs in a row: the indent, then the stop after it.
    let t = lay(vec![clause("1.1\t\tText")], &th);
    assert_eq!(x_of(&t, 0, "Text") - LEFT, 72 * PT);
}

// REQ: FOLIO-REQ-242
#[test]
fn a_tab_outside_the_first_line_of_a_hanging_paragraph_stays_a_space() {
    let th = hanging(36 * PT, -36 * PT, None);
    let same = |a: Vec<Block>, b: Vec<Block>| {
        assert_eq!(dump(&lay(a, &th)), dump(&lay(b, &th)));
    };
    // A plain paragraph, a first-line (not hanging) indent, a list item, a table cell, a
    // heading.
    same(
        vec![common::para("1.1\tText")],
        vec![common::para("1.1 Text")],
    );
    same(
        vec![common::list(true, &["a\tb"])],
        vec![common::list(true, &["a b"])],
    );
    same(
        vec![table(2, 0, vec![row(vec![cell("1.1\tText"), cell("x")])])],
        vec![table(2, 0, vec![row(vec![cell("1.1 Text"), cell("x")])])],
    );
    same(
        vec![common::heading(2, "1\tScope")],
        vec![common::heading(2, "1 Scope")],
    );
    let indented = hanging(0, 18 * PT, None);
    assert_eq!(
        dump(&lay(vec![clause("1.1\tText")], &indented)),
        dump(&lay(vec![clause("1.1 Text")], &indented))
    );
    // Right and centred hanging paragraphs keep the space.
    for a in [Align::Right, Align::Center] {
        let th = hanging(36 * PT, -36 * PT, Some(a));
        assert_eq!(
            dump(&lay(vec![clause("1.1\tText")], &th)),
            dump(&lay(vec![clause("1.1 Text")], &th))
        );
    }
}

// REQ: FOLIO-REQ-242
#[test]
fn a_tab_after_a_line_break_or_on_a_wrapped_line_stays_a_space() {
    let th = hanging(36 * PT, -36 * PT, None);
    let words = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda";
    let a = lay(vec![clause(&format!("1.1\t{words}\tmu nu xi"))], &th);
    let b = lay(vec![clause(&format!("1.1\t{words} mu nu xi"))], &th);
    assert!(lines(&a).len() >= 2);
    assert_eq!(dump(&a), dump(&b));
    let a = lay(vec![clause("1.1\tText\nsecond\tline")], &th);
    let b = lay(vec![clause("1.1\tText\nsecond line")], &th);
    assert_eq!(dump(&a), dump(&b));
}

// REQ: FOLIO-REQ-242
#[test]
fn a_tab_at_the_end_hangs_like_a_trailing_space() {
    let th = hanging(36 * PT, -36 * PT, None);
    let t = lay(vec![clause("1.1\t")], &th);
    check_invariants(&t);
    let l0 = &lines(&t)[0];
    assert_eq!(l0.len(), 1);
    assert_eq!(l0[0].1.text, "1.1");
    assert!(l0[0].1.space_after);
    let t = lay(vec![clause("\t")], &th);
    assert!(lines(&t).is_empty() || lines(&t)[0].iter().all(|e| e.1.text.trim().is_empty()));
}

// REQ: FOLIO-REQ-243
#[test]
fn a_justified_clause_stretches_only_the_text_after_the_tab() {
    let th = hanging(36 * PT, -36 * PT, Some(Align::Justify));
    let words = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu";
    let t = lay(vec![clause(&format!("1 1\t{words} {words}"))], &th);
    check_invariants(&t);
    let ls = lines(&t);
    assert!(ls.len() >= 3);
    // The space inside the label keeps its width; the text after the tab is at the indent and
    // the line is stretched to the right edge (180 points).
    assert_eq!(ls[0][0].1.text, "1 1 ");
    assert_eq!(ls[0][0].1.width.raw(), width("1 1 "));
    assert_eq!(x_of(&t, 0, "alpha") - LEFT, 36 * PT);
    let last = ls[0].last().unwrap();
    assert_eq!(last.0 + last.1.width.raw(), 180 * PT);
    for l in ls.iter().take(ls.len() - 1).skip(1) {
        let e = l.last().unwrap();
        assert_eq!(e.0 + e.1.width.raw(), 180 * PT);
    }
}

// REQ: FOLIO-REQ-243
#[test]
fn a_narrow_measure_clamps_the_tab_at_the_right_edge_and_wraps_the_text() {
    // Indent 150 of 160: the tab reaches 150; the word does not fit in the 10 points after it,
    // so it wraps to the indent (and, wider than the 10 point lines too, is cut by character).
    let th = hanging(150 * PT, -150 * PT, None);
    let t = lay(vec![clause("1.1\tTe")], &th);
    check_invariants(&t);
    let ls = lines(&t);
    assert_eq!(ls[0].len(), 1);
    assert_eq!(ls[0][0].1.text, "1.1");
    assert_eq!(x_of(&t, 1, "T") - LEFT, 150 * PT);
    // A label past every stop of the first line: the tab ends at the right edge (160), the text
    // wraps.
    let th = hanging(10 * PT, -10 * PT, None);
    let mut label = String::new();
    while width(&label) <= 148 * PT {
        label.push('n');
    }
    let w = width(&label);
    assert!(w > 144 * PT && w < 160 * PT, "{w}");
    let t = lay(vec![clause(&format!("{label}\tText"))], &th);
    check_invariants(&t);
    let ls = lines(&t);
    assert_eq!(ls.len(), 2);
    assert_eq!(x_of(&t, 1, "Text") - LEFT, 10 * PT);
    // A label wider than the first line wraps before the tab, which then stays a space.
    let long = format!("{label}{label}");
    let a = lay(vec![clause(&format!("{long} 1\tText"))], &th);
    let b = lay(vec![clause(&format!("{long} 1 Text"))], &th);
    assert_eq!(dump(&a), dump(&b));
}

// REQ: FOLIO-REQ-244
#[test]
fn many_tabs_are_bounded_and_deterministic() {
    let th = hanging(36 * PT, -36 * PT, None);
    let many = format!("1.1{}Text", "\t".repeat(20_000));
    let a = lay(vec![clause(&many)], &th);
    let b = lay(vec![clause(&many)], &th);
    check_invariants(&a);
    assert_eq!(dump(&a), dump(&b));
    // Past the right edge every further tab is zero wide and draws nothing: one line holds the
    // label, the tab glyphs that fit, and the text wraps.
    assert!(lines(&a).len() <= 3);
    // Work is counted, not timed: 200 000 tabs and 200 000 spaces after the label each lay out
    // under a budget of 800 items and 800 lines (the least whose text budget, 256 characters a
    // node, holds the 200 003 characters), so neither costs an item or a line per character;
    // the tabs draw no more items than the spaces (the run of zero-width tabs past the right
    // edge adds to one piece), on one page.
    let tight = Options {
        limits: tool_folio_core::Limits::default().with_max_cells(800),
        ..Options::default()
    };
    let run = |c: char| {
        let d = small(vec![clause(&format!(
            "1.1{}",
            c.to_string().repeat(200_000)
        ))]);
        let t = layout(&d, &Fonts::std14(), &th, &tight).unwrap();
        let items: usize = t.pages.iter().map(|p| p.items.len()).sum();
        (items, t.pages.len())
    };
    let (tabs, pages) = run('\t');
    let (spaces, _) = run(' ');
    assert_eq!(pages, 1);
    assert!(
        tabs <= spaces + 4 && tabs <= 16,
        "{tabs} items for tabs, {spaces} for spaces"
    );
    let opts = Options {
        limits: tool_folio_core::Limits::default().with_max_cells(1000),
        ..Options::default()
    };
    let huge = "\t".repeat(2_000_000);
    let r = layout(&small(vec![clause(&huge)]), &Fonts::std14(), &th, &opts);
    assert!(matches!(
        r,
        Err(tool_folio_core::FolioError::Limit("text size"))
    ));
    // Tabs mixed with line breaks and runs of other styles.
    let mixed: String = (0..5000)
        .map(|i| if i % 7 == 0 { '\n' } else { '\t' })
        .collect();
    let c = lay(vec![clause(&format!("x{mixed}y"))], &th);
    check_invariants(&c);
}

// REQ: FOLIO-REQ-244
#[test]
fn the_tab_works_with_the_embedded_faces_and_runs() {
    let th = hanging(36 * PT, -36 * PT, None);
    let fonts = Fonts::tinos(&tool_folio_core::Limits::default()).unwrap();
    let p = Block::Para(Para {
        role: "clause".into(),
        inlines: vec![
            Inline::Run {
                role: "bold".into(),
                text: "1.1".into(),
            },
            Inline::Text("\tText".into()),
        ],
        pagination: Pagination::default(),
        align: None,
    });
    let d = doc(vec![section(setup(200, 300, 20), vec![p])]);
    let t = layout(&d, &fonts, &th, &Options::default()).unwrap();
    check_invariants(&t);
    assert_eq!(x_of(&t, 0, "Text") - LEFT, 36 * PT);
}

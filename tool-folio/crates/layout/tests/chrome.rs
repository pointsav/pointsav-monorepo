// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Page chrome and forms of F5.11 in layout: rule blocks, three-slot lines, the cover page and
//! fill-in blanks, checked against positions worked out from the page geometry.

#![allow(
    clippy::cast_possible_wrap,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::similar_names,
    clippy::many_single_char_names,
    clippy::items_after_statements,
    clippy::needless_range_loop,
    clippy::unreadable_literal,
    clippy::panic,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines
)]

mod common;

use common::{doc, meta, para, pts, section, setup, text};
use tool_folio_core::{Emu, FolioError, Ink, EMU_PER_POINT};
use tool_folio_ir::{
    Block, Body, Cell, CellValue, Cover, Document, FieldKind, Inline, PageSetup, Row, RowRole,
    RuleWeight, Section, Slots, Table,
};
use tool_folio_layout::{layout, Fonts, Item, ItemKind, LineItem, Options, PageTree, Theme};

const PT: i64 = EMU_PER_POINT;
/// US Letter with one-inch margins: 468 points between the margins.
const MARGIN: i64 = 72;
const CONTENT: i64 = 468;

fn letter() -> PageSetup {
    setup(612, 792, MARGIN)
}

fn lay_with(d: &Document, theme: &Theme) -> Result<PageTree, FolioError> {
    layout(d, &Fonts::std14(), theme, &Options::default())
}

fn lay(d: &Document) -> PageTree {
    lay_with(d, &Theme::standard()).unwrap()
}

fn lines(t: &PageTree, page: usize) -> Vec<(&Item, LineItem)> {
    t.pages[page]
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::Line(l) => Some((i, *l)),
            _ => None,
        })
        .collect()
}

/// Text items of a page as `(x, baseline y, width, text)`.
fn words(t: &PageTree, page: usize) -> Vec<(i64, i64, i64, String)> {
    t.pages[page]
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::Text(x) => Some((i.x.raw(), i.y.raw(), x.width.raw(), x.text.clone())),
            _ => None,
        })
        .collect()
}

fn slots(left: &str, centre: &str, right: &str) -> Block {
    let side = |s: &str| if s.is_empty() { Vec::new() } else { text(s) };
    Block::Slots(Slots {
        role: String::new(),
        left: side(left),
        centre: side(centre),
        right: side(right),
    })
}

fn with_chrome(header: Vec<Block>, footer: Vec<Block>, body: Vec<Block>) -> Document {
    let mut s = section(letter(), body);
    s.header = header;
    s.footer = footer;
    doc(vec![s])
}

// REQ: FOLIO-REQ-126
#[test]
fn a_rule_is_a_line_across_the_content_width_with_the_weight_and_ink_of_the_theme() {
    let theme = Theme::standard();
    let w = &theme.chrome_rules;
    for (weight, want) in [
        (RuleWeight::Light, w.light),
        (RuleWeight::Medium, w.medium),
        (RuleWeight::Heavy, w.heavy),
    ] {
        let d = with_chrome(
            vec![para("Title"), Block::Rule(weight)],
            vec![],
            vec![para("Body")],
        );
        let t = lay(&d);
        let rules = lines(&t, 0);
        assert_eq!(rules.len(), 1);
        let (item, line) = &rules[0];
        assert_eq!(item.x, pts(MARGIN), "starts at the left margin");
        assert_eq!(line.w, pts(CONTENT), "spans the content width");
        assert_eq!(line.weight, want);
        assert_eq!(line.ink, Ink::Gray(128));
    }
    assert_eq!(
        [w.light.raw(), w.medium.raw(), w.heavy.raw()],
        [PT / 4, PT / 2, PT]
    );
}

// REQ: FOLIO-REQ-126
#[test]
fn a_rule_under_the_header_sits_below_its_text_and_above_the_body() {
    let d = with_chrome(
        vec![para("Header line"), Block::Rule(RuleWeight::Medium)],
        vec![],
        vec![para("Body line")],
    );
    let t = lay(&d);
    let w = words(&t, 0);
    let head = w.iter().find(|x| x.3 == "Header line").unwrap();
    let body = w.iter().find(|x| x.3 == "Body line").unwrap();
    let rule_y = lines(&t, 0)[0].0.y.raw();
    assert!(
        rule_y < head.1,
        "below the header baseline (y grows upward)"
    );
    assert!(rule_y > body.1, "above the body baseline");
    // The body starts the chrome gap below the rule's lower edge.
    let rule_bottom = rule_y - PT / 4;
    let ascent_gap = rule_bottom - body.1;
    assert!(
        ascent_gap >= 6 * PT,
        "at least the chrome gap to the body line"
    );
}

// REQ: FOLIO-REQ-126
#[test]
fn a_rule_above_the_footer_sits_above_its_text_and_the_formal_theme_is_black_only() {
    let d = with_chrome(
        vec![],
        vec![Block::Rule(RuleWeight::Heavy), para("Footer line")],
        vec![para("Body line")],
    );
    for theme in [Theme::standard(), Theme::formal()] {
        let t = lay_with(&d, &theme).unwrap();
        let foot = words(&t, 0)
            .into_iter()
            .find(|x| x.3 == "Footer line")
            .unwrap();
        let (item, line) = lines(&t, 0)[0];
        assert!(item.y.raw() > foot.1, "above the footer baseline");
        assert_eq!(line.weight, pts(1));
        let black = Ink::Gray(0);
        if theme == Theme::formal() {
            assert_eq!(
                line.ink, black,
                "the formal preset draws chrome rules in black only"
            );
        } else {
            assert_ne!(line.ink, black);
        }
    }
}

// REQ: FOLIO-REQ-126
#[test]
fn a_rule_in_the_body_is_an_artifact_and_a_non_positive_weight_is_a_bad_theme() {
    let d = doc(vec![section(
        letter(),
        vec![para("a"), Block::Rule(RuleWeight::Light), para("b")],
    )]);
    let t = lay(&d);
    let items = &t.pages[0].items;
    let rule = items
        .iter()
        .find(|i| matches!(i.kind, ItemKind::Line(_)))
        .unwrap();
    assert_eq!(rule.role, tool_folio_layout::StructRole::Artifact);
    let mut bad = Theme::standard();
    bad.chrome_rules.medium = Emu::ZERO;
    assert_eq!(
        lay_with(&d, &bad),
        Err(FolioError::Invalid("theme value out of range"))
    );
    let mut huge = Theme::standard();
    huge.chrome_rules.heavy = pts(73);
    assert!(huge.check().is_err());
}

// REQ: FOLIO-REQ-126
#[test]
fn slots_are_set_left_centre_and_right_on_one_baseline() {
    let d = with_chrome(
        vec![slots("Left", "Centre", "Right")],
        vec![],
        vec![para("Body")],
    );
    let t = lay(&d);
    let w: Vec<_> = words(&t, 0).into_iter().filter(|x| x.3 != "Body").collect();
    assert_eq!(w.len(), 3);
    let (l, c, r) = (&w[0], &w[1], &w[2]);
    assert_eq!(
        (l.3.as_str(), c.3.as_str(), r.3.as_str()),
        ("Left", "Centre", "Right")
    );
    assert_eq!(
        l.0,
        pts(MARGIN).raw(),
        "left slot starts at the left margin"
    );
    let mid = pts(MARGIN).raw() + pts(CONTENT).raw() / 2;
    assert!(
        (c.0 + c.2 / 2 - mid).abs() <= 1,
        "centre slot is centred on the content width"
    );
    assert_eq!(
        r.0 + r.2,
        pts(MARGIN + CONTENT).raw(),
        "right slot ends at the right margin"
    );
    assert_eq!((l.1, c.1), (r.1, r.1), "one baseline");
}

// REQ: FOLIO-REQ-126
#[test]
fn page_number_fields_sit_in_any_slot_and_resolve_per_page() {
    let field = |k| Inline::FieldRef(k);
    let numbered = Block::Slots(Slots {
        role: String::new(),
        left: vec![Inline::Text("Page ".into()), field(FieldKind::Page)],
        centre: vec![
            field(FieldKind::Page),
            Inline::Text(" of ".into()),
            field(FieldKind::NumPages),
        ],
        right: vec![Inline::Text("p".into()), field(FieldKind::Page)],
    });
    let body: Vec<Block> = (0..3)
        .flat_map(|i| {
            [
                para(&format!("page {i}")),
                Block::Break(tool_folio_ir::BreakKind::Page),
            ]
        })
        .collect();
    let d = with_chrome(vec![], vec![numbered], body);
    let t = lay(&d);
    assert_eq!(t.pages.len(), 3);
    for (i, expect) in [
        ("Page 1", "1 of 3", "p1"),
        ("Page 2", "2 of 3", "p2"),
        ("Page 3", "3 of 3", "p3"),
    ]
    .iter()
    .enumerate()
    {
        let chrome: Vec<_> = words(&t, i)
            .into_iter()
            .filter(|x| !x.3.starts_with("page"))
            .collect();
        let join = |from: i64, to: i64| -> String {
            chrome
                .iter()
                .filter(|x| x.0 >= from && x.0 < to)
                .map(|x| x.3.clone())
                .collect()
        };
        let third = pts(MARGIN).raw() + pts(CONTENT).raw() / 3;
        let two_thirds = pts(MARGIN).raw() + 2 * pts(CONTENT).raw() / 3;
        assert_eq!(join(0, third), expect.0);
        assert_eq!(join(third, two_thirds), expect.1);
        assert_eq!(join(two_thirds, i64::MAX), expect.2);
        // The centre slot is exactly centred, whatever the number.
        let c: Vec<_> = chrome
            .iter()
            .filter(|x| x.0 >= third && x.0 < two_thirds)
            .collect();
        let (from, to) = (c[0].0, c.last().map(|x| x.0 + x.2).unwrap());
        let mid = pts(MARGIN).raw() + pts(CONTENT).raw() / 2;
        assert!((i64::midpoint(from, to) - mid).abs() <= 1);
    }
}

// REQ: FOLIO-REQ-126
#[test]
fn slots_that_wrap_or_run_into_one_another_are_refused() {
    let long = "word ".repeat(150);
    let wraps = with_chrome(vec![slots(&long, "", "")], vec![], vec![para("b")]);
    assert_eq!(
        lay_with(&wraps, &Theme::standard()),
        Err(FolioError::Unsupported("a slot wraps onto a second line"))
    );
    let wide = "w".repeat(45);
    let crowded = with_chrome(vec![slots(&wide, "", &wide)], vec![], vec![para("b")]);
    assert_eq!(
        lay_with(&crowded, &Theme::standard()),
        Err(FolioError::Unsupported("slots overlap on their line"))
    );
    let body_page = doc(vec![section(
        letter(),
        vec![Block::Slots(Slots {
            role: String::new(),
            left: vec![Inline::FieldRef(FieldKind::Page)],
            centre: vec![],
            right: vec![],
        })],
    )]);
    assert_eq!(
        lay_with(&body_page, &Theme::standard()),
        Err(FolioError::Unsupported(
            "a page-number field in a slot of a body block"
        ))
    );
    // An all-empty line is one empty line, as an empty paragraph is.
    let empty = with_chrome(vec![slots("", "", "")], vec![], vec![para("b")]);
    assert!(lay_with(&empty, &Theme::standard()).is_ok());
}

fn cover() -> Cover {
    Cover {
        offset: pts(144),
        title: "Annual Report".into(),
        subtitle: "Year ended December 31".into(),
        date: "2026-03-04".into(),
        parties: vec![
            "Example Holdings Ltd.".into(),
            "Prepared by the Finance team".into(),
        ],
    }
}

fn covered(rest: Vec<Block>) -> Document {
    let mut s = Section::with_cover(letter(), &cover(), rest);
    s.header = vec![para("RUNNING HEADER")];
    s.footer = vec![slots("", "Page", "")];
    doc(vec![s])
}

// REQ: FOLIO-REQ-127
#[test]
fn a_cover_page_has_centred_lines_at_the_offset_and_no_header_or_footer() {
    let t = lay(&covered(vec![para("First body page")]));
    assert_eq!(t.pages.len(), 2, "cover, then the body");
    let first = words(&t, 0);
    let texts: Vec<&str> = first.iter().map(|x| x.3.as_str()).collect();
    assert_eq!(
        texts,
        [
            "Annual Report",
            "Year ended December 31",
            "2026-03-04",
            "Example Holdings Ltd.",
            "Prepared by the Finance team"
        ],
        "the four kinds of line and nothing else: no header, no footer"
    );
    let mid = pts(MARGIN).raw() + pts(CONTENT).raw() / 2;
    for (x, _, w, s) in &first {
        assert!((x + w / 2 - mid).abs() <= 1, "{s} is centred");
        assert_eq!(
            x - pts(MARGIN).raw() + (pts(MARGIN + CONTENT).raw() - x - w),
            pts(CONTENT).raw() - w
        );
    }
    let second: Vec<String> = words(&t, 1).into_iter().map(|x| x.3).collect();
    assert!(
        second.contains(&"RUNNING HEADER".to_string())
            && second.contains(&"First body page".to_string())
    );
    assert!(
        second.contains(&"Page".to_string()),
        "the footer is back on page 2"
    );
}

// REQ: FOLIO-REQ-127
#[test]
fn the_first_cover_line_starts_the_offset_below_the_top_of_the_content_area() {
    let with_offset = lay(&covered(vec![para("b")]));
    let mut c = cover();
    c.offset = Emu::ZERO;
    let mut s = Section::with_cover(letter(), &c, vec![para("b")]);
    s.header = vec![para("RUNNING HEADER")];
    let without = lay(&doc(vec![s]));
    let first_y = |t: &PageTree| words(t, 0)[0].1;
    assert_eq!(
        first_y(&without) - first_y(&with_offset),
        pts(144).raw(),
        "exactly the offset, in whole EMU"
    );
}

// REQ: FOLIO-REQ-127
#[test]
fn a_cover_alone_in_its_section_is_one_page_and_the_body_numbers_from_one() {
    let mut body = Section::new(letter(), vec![para("Body")]);
    body.restart_page_numbers = true;
    body.footer = vec![Block::Slots(Slots {
        role: String::new(),
        left: vec![],
        centre: vec![
            Inline::Text("Page ".into()),
            Inline::FieldRef(FieldKind::Page),
            Inline::Text(" of ".into()),
            Inline::FieldRef(FieldKind::NumPages),
        ],
        right: vec![],
    })];
    let d = Document {
        meta: meta(),
        body: Body::Flow(vec![
            Section::with_cover(letter(), &cover(), Vec::new()),
            body,
        ]),
    };
    let t = lay(&d);
    assert_eq!(t.pages.len(), 2, "no blank page after the cover");
    assert_eq!(t.pages[0].label, 1);
    assert_eq!(t.pages[1].label, 1, "the body restarts at 1");
    let footer: String = words(&t, 1)
        .into_iter()
        .filter(|x| x.3 != "Body")
        .map(|x| x.3)
        .collect();
    assert_eq!(footer, "Page 1 of 2");
}

fn blank_para(before: &str, w: i64, after: &str) -> Block {
    Block::Para(tool_folio_ir::Para {
        role: String::new(),
        inlines: vec![
            Inline::Text(before.into()),
            Inline::Blank(pts(w)),
            Inline::Text(after.into()),
        ],
        pagination: tool_folio_ir::Pagination::default(),
        align: None,
    })
}

// REQ: FOLIO-REQ-128
#[test]
fn a_blank_is_a_drawn_line_of_its_width_and_the_text_around_it_is_unchanged() {
    let t = lay(&doc(vec![section(
        letter(),
        vec![blank_para("Name: ", 100, " (print)")],
    )]));
    let w = words(&t, 0);
    assert_eq!(
        w.iter().map(|x| x.3.as_str()).collect::<Vec<_>>(),
        ["Name: ", " (print)"],
        "the blank adds no text"
    );
    let (item, line) = &lines(&t, 0)[0];
    assert_eq!(line.w, pts(100));
    assert_eq!(
        item.x.raw(),
        w[0].0 + w[0].2,
        "the line starts where the text before it ends"
    );
    assert_eq!(
        w[1].0,
        item.x.raw() + pts(100).raw(),
        "the text after it starts where the line ends"
    );
    assert!(item.y.raw() < w[0].1, "the line is under the baseline");
    assert_eq!(item.role, tool_folio_layout::StructRole::Artifact);
}

// REQ: FOLIO-REQ-128
#[test]
fn blanks_of_three_widths_are_three_lines_of_those_widths() {
    let d = doc(vec![section(
        letter(),
        vec![Block::Para(tool_folio_ir::Para {
            role: String::new(),
            inlines: vec![
                Inline::Text("A ".into()),
                Inline::Blank(pts(40)),
                Inline::Text(" B ".into()),
                Inline::Blank(pts(72)),
                Inline::Text(" C ".into()),
                Inline::Blank(Emu::from_raw(90 * PT + 1234)),
            ],
            pagination: tool_folio_ir::Pagination::default(),
            align: None,
        })],
    )]);
    let ws: Vec<i64> = lines(&lay(&d), 0).iter().map(|(_, l)| l.w.raw()).collect();
    assert_eq!(ws, [40 * PT, 72 * PT, 90 * PT + 1234]);
}

// REQ: FOLIO-REQ-128
#[test]
fn a_blank_that_does_not_fit_the_line_moves_to_the_next_one_and_one_wider_than_it_is_refused() {
    let d = doc(vec![section(
        setup(300, 400, 50),
        vec![blank_para("Some words that fill most of a line. ", 120, "")],
    )]);
    let t = lay(&d);
    let (item, _) = &lines(&t, 0)[0];
    let first = words(&t, 0)[0].clone();
    assert_eq!(
        item.x.raw(),
        pts(50).raw(),
        "the blank starts the second line"
    );
    assert!(item.y.raw() < first.1, "and is lower than the first");
    let too_wide = doc(vec![section(
        setup(300, 400, 50),
        vec![blank_para("x", 201, "")],
    )]);
    assert_eq!(
        lay_with(&too_wide, &Theme::standard()),
        Err(FolioError::Unsupported("glyph wider than its line"))
    );
}

// REQ: FOLIO-REQ-128
#[test]
fn a_blank_in_a_table_cell_is_a_line_inside_the_cell() {
    let row = Row {
        cells: vec![
            Cell {
                value: CellValue::Text("Signature".into()),
                span: 1,
                role: String::new(),
                align: None,
                indent: 0,
            },
            Cell {
                value: CellValue::Blank(pts(120)),
                span: 1,
                role: String::new(),
                align: None,
                indent: 0,
            },
        ],
        can_split: false,
        role: RowRole::Body,
    };
    let table = Block::Table(Table {
        columns: 2,
        column_specs: Vec::new(),
        repeat_header_rows: 0,
        rows: vec![row],
        rules_from_col: None,
    });
    let t = lay(&doc(vec![section(letter(), vec![table])]));
    let blanks: Vec<_> = lines(&t, 0)
        .into_iter()
        .filter(|(_, l)| l.w == pts(120))
        .collect();
    assert_eq!(blanks.len(), 1);
    let cell_left = pts(MARGIN + CONTENT / 2).raw();
    assert_eq!(
        blanks[0].0.x.raw(),
        cell_left + pts(3).raw(),
        "inside the second cell, after its padding"
    );
    let narrow = Block::Table(Table {
        columns: 2,
        column_specs: Vec::new(),
        repeat_header_rows: 0,
        rows: vec![Row {
            cells: vec![
                Cell {
                    value: CellValue::Text("x".into()),
                    span: 1,
                    role: String::new(),
                    align: None,
                    indent: 0,
                },
                Cell {
                    value: CellValue::Blank(pts(300)),
                    span: 1,
                    role: String::new(),
                    align: None,
                    indent: 0,
                },
            ],
            can_split: false,
            role: RowRole::Body,
        }],
        rules_from_col: None,
    });
    assert!(lay_with(
        &doc(vec![section(letter(), vec![narrow])]),
        &Theme::standard()
    )
    .is_err());
}

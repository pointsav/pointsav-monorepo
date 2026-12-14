// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The page-chrome and form model of F5.11: rule blocks, slots, blanks, the cover builder
//! (validation bounds, dump, capability matrix).

#![allow(
    clippy::too_many_lines,
    clippy::cast_possible_wrap,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::similar_names,
    clippy::many_single_char_names,
    clippy::items_after_statements,
    clippy::needless_range_loop,
    clippy::unreadable_literal,
    clippy::panic,
    clippy::arithmetic_side_effects,
    clippy::unwrap_used,
    clippy::indexing_slicing
)]

use tool_folio_core::{Emu, FolioError, Limits, EMU_PER_POINT};
use tool_folio_ir::{
    check_target, dump, features, support, validate, Align, Block, Body, BreakKind, Cell,
    CellValue, Cover, Document, Feature, Inline, Meta, PageSetup, Pagination, Para, Row, RowRole,
    RuleWeight, Section, Sheet, Slots, Support, Table, Target, COVER_DATE_ROLE, COVER_PARTY_ROLE,
    COVER_SUBTITLE_ROLE, COVER_TITLE_ROLE, MAX_BLANK_POINTS, MAX_SPACER_POINTS,
};

fn pts(n: i64) -> Emu {
    Emu::from_raw(n * EMU_PER_POINT)
}

fn page() -> PageSetup {
    PageSetup {
        width: pts(500),
        height: pts(700),
        margin: pts(36),
    }
}

fn meta() -> Meta {
    Meta {
        title: "T".into(),
        author: "A".into(),
        date: "2026-11-21".into(),
        lang: "en".into(),
    }
}

fn doc(blocks: Vec<Block>) -> Document {
    Document {
        meta: meta(),
        body: Body::Flow(vec![Section::new(page(), blocks)]),
    }
}

fn para(inlines: Vec<Inline>) -> Block {
    Block::Para(Para {
        role: String::new(),
        inlines,
        pagination: Pagination::default(),
        align: None,
    })
}

fn check(blocks: Vec<Block>) -> Result<(), FolioError> {
    validate(&doc(blocks), &Limits::default())
}

// REQ: FOLIO-REQ-132
#[test]
fn a_blank_is_at_least_a_point_and_at_most_the_bound_in_a_paragraph_a_slot_and_a_cell() {
    assert_eq!(MAX_BLANK_POINTS, 720);
    let bad = Err(FolioError::Invalid("blank width out of range"));
    for w in [
        pts(1),
        pts(MAX_BLANK_POINTS),
        Emu::from_raw(EMU_PER_POINT + 1),
    ] {
        assert_eq!(check(vec![para(vec![Inline::Blank(w)])]), Ok(()), "{w:?}");
    }
    for w in [
        Emu::ZERO,
        Emu::from_raw(EMU_PER_POINT - 1),
        pts(MAX_BLANK_POINTS + 1),
        Emu::from_raw(-1),
    ] {
        assert_eq!(
            check(vec![para(vec![Inline::Blank(w)])]),
            bad,
            "paragraph {w:?}"
        );
        let slot = Block::Slots(Slots {
            role: String::new(),
            left: vec![],
            centre: vec![Inline::Blank(w)],
            right: vec![],
        });
        assert_eq!(check(vec![slot]), bad, "slot {w:?}");
        let list = Block::List(tool_folio_ir::List {
            numbering: 1,
            ordered: false,
            items: vec![vec![Inline::Blank(w)]],
        });
        assert_eq!(check(vec![list]), bad, "list {w:?}");
        let cell = Cell {
            value: CellValue::Blank(w),
            span: 1,
            role: String::new(),
            align: None,
            indent: 0,
        };
        let t = Table {
            columns: 1,
            column_specs: Vec::new(),
            repeat_header_rows: 0,
            rows: vec![Row {
                cells: vec![cell],
                can_split: true,
                role: RowRole::Body,
            }],
            rules_from_col: None,
        };
        assert_eq!(check(vec![Block::Table(t)]), bad, "cell {w:?}");
    }
    // Chrome is checked like the body.
    let mut s = Section::new(page(), vec![]);
    s.header = vec![para(vec![Inline::Blank(Emu::ZERO)])];
    let d = Document {
        meta: meta(),
        body: Body::Flow(vec![s]),
    };
    assert_eq!(validate(&d, &Limits::default()), bad);
}

// REQ: FOLIO-REQ-132
#[test]
fn a_blank_cell_in_a_sheet_is_an_empty_cell_and_cannot_hold_a_formula() {
    let cell = |value| Cell {
        value,
        span: 1,
        role: String::new(),
        align: None,
        indent: 0,
    };
    let sheet = |value, formula: bool| {
        let mut s = Sheet {
            name: "S".into(),
            columns: 1,
            ..Sheet::default()
        };
        s.rows = vec![Row {
            cells: vec![cell(value)],
            can_split: true,
            role: RowRole::Body,
        }];
        if formula {
            s.formulas = vec![tool_folio_ir::Formula {
                row: 0,
                col: 0,
                text: "1+1".into(),
            }];
        }
        Document {
            meta: meta(),
            body: Body::Workbook(vec![s]),
        }
    };
    assert_eq!(
        validate(&sheet(CellValue::Blank(pts(10)), false), &Limits::default()),
        Ok(())
    );
    assert_eq!(
        validate(&sheet(CellValue::Blank(pts(10)), true), &Limits::default()),
        Err(FolioError::Invalid("formula cell needs a cached value"))
    );
    assert_eq!(
        check_target(&sheet(CellValue::Blank(pts(10)), false), Target::Xlsx).unwrap(),
        ["a blank is an empty cell in a sheet"]
    );
    assert_eq!(
        check_target(&sheet(CellValue::Blank(pts(10)), false), Target::Csv).unwrap(),
        ["a blank is an empty field in CSV"]
    );
}

// REQ: FOLIO-REQ-132
#[test]
fn the_matrix_has_a_row_for_every_new_feature_and_target() {
    use Support::{Degraded, Native, Rejected};
    for f in [Feature::Rule, Feature::Slots] {
        let row: Vec<_> = [
            Target::Pdf,
            Target::Docx,
            Target::Html,
            Target::Xlsx,
            Target::Csv,
        ]
        .iter()
        .map(|t| support(f, *t))
        .collect();
        assert_eq!(&row[..3], [Native; 3], "{f:?}");
        assert!(row[3..].iter().all(|s| matches!(s, Rejected(_))), "{f:?}");
    }
    assert_eq!(support(Feature::FirstPage, Target::Pdf), Native);
    assert_eq!(support(Feature::FirstPage, Target::Docx), Native);
    assert!(
        matches!(support(Feature::FirstPage, Target::Html), Degraded(n) if n.contains("first-page"))
    );
    assert!(matches!(
        support(Feature::FirstPage, Target::Xlsx),
        Rejected(_)
    ));
    assert_eq!(
        [
            support(Feature::Blank, Target::Pdf),
            support(Feature::Blank, Target::Docx),
            support(Feature::Blank, Target::Html)
        ],
        [Native; 3]
    );
    assert!(matches!(support(Feature::Blank, Target::Xlsx), Degraded(_)));
    assert!(matches!(support(Feature::Blank, Target::Csv), Degraded(_)));
    for t in [Target::Pdf, Target::Docx, Target::Html] {
        assert_eq!(
            support(Feature::ImagePng, t),
            Native,
            "DOCX images are written now: {t:?}"
        );
        assert_eq!(support(Feature::ImageJpeg, t), Native);
    }
}

// REQ: FOLIO-REQ-132
#[test]
fn features_report_rules_slots_blanks_and_a_first_page() {
    let none = features(&doc(vec![para(vec![Inline::Text("x".into())])]));
    for f in [
        Feature::Rule,
        Feature::Slots,
        Feature::Blank,
        Feature::FirstPage,
    ] {
        assert!(!none.contains(&f), "{f:?}");
    }
    let f = features(&doc(vec![Block::Rule(RuleWeight::Light)]));
    assert!(f.contains(&Feature::Rule));
    let f = features(&doc(vec![Block::Slots(Slots {
        role: String::new(),
        left: vec![],
        centre: vec![Inline::FieldRef(tool_folio_ir::FieldKind::Page)],
        right: vec![],
    })]));
    assert!(
        f.contains(&Feature::Slots) && f.contains(&Feature::PageFields),
        "inlines of a slot count"
    );
    let f = features(&doc(vec![para(vec![Inline::Blank(pts(9))])]));
    assert!(f.contains(&Feature::Blank));
    let mut s = Section::new(page(), vec![]);
    s.different_first_page = true;
    let d = Document {
        meta: meta(),
        body: Body::Flow(vec![s]),
    };
    assert!(features(&d).contains(&Feature::FirstPage));
    let cell = Cell {
        value: CellValue::Blank(pts(9)),
        span: 1,
        role: String::new(),
        align: None,
        indent: 0,
    };
    let t = Table {
        columns: 1,
        column_specs: Vec::new(),
        repeat_header_rows: 0,
        rows: vec![Row {
            cells: vec![cell],
            can_split: true,
            role: RowRole::Body,
        }],
        rules_from_col: None,
    };
    assert!(features(&doc(vec![Block::Table(t)])).contains(&Feature::Blank));
}

// REQ: FOLIO-REQ-132
#[test]
fn the_dump_shows_the_new_blocks_and_inlines_only_when_they_are_used() {
    let plain = dump(&doc(vec![para(vec![Inline::Text("x".into())])]));
    for needle in ["rule", "slots", "blank"] {
        assert!(!plain.contains(needle), "{needle}");
    }
    let d = dump(&doc(vec![
        Block::Rule(RuleWeight::Heavy),
        Block::Slots(Slots {
            role: "r".into(),
            left: vec![Inline::Text("L".into())],
            centre: vec![],
            right: vec![Inline::Blank(pts(2))],
        }),
        para(vec![Inline::Blank(pts(1))]),
    ]));
    assert!(d.contains("rule Heavy"), "{d}");
    assert!(
        d.contains(&format!(
            "slots role=\"r\" left=[t\"L\"] centre=[] right=[blank{}]",
            2 * EMU_PER_POINT
        )),
        "{d}"
    );
    assert!(d.contains(&format!("[blank{EMU_PER_POINT}]")));
}

fn cover() -> Cover {
    Cover {
        offset: pts(100),
        title: "T".into(),
        subtitle: String::new(),
        date: "D".into(),
        parties: vec!["P1".into(), "P2".into()],
    }
}

fn text_of(b: &Block) -> (String, String, Option<Align>) {
    let Block::Para(p) = b else {
        panic!("not a paragraph")
    };
    let Inline::Text(t) = &p.inlines[0] else {
        panic!()
    };
    (p.role.clone(), t.clone(), p.align)
}

// REQ: FOLIO-REQ-127
#[test]
fn a_cover_is_a_spacer_and_centred_role_lines_skipping_what_is_empty() {
    let blocks = cover().blocks();
    assert_eq!(blocks[0], Block::Spacer(pts(100)));
    let lines: Vec<_> = blocks[1..].iter().map(text_of).collect();
    let c = Some(Align::Center);
    assert_eq!(
        lines,
        [
            (COVER_TITLE_ROLE.to_string(), "T".to_string(), c),
            (COVER_DATE_ROLE.to_string(), "D".to_string(), c),
            (COVER_PARTY_ROLE.to_string(), "P1".to_string(), c),
            (COVER_PARTY_ROLE.to_string(), "P2".to_string(), c),
        ],
        "the empty subtitle is skipped"
    );
    let mut full = cover();
    full.subtitle = "S".into();
    full.offset = Emu::ZERO;
    let b = full.blocks();
    assert_eq!(text_of(&b[1]).0, COVER_SUBTITLE_ROLE);
    assert!(
        !matches!(b[0], Block::Spacer(_)),
        "no spacer for a zero offset"
    );
    assert_eq!(check(cover().blocks()), Ok(()));
    let mut too_far = cover();
    too_far.offset = pts(MAX_SPACER_POINTS + 1);
    assert_eq!(
        check(too_far.blocks()),
        Err(FolioError::Invalid("spacer height out of range"))
    );
}

// REQ: FOLIO-REQ-127
#[test]
fn a_section_with_a_cover_has_a_chrome_free_first_page_and_a_break_only_when_more_follows() {
    let alone = Section::with_cover(page(), &cover(), Vec::new());
    assert!(alone.different_first_page && alone.first_header.is_empty());
    assert_eq!(
        alone.first_footer,
        Some(Vec::new()),
        "an empty first footer: none, not the section's footer"
    );
    assert!(
        !alone.blocks.iter().any(|b| matches!(b, Block::Break(_))),
        "no trailing break, so no blank page"
    );
    let more = Section::with_cover(
        page(),
        &cover(),
        vec![para(vec![Inline::Text("body".into())])],
    );
    let n = more.blocks.len();
    assert_eq!(more.blocks[n - 2], Block::Break(BreakKind::Page));
    assert!(matches!(&more.blocks[n - 1], Block::Para(_)));
}

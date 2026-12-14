// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The synthetic documents of the accountants' acceptance tests: a three-column statement and a
//! legal paragraph set (justified, italic, fixed leading, indent, spacer), with the theme they use.

#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines
)]

pub(crate) mod binder;

use tool_folio_core::{Emu, EMU_PER_POINT};
use tool_folio_ir::{
    Align, Block, Body, BreakKind, Cell, CellValue, ColWidth, ColumnSpec, Cover, Document,
    FieldKind, Image, ImageFormat, Inline, Meta, PageSetup, Pagination, Para, Row, RowRole,
    RuleWeight, Section, Slots, Table,
};
use tool_folio_layout::{Family, ParaStyle, RoleStyle, Theme};

pub(crate) const PT: i64 = EMU_PER_POINT;

/// Leading of the `legal` role: 14 pt.
pub(crate) const LEADING_PT: i64 = 14;
/// Left indent of the `legal` role: 14.2 pt in EMU.
pub(crate) const INDENT_EMU: i64 = 180_340;
/// The spacer between the paragraphs: 12 pt.
pub(crate) const SPACER_PT: i64 = 12;

pub(crate) fn pts(n: i64) -> Emu {
    Emu::from_raw(n * PT)
}

fn meta() -> Meta {
    Meta {
        title: "Synthetic".into(),
        author: "Synthetic".into(),
        date: "2026-03-04".into(),
        lang: "en".into(),
    }
}

/// The formal serif theme with a `legal` paragraph role and an italic `see` role.
pub(crate) fn accountant_theme() -> Theme {
    let mut t = Theme::formal();
    t.body_family = Family::Serif;
    t.roles.insert(
        "legal".into(),
        RoleStyle {
            para: ParaStyle {
                align: Some(Align::Justify),
                indent_left: Emu::from_raw(INDENT_EMU),
                leading: Some(pts(LEADING_PT)),
                space_after: Some(pts(8)),
                ..ParaStyle::default()
            },
            ..RoleStyle::default()
        },
    );
    t.roles.insert(
        "see".into(),
        RoleStyle {
            italic: true,
            ..RoleStyle::default()
        },
    );
    t
}

pub(crate) const LEGAL: &str = "WHEREAS the parties wish to record the terms on which the \
company will issue shares to the subscriber, and WHEREAS the directors have resolved that the \
issue is in the interests of the company, the parties agree as set out in the schedules to this \
agreement, each of which forms part of it and is to be read with the notes that accompany it.";

fn para(role: &str, inlines: Vec<Inline>, align: Option<Align>) -> Block {
    Block::Para(Para {
        role: role.into(),
        inlines,
        pagination: Pagination::default(),
        align,
    })
}

/// A justified paragraph, an italic "see notes" line, a spacer and a second paragraph.
pub(crate) fn paragraph_doc() -> Document {
    Document {
        meta: meta(),
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: pts(612),
                height: pts(792),
                margin: pts(72),
            },
            vec![
                para("legal", vec![Inline::Text(LEGAL.into())], None),
                para(
                    "",
                    vec![Inline::Run {
                        role: "see".into(),
                        text: "see notes".into(),
                    }],
                    None,
                ),
                Block::Spacer(pts(SPACER_PT)),
                para(
                    "legal",
                    vec![Inline::Text(LEGAL.into())],
                    Some(Align::Justify),
                ),
            ],
        )]),
    }
}

fn cell(text: &str, number: bool, indent: u8) -> Cell {
    Cell {
        value: match (text.is_empty(), number) {
            (true, _) => CellValue::Empty,
            (false, true) => CellValue::Number(text.into()),
            (false, false) => CellValue::Text(text.into()),
        },
        span: 1,
        role: String::new(),
        align: None,
        indent,
    }
}

/// A statement: label, notes and one money column, with a banner, an opening balance, indented
/// lines, a subtotal and a grand total. The rules span the money column only.
pub(crate) fn statement_doc() -> Document {
    let row = |role, label: &str, indent, note: &str, amount: &str| Row {
        cells: vec![
            cell(label, false, indent),
            cell(note, false, 0),
            cell(amount, true, 0),
        ],
        can_split: true,
        role,
    };
    let spec = |p| ColumnSpec {
        width: ColWidth::Percent(p),
        align: None,
    };
    let table = Table {
        columns: 3,
        column_specs: vec![spec(6000), spec(1500), spec(2500)],
        repeat_header_rows: 1,
        rows: vec![
            row(
                RowRole::Body,
                "Statement of financial position",
                0,
                "Note",
                "2026",
            ),
            row(RowRole::Banner, "Assets", 0, "", ""),
            row(RowRole::Opening, "Opening balance", 0, "", "100.00"),
            row(RowRole::Body, "Cash", 1, "3", "250.00"),
            row(RowRole::Body, "Receivables", 1, "4", "75.00"),
            row(RowRole::Subtotal, "Current assets", 0, "", "325.00"),
            row(RowRole::Body, "Equipment", 1, "5", "400.00"),
            row(RowRole::Total, "Total assets", 0, "", "725.00"),
        ],
        rules_from_col: Some(2),
    };
    Document {
        meta: meta(),
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: pts(612),
                height: pts(792),
                margin: pts(72),
            },
            vec![Block::Table(table)],
        )]),
    }
}

const PNG: &[u8] = include_bytes!("../../../pdf/tests/data/gray16-trns.png");
const JPEG: &[u8] = include_bytes!("../../../pdf/tests/data/rgb-baseline.jpg");

fn slots_line(left: Vec<Inline>, centre: Vec<Inline>, right: Vec<Inline>) -> Block {
    Block::Slots(Slots {
        role: String::new(),
        left,
        centre,
        right,
    })
}

fn t(s: &str) -> Vec<Inline> {
    vec![Inline::Text(s.into())]
}

/// A cover section, then a body section of three pages with a three-slot header closed by a rule,
/// a footer opened by a rule that holds `Page x of N` in the centre slot, report blanks in a
/// paragraph and in table cells, and two images. The body restarts its numbering at 1.
pub(crate) fn chrome_doc() -> Document {
    let page = PageSetup {
        width: pts(612),
        height: pts(792),
        margin: pts(72),
    };
    let cover = Cover {
        offset: pts(144),
        title: "Compilation Report".into(),
        subtitle: "For the year ended December 31, 2026".into(),
        date: "2027-02-01".into(),
        parties: vec![
            "Example Holdings Ltd.".into(),
            "Example & Partners LLP".into(),
        ],
    };
    let blank_row = |label: &str, w: i64| Row {
        cells: vec![
            cell(label, false, 0),
            Cell {
                value: CellValue::Blank(pts(w)),
                span: 1,
                role: String::new(),
                align: None,
                indent: 0,
            },
        ],
        can_split: false,
        role: RowRole::Body,
    };
    let img = |format, data: &[u8], alt: &str| {
        Block::Image(Image {
            alt_text: alt.into(),
            decorative: false,
            format,
            data: data.to_vec(),
            width: Some(pts(120)),
            height: None,
        })
    };
    let body_blocks = vec![
        para(
            "",
            vec![
                Inline::Text("Signed by ".into()),
                Inline::Blank(pts(150)),
                Inline::Text(" on ".into()),
                Inline::Blank(pts(80)),
                Inline::Text(" at ".into()),
                Inline::Blank(pts(100)),
                Inline::Text(" (place).".into()),
            ],
            None,
        ),
        Block::Table(Table {
            columns: 2,
            column_specs: Vec::new(),
            repeat_header_rows: 0,
            rows: vec![blank_row("Director", 140), blank_row("Date", 90)],
            rules_from_col: None,
        }),
        img(ImageFormat::Png, PNG, "A synthetic test image"),
        Block::Break(BreakKind::Page),
        para("", t("Second page."), None),
        img(ImageFormat::Jpeg, JPEG, "A synthetic photograph"),
        Block::Break(BreakKind::Page),
        para("", t("Third page."), None),
    ];
    let mut body = Section::new(page, body_blocks);
    body.restart_page_numbers = true;
    body.header = vec![
        slots_line(
            t("Example Holdings Ltd."),
            t("Statement of work"),
            t("Draft"),
        ),
        Block::Rule(RuleWeight::Medium),
    ];
    body.footer = vec![
        Block::Rule(RuleWeight::Light),
        slots_line(
            Vec::new(),
            vec![
                Inline::Text("Page ".into()),
                Inline::FieldRef(FieldKind::Page),
                Inline::Text(" of ".into()),
                Inline::FieldRef(FieldKind::NumPages),
            ],
            Vec::new(),
        ),
    ];
    Document {
        meta: meta(),
        body: Body::Flow(vec![Section::with_cover(page, &cover, Vec::new()), body]),
    }
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The binder document of F5.12: paragraph boxes in three roles, a long box cut by a page, a table, a
//! binding margin that differs from the other three, a landscape section with its own side margins and a
//! section with the uniform margin. Synthetic text only.

#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines
)]

use super::{accountant_theme, pts};
use tool_folio_ir::{
    Align, Block, Body, Cell, CellValue, ColWidth, ColumnSpec, Document, Heading, Inline, Margins,
    Meta, PageSetup, Pagination, Para, Row, RowRole, Section, Slots, Table,
};
use tool_folio_layout::{ParaStyle, RoleStyle, Theme};

fn text(s: &str) -> Vec<Inline> {
    vec![Inline::Text(s.into())]
}

fn para(role: &str, s: &str) -> Block {
    Block::Para(Para {
        role: role.into(),
        inlines: text(s),
        pagination: Pagination::default(),
        align: None,
    })
}

fn cell(s: &str, number: bool) -> Cell {
    Cell {
        value: if number {
            CellValue::Number(s.into())
        } else {
            CellValue::Text(s.into())
        },
        span: 1,
        role: String::new(),
        align: None,
        indent: 0,
    }
}

/// The formal serif theme with three boxed roles: a notice, an indented notice and a hanging one.
pub(crate) fn binder_theme() -> Theme {
    let mut t = accountant_theme();
    let boxed = |indent: i64, first: i64| RoleStyle {
        para: ParaStyle {
            boxed: true,
            indent_left: pts(indent),
            first_line: pts(first),
            space_after: Some(pts(8)),
            ..ParaStyle::default()
        },
        ..RoleStyle::default()
    };
    t.roles.insert("notice".into(), boxed(0, 0));
    t.roles.insert("notice-in".into(), boxed(24, 0));
    t.roles.insert("notice-hang".into(), boxed(30, -12));
    t
}

const NOTICE: &str = "This binder is a synthetic example. The schedule that follows lists \
the items of the sample register and is not a statement of any real holding.";

fn long_notice() -> String {
    (0..90)
        .map(|i| format!("clause{i} of the sample register"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Three sections: a small page with a wide binding margin (a table, boxes of three kinds, one of them
/// cut by a page), a landscape page with its own per-side margins, and a page with the uniform margin.
pub(crate) fn binder_doc() -> Document {
    let table = Table {
        columns: 3,
        column_specs: vec![
            ColumnSpec {
                width: ColWidth::Percent(4000),
                align: None,
            },
            ColumnSpec {
                width: ColWidth::Percent(3000),
                align: Some(Align::Center),
            },
            ColumnSpec {
                width: ColWidth::Percent(3000),
                align: Some(Align::Right),
            },
        ],
        repeat_header_rows: 1,
        rows: vec![
            Row {
                cells: vec![
                    cell("Item", false),
                    cell("Part", false),
                    cell("Count", false),
                ],
                can_split: false,
                role: RowRole::Body,
            },
            Row {
                cells: vec![cell("Sample A", false), cell("1", true), cell("12", true)],
                can_split: true,
                role: RowRole::Body,
            },
            Row {
                cells: vec![cell("Sample B", false), cell("2", true), cell("34", true)],
                can_split: true,
                role: RowRole::Body,
            },
        ],
        rules_from_col: None,
    };
    let first = Section::new(
        PageSetup {
            width: pts(400),
            height: pts(300),
            margin: pts(36),
        },
        vec![
            Block::Heading(Heading {
                level: 1,
                inlines: text("Binder notice"),
                pagination: Pagination::default(),
            }),
            para("notice", NOTICE),
            para("notice", "A second notice shares the box of the first."),
            para("", "A plain paragraph between the boxes."),
            para("notice-in", "An indented notice with a box of its own."),
            para("notice-hang", "A notice with a hanging first line."),
            Block::Table(table),
            para("notice", &long_notice()),
        ],
    )
    .with_margins(Margins {
        top: pts(30),
        right: pts(24),
        bottom: pts(40),
        left: pts(60),
    });
    let mut first = first;
    first.footer = vec![Block::Slots(Slots {
        role: String::new(),
        left: text("Binder"),
        centre: Vec::new(),
        right: text("Synthetic"),
    })];
    let second = Section::new(
        PageSetup {
            width: pts(500),
            height: pts(280),
            margin: pts(36),
        },
        vec![para("notice", "A landscape page with its own margins.")],
    )
    .with_margins(Margins {
        top: pts(40),
        right: pts(50),
        bottom: pts(60),
        left: pts(70),
    });
    let third = Section::new(
        PageSetup {
            width: pts(400),
            height: pts(300),
            margin: pts(36),
        },
        vec![para("notice", "A page with the uniform margin.")],
    );
    Document {
        meta: Meta {
            title: "Binder".into(),
            author: "Synthetic".into(),
            date: "2026-03-04".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![first, second, third]),
    }
}

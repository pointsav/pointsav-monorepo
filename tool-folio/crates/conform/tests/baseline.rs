// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! A document that uses none of the formatting features added in F5.10 renders to the same bytes
//! as before them (REQ-112): the digests below were taken on the tree at commit dc83792d6, before
//! the formatting core existed, and every writer must still produce them.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::too_many_lines
)]

mod fixtures;

use tool_folio_codec::sha256_hex;
use tool_folio_core::{Emu, Limits};
use tool_folio_docx::render_docx;
use tool_folio_html::{render_html, RenderOptions as HtmlOptions};
use tool_folio_ir::{
    dump, Align, Block, Body, Cell, CellValue, ColWidth, ColumnSpec, Document, Heading, Inline,
    List, Meta, PageSetup, Pagination, Para, Row, Section, Table,
};
use tool_folio_layout::{dump as layout_dump, layout, Fonts, Options, RoleStyle, Theme};
use tool_folio_pdf::{render_pdf, RenderOptions};

fn pts(n: i64) -> Emu {
    Emu::from_points(n).unwrap()
}

fn cell(v: CellValue, span: u32, role: &str, align: Option<Align>) -> Cell {
    Cell {
        value: v,
        span,
        role: role.into(),
        align,
        indent: 0,
    }
}

fn text(s: &str) -> Vec<Inline> {
    vec![Inline::Text(s.into())]
}

/// A document with headings, roles, a list, a table with specs, spans and header rows, and a
/// second section: every feature that existed before F5.10 and none that came with it.
fn baseline_doc() -> Document {
    let table = Table {
        columns: 3,
        column_specs: vec![
            ColumnSpec {
                width: ColWidth::Percent(5000),
                align: None,
            },
            ColumnSpec {
                width: ColWidth::Percent(2000),
                align: Some(Align::Center),
            },
            ColumnSpec {
                width: ColWidth::Auto,
                align: Some(Align::Right),
            },
        ],
        repeat_header_rows: 1,
        rows: vec![
            Row {
                cells: vec![
                    cell(CellValue::Text("Item".into()), 1, "", None),
                    cell(CellValue::Text("Note".into()), 1, "", None),
                    cell(CellValue::Text("Amount".into()), 1, "", None),
                ],
                can_split: false,
                role: tool_folio_ir::RowRole::Body,
            },
            Row {
                cells: vec![
                    cell(CellValue::Text("Revenue".into()), 1, "bold", None),
                    cell(CellValue::Number("3".into()), 1, "", None),
                    cell(CellValue::Number("1234.50".into()), 1, "", None),
                ],
                can_split: true,
                role: tool_folio_ir::RowRole::Body,
            },
            Row {
                cells: vec![
                    cell(CellValue::Text("A spanning caption".into()), 2, "", None),
                    cell(CellValue::Text("(36.00)".into()), 1, "", None),
                ],
                can_split: true,
                role: tool_folio_ir::RowRole::Body,
            },
        ],
        rules_from_col: None,
    };
    let blocks = vec![
        Block::Heading(Heading {
            level: 1,
            inlines: text("Statement of position"),
            pagination: Pagination::default(),
        }),
        Block::Para(Para {
            role: "strong".into(),
            inlines: vec![
                Inline::Text("Plain and ".into()),
                Inline::Run {
                    role: "bold".into(),
                    text: "bold".into(),
                },
                Inline::Link {
                    target: "https://example.org/a".into(),
                    text: " a link".into(),
                },
            ],
            pagination: Pagination {
                keep_with_next: true,
                widow_orphan: true,
                page_break_before: false,
            },
         align: None,}),
        Block::List(List {
            numbering: 1,
            ordered: true,
            items: vec![text("first item"), text("second item")],
        }),
        Block::Table(table),
        Block::Para(Para {
            role: String::new(),
            inlines: text("The closing paragraph is long enough to wrap onto a second line of the narrow page."),
            pagination: Pagination::default(),
         align: None,}),
    ];
    let page = PageSetup {
        width: pts(300),
        height: pts(260),
        margin: pts(24),
    };
    let mut first = Section::new(page, blocks);
    first.footer = vec![Block::Para(Para {
        role: String::new(),
        inlines: vec![
            Inline::Text("p. ".into()),
            Inline::FieldRef(tool_folio_ir::FieldKind::Page),
        ],
        pagination: Pagination::default(),
        align: None,
    })];
    let second = Section::new(
        page,
        vec![Block::Para(Para {
            role: String::new(),
            inlines: text("Second section."),
            pagination: Pagination::default(),
            align: None,
        })],
    );
    Document {
        meta: Meta {
            title: "Baseline".into(),
            author: "Synthetic".into(),
            date: "2026-01-01".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![first, second]),
    }
}

fn theme() -> Theme {
    let mut t = Theme::standard();
    t.roles.insert(
        "accent".into(),
        RoleStyle {
            bold: true,
            size: Some(pts(12)),
            ..RoleStyle::default()
        },
    );
    t
}

fn digest(s: &[u8]) -> String {
    sha256_hex(s)
}

// REQ: FOLIO-REQ-112
#[test]
fn a_document_without_the_new_formatting_renders_to_its_old_bytes() {
    let d = baseline_doc();
    let th = theme();
    let lim = Limits::default();
    let std = Fonts::std14();
    let tinos = Fonts::tinos(&lim).unwrap();
    let opts = RenderOptions::default();
    let plain = RenderOptions {
        tagged: false,
        ..RenderOptions::default()
    };
    let tree = layout(&d, &std, &th, &Options::default()).unwrap();
    let got = [
        ("ir dump", digest(dump(&d).as_bytes())),
        ("layout dump std14", digest(layout_dump(&tree).as_bytes())),
        (
            "pdf std14 tagged",
            digest(&render_pdf(&d, &std, &th, &opts).unwrap()),
        ),
        (
            "pdf std14 plain",
            digest(&render_pdf(&d, &std, &th, &plain).unwrap()),
        ),
        (
            "pdf tinos tagged",
            digest(&render_pdf(&d, &tinos, &th, &opts).unwrap()),
        ),
        ("docx", digest(&render_docx(&d, &lim).unwrap())),
        (
            "html",
            digest(
                render_html(&d, &th, &HtmlOptions::default())
                    .unwrap()
                    .as_bytes(),
            ),
        ),
    ];
    assert_eq!(got.len(), PINNED.len(), "digest count");
    for ((name, h), (pin_name, pin)) in got.iter().zip(PINNED.iter()) {
        assert_eq!(name, pin_name);
        assert_eq!(h, pin, "{name} changed");
    }
}

/// `(name, digest)` pairs taken on the tree before F5.10.
const PINNED: [(&str, &str); 7] = [
    (
        "ir dump",
        "3824afd83abf9fae44e285abc619bf7c1c6327c9b06a7a9ddcbb8e8bd1e738aa",
    ),
    (
        "layout dump std14",
        "e4073801caa2627ecac1eefd5df361d3b5af00969ba5de3b3d33eb3ab79d4cf6",
    ),
    (
        "pdf std14 tagged",
        "a1f6409548db0b8abf60bc3d84bbf573e9ff813087b5feaa60073612f0ac7680",
    ),
    (
        "pdf std14 plain",
        "597232c2d94848fde83e70be9227309958b3e7944b3f9f0c816b5e5177fdb921",
    ),
    (
        "pdf tinos tagged",
        "0efbdad1ff5fcb0950fab5b727b41beb48bb05f3ac50e3b020ae25a65f9c0e3d",
    ),
    (
        "docx",
        // Re-pinned twice: a landscape page began to write `w:orient="landscape"` (was 1cb84439b79288ac...), and a PAGE field no longer writes
        // `w:updateFields` (was 75813ee26377...).
        "d25b662cc1abf29acbd54a1339ea715bed794b117947c011b98ba525315fab99",
    ),
    (
        "html",
        "f4b7df1f57509f352ea37cfc07ddcc348e86d001f4eb2591f287a37f1cdbbd55",
    ),
];

/// The digests of the F5.11 page-chrome document (cover, slots, rules, blanks, images) in every writer,
/// taken when the features were added: a later change to any writer that alters this output must
/// re-pin them on purpose.
const PINNED_CHROME: [(&str, &str); 7] = [
    (
        "ir dump",
        "97baa3967f72ab53ccea94f41bc2f9ba17f332927c0734111f1b029326f0345c",
    ),
    (
        "layout dump std14",
        "ab37aedb1d81224d70fcc5a5fd837ca530975e93717826ea7326a8782840c0cc",
    ),
    (
        "pdf std14 tagged",
        "3a2600dd4345c14604da3317e5ee70763ac4ac97fac6061ff2c7a41fdc7bfca9",
    ),
    (
        "pdf std14 plain",
        "b27f1dbb8db506c0c0f7f7ae30e0fcd02306876a5cf3c6bd5e25bb4a66bc92c7",
    ),
    (
        "pdf tinos tagged",
        "d935632c7e3fb146f1221c0a8db3055bb45386ec0607a36484f10b7ebf1f35eb",
    ),
    (
        "docx",
        // Re-pinned once on purpose (review 13): a section with a distinct first page and no first header now writes
        // an empty first-header part, so it no longer inherits the previous section's first-page header. These
        // pins came in with the F5.11 page-chrome document and have no consumer outside this repository.
        "8ba5a4b76dbc16545832fb2e8f25a2117ec3e4dd2d400417ab76281b721fa766",
    ),
    (
        "html",
        "8d368740ff6dded1def62406df121b7752286457a186891c0c7f4246b7bcc04f",
    ),
];

// REQ: FOLIO-REQ-133
#[test]
fn the_page_chrome_document_renders_to_its_pinned_bytes() {
    let d = fixtures::chrome_doc();
    let th = Theme::standard();
    let lim = Limits::default();
    let std = Fonts::std14();
    let tinos = Fonts::tinos(&lim).unwrap();
    let opts = RenderOptions::default();
    let plain = RenderOptions {
        tagged: false,
        ..RenderOptions::default()
    };
    let tree = layout(&d, &std, &th, &Options::default()).unwrap();
    let got = [
        ("ir dump", digest(dump(&d).as_bytes())),
        ("layout dump std14", digest(layout_dump(&tree).as_bytes())),
        (
            "pdf std14 tagged",
            digest(&render_pdf(&d, &std, &th, &opts).unwrap()),
        ),
        (
            "pdf std14 plain",
            digest(&render_pdf(&d, &std, &th, &plain).unwrap()),
        ),
        (
            "pdf tinos tagged",
            digest(&render_pdf(&d, &tinos, &th, &opts).unwrap()),
        ),
        ("docx", digest(&render_docx(&d, &lim).unwrap())),
        (
            "html",
            digest(
                render_html(&d, &th, &HtmlOptions::default())
                    .unwrap()
                    .as_bytes(),
            ),
        ),
    ];
    let names_and_digests: Vec<(&str, &str)> = got.iter().map(|(n, h)| (*n, h.as_str())).collect();
    assert_eq!(
        names_and_digests,
        PINNED_CHROME.to_vec(),
        "a writer's output for the page-chrome document changed"
    );
}

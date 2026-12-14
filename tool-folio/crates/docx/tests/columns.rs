// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! DOCX tables with column specs (task F5.9): `w:tblGrid` and `w:tcW` from the resolved widths,
//! `w:jc` from the resolved alignment, a fixed layout, and tables without specs unchanged.

#![allow(
    clippy::unwrap_used,
    clippy::too_many_lines,
    clippy::many_single_char_names
)]

mod common;
use common::{part, well_formed};
use tool_folio_core::{Emu, Limits};
use tool_folio_docx::render_docx;
use tool_folio_ir::{
    Align, Block, Body, Cell, CellValue, ColWidth, ColumnSpec, Document, Meta, PageSetup, Row,
    Section, Table,
};

fn cell(v: CellValue, span: u32, align: Option<Align>) -> Cell {
    Cell {
        value: v,
        span,
        role: String::new(),
        align,
        indent: 0,
    }
}

fn text(s: &str) -> Cell {
    cell(CellValue::Text(s.into()), 1, None)
}

fn doc(t: Table) -> Document {
    // 612 pt wide with 72 pt margins: 468 pt = 9360 twips between them.
    let page = PageSetup {
        width: Emu::from_points(612).unwrap(),
        height: Emu::from_points(792).unwrap(),
        margin: Emu::from_points(72).unwrap(),
    };
    Document {
        meta: Meta {
            title: "T".into(),
            author: "A".into(),
            date: "2026-11-28".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![Section::new(page, vec![Block::Table(t)])]),
    }
}

fn xml(d: &Document) -> String {
    part(
        &render_docx(d, &Limits::default()).unwrap(),
        "word/document.xml",
    )
}

fn spec(width: ColWidth, align: Option<Align>) -> ColumnSpec {
    ColumnSpec { width, align }
}

fn grid(x: &str) -> Vec<i64> {
    let g = &x[x.find("<w:tblGrid>").unwrap()..x.find("</w:tblGrid>").unwrap()];
    g.split("w:w=\"")
        .skip(1)
        .map(|p| p.split('"').next().unwrap().parse().unwrap())
        .collect()
}

// REQ: FOLIO-REQ-096
#[test]
fn percent_fixed_and_auto_columns_become_grid_widths_that_add_up() {
    // 10 % of 9360 = 936, 45 % = 4212, fixed 90 pt = 1800, then the rest to the last (auto) column.
    let t = Table {
        columns: 4,
        column_specs: vec![
            spec(ColWidth::Percent(1000), None),
            spec(ColWidth::Percent(4500), None),
            spec(ColWidth::Fixed(Emu::from_points(90).unwrap()), None),
            spec(ColWidth::Auto, None),
        ],
        repeat_header_rows: 0,
        rows: vec![Row {
            cells: vec![text("a"), text("b"), text("c"), text("d")],
            can_split: true,
            role: tool_folio_ir::RowRole::Body,
        }],
        rules_from_col: None,
    };
    let x = xml(&doc(t));
    assert!(well_formed(&x), "{x}");
    assert_eq!(grid(&x), [936, 4212, 1800, 2412]);
    assert_eq!(grid(&x).iter().sum::<i64>(), 9360);
    assert!(x.contains("<w:tblW w:w=\"9360\" w:type=\"dxa\"/><w:tblLayout w:type=\"fixed\"/>"));
    for w in [936, 4212, 1800, 2412] {
        assert!(
            x.contains(&format!("<w:tcW w:w=\"{w}\" w:type=\"dxa\"/>")),
            "{w}"
        );
    }
}

// REQ: FOLIO-REQ-096
#[test]
fn a_table_narrower_than_the_page_says_so_and_a_span_sums_its_columns() {
    // 25 % and 50 %: a 7020 twip table; the first row spans both columns.
    let t = Table {
        columns: 2,
        column_specs: vec![
            spec(ColWidth::Percent(2500), None),
            spec(ColWidth::Percent(5000), None),
        ],
        repeat_header_rows: 0,
        rows: vec![
            Row {
                cells: vec![cell(CellValue::Text("both".into()), 2, None)],
                can_split: true,
                role: tool_folio_ir::RowRole::Body,
            },
            Row {
                cells: vec![text("a"), text("b")],
                can_split: true,
                role: tool_folio_ir::RowRole::Body,
            },
        ],
        rules_from_col: None,
    };
    let x = xml(&doc(t));
    assert_eq!(grid(&x), [2340, 4680]);
    assert!(x.contains("<w:tblW w:w=\"7020\" w:type=\"dxa\"/>"), "{x}");
    assert!(x.contains("<w:tcW w:w=\"7020\" w:type=\"dxa\"/><w:gridSpan w:val=\"2\"/>"));
}

// REQ: FOLIO-REQ-096
#[test]
fn alignment_is_written_per_cell_from_the_cell_then_the_column_then_the_content() {
    let t = Table {
        columns: 3,
        column_specs: vec![
            spec(ColWidth::Auto, None),
            spec(ColWidth::Auto, Some(Align::Right)),
            spec(ColWidth::Auto, Some(Align::Center)),
        ],
        repeat_header_rows: 0,
        rows: vec![
            Row {
                cells: vec![
                    cell(CellValue::Number("1".into()), 1, None),
                    text("(36.00)"),
                    text("mid"),
                ],
                can_split: true,
                role: tool_folio_ir::RowRole::Body,
            },
            Row {
                cells: vec![
                    cell(CellValue::Number("2".into()), 1, Some(Align::Left)),
                    cell(CellValue::Text("own".into()), 1, Some(Align::Center)),
                    cell(CellValue::Text("left".into()), 1, Some(Align::Left)),
                ],
                can_split: true,
                role: tool_folio_ir::RowRole::Body,
            },
        ],
        rules_from_col: None,
    };
    let x = xml(&doc(t));
    let jc = |text: &str, val: Option<&str>| {
        let at = x.find(&format!(">{text}</w:t>")).unwrap();
        let cell = &x[x[..at].rfind("<w:tc>").unwrap()..at];
        match val {
            Some(v) => assert!(
                cell.contains(&format!("<w:jc w:val=\"{v}\"/>")),
                "{text}: {cell}"
            ),
            None => assert!(!cell.contains("<w:jc"), "{text}: {cell}"),
        }
    };
    jc("1", Some("right")); // a number in a column with no alignment
    jc("(36.00)", Some("right"));
    jc("mid", Some("center"));
    jc("2", None); // forced left over its content
    jc("own", Some("center"));
    jc("left", None);
}

// REQ: FOLIO-REQ-096
#[test]
fn tables_without_specs_are_written_exactly_as_before() {
    let t = Table {
        columns: 3,
        column_specs: vec![],
        repeat_header_rows: 0,
        rows: vec![Row {
            cells: vec![
                text("a"),
                cell(CellValue::Number("5".into()), 1, None),
                text("c"),
            ],
            can_split: true,
            role: tool_folio_ir::RowRole::Body,
        }],
        rules_from_col: None,
    };
    let x = xml(&doc(t));
    assert_eq!(grid(&x), [3120, 3120, 3120]);
    assert!(x.contains("<w:tblW w:w=\"9360\" w:type=\"dxa\"/><w:tblLayout w:type=\"fixed\"/>"));
    assert_eq!(
        x.matches("<w:jc ").count(),
        1,
        "only the number is right-aligned"
    );
}

// REQ: FOLIO-REQ-096
#[test]
fn unresolvable_widths_are_an_error_not_a_guess() {
    let t = Table {
        columns: 2,
        column_specs: vec![
            spec(ColWidth::Percent(6000), None),
            spec(ColWidth::Percent(5000), None),
        ],
        repeat_header_rows: 0,
        rows: vec![Row {
            cells: vec![text("a"), text("b")],
            can_split: true,
            role: tool_folio_ir::RowRole::Body,
        }],
        rules_from_col: None,
    };
    assert!(render_docx(&doc(t), &Limits::default()).is_err());
}

fn pt(n: i64) -> Emu {
    Emu::from_points(n).unwrap()
}

fn doc_on(page: PageSetup, t: Table) -> Document {
    Document {
        meta: doc(t.clone()).meta,
        body: Body::Flow(vec![Section::new(page, vec![Block::Table(t)])]),
    }
}

// REQ: FOLIO-REQ-096
#[test]
fn a_column_under_3_pt_is_refused_before_a_zero_width_grid_column_can_be_written() {
    let refused = |specs: Vec<ColumnSpec>| {
        let n = specs.len();
        let t = Table {
            columns: u32::try_from(n).unwrap(),
            column_specs: specs,
            repeat_header_rows: 0,
            rows: vec![Row {
                cells: (0..n).map(|_| text("x")).collect(),
                can_split: true,
                role: tool_folio_ir::RowRole::Body,
            }],
            rules_from_col: None,
        };
        render_docx(&doc(t), &Limits::default()).unwrap_err()
    };
    let want = tool_folio_core::FolioError::Invalid("table column is narrower than 3 pt");
    // Fixed(100 EMU) is 0 twips; Percent(9999) leaves the automatic column 0.01 %: 1 twip.
    assert_eq!(
        refused(vec![
            spec(ColWidth::Fixed(Emu::from_raw(100)), None),
            spec(ColWidth::Auto, None)
        ]),
        want
    );
    assert_eq!(
        refused(vec![
            spec(ColWidth::Percent(9999), None),
            spec(ColWidth::Auto, None)
        ]),
        want
    );
}

// REQ: FOLIO-REQ-096
#[test]
fn the_text_width_is_the_content_width_the_tables_resolve_against() {
    // A page that is not a whole number of twips: 11905.47 twips wide, margins 1417.63 twips. The
    // content width is 9070.21 twips, one more than 11905 - 2 x 1418 = 9069 (the old rule).
    let page = PageSetup {
        width: Emu::from_raw(635 * 11905 + 300),
        height: pt(792),
        margin: Emu::from_raw(635 * 1417 + 400),
    };
    let full = Table {
        columns: 1,
        column_specs: vec![spec(ColWidth::Percent(10_000), None)],
        repeat_header_rows: 0,
        rows: vec![Row {
            cells: vec![text("x")],
            can_split: true,
            role: tool_folio_ir::RowRole::Body,
        }],
        rules_from_col: None,
    };
    let plain = Table {
        column_specs: vec![],
        ..full.clone()
    };
    for t in [full, plain] {
        let x = xml(&doc_on(page, t));
        assert_eq!(grid(&x), [9070], "{x}");
        assert!(x.contains("<w:tblW w:w=\"9070\" w:type=\"dxa\"/>"));
        // The margins and the text area add up to the page: 1418 + 9070 + 1417 = 11905.
        assert!(x.contains("<w:pgSz w:w=\"11905\""), "{x}");
        assert!(
            x.contains("w:right=\"1417\"") && x.contains("w:left=\"1418\""),
            "{x}"
        );
    }
    // A page of whole twips keeps equal margins and the old widths.
    let x = xml(&doc(Table {
        columns: 1,
        column_specs: vec![],
        repeat_header_rows: 0,
        rows: vec![Row {
            cells: vec![text("x")],
            can_split: true,
            role: tool_folio_ir::RowRole::Body,
        }],
        rules_from_col: None,
    }));
    assert_eq!(grid(&x), [9360]);
    assert!(x.contains("w:right=\"1440\"") && x.contains("w:left=\"1440\""));
}

fn sha(bytes: &[u8]) -> String {
    tool_folio_codec::sha256_hex(bytes)
}

/// The two no-spec documents whose DOCX bytes were digested on the pre-F5.9 build (commit
/// 278957e02, built from `git archive` in a scratch directory with `render_docx` at that commit).
fn pre_f59_documents() -> Vec<(&'static str, Document)> {
    let meta = Meta {
        title: "T".into(),
        author: "A".into(),
        date: "2026-11-29".into(),
        lang: "en".into(),
    };
    let c = |v: CellValue, span: u32, role: &str| Cell {
        value: v,
        span,
        role: role.into(),
        align: None,
        indent: 0,
    };
    let t = |s: &str| CellValue::Text(s.into());
    let n = |s: &str| CellValue::Number(s.into());
    let row = |cells: Vec<Cell>, can_split: bool| Row {
        cells,
        can_split,
        role: tool_folio_ir::RowRole::Body,
    };
    let a = Table {
        columns: 3,
        column_specs: vec![],
        repeat_header_rows: 1,
        rows: vec![
            row(
                vec![
                    c(t("Item"), 1, "header"),
                    c(t("2026"), 1, "header"),
                    c(t("Note"), 1, "header"),
                ],
                false,
            ),
            row(
                vec![
                    c(t("Rent"), 1, ""),
                    c(n("36.00"), 1, ""),
                    c(CellValue::Bool(true), 1, ""),
                ],
                true,
            ),
            row(
                vec![
                    c(t("Banner across two"), 2, "banner"),
                    c(CellValue::Empty, 1, ""),
                ],
                true,
            ),
            row(
                vec![
                    c(t("a & b <c>"), 1, "data"),
                    c(n("-12.50"), 1, "figure"),
                    c(t("end"), 1, ""),
                ],
                false,
            ),
        ],
        rules_from_col: None,
    };
    let b = Table {
        columns: 7,
        column_specs: vec![],
        repeat_header_rows: 0,
        rows: vec![
            row(
                (0..7).map(|i| c(t(&format!("c{i}")), 1, "")).collect(),
                true,
            ),
            row(vec![c(n("1"), 3, ""), c(t("x"), 4, "")], true),
        ],
        rules_from_col: None,
    };
    let sec = |w, h, m, t: Table| {
        Section::new(
            PageSetup {
                width: pt(w),
                height: pt(h),
                margin: pt(m),
            },
            vec![Block::Table(t)],
        )
    };
    vec![
        (
            "letter-3col",
            Document {
                meta: meta.clone(),
                body: Body::Flow(vec![sec(612, 792, 72, a)]),
            },
        ),
        (
            "tabloid-7col",
            Document {
                meta,
                body: Body::Flow(vec![sec(1224, 792, 36, b)]),
            },
        ),
    ]
}

// REQ: FOLIO-REQ-096
#[test]
fn a_table_without_specs_is_written_byte_for_byte_as_the_pre_f59_build_wrote_it() {
    // (name, total bytes, SHA-256 of the whole file, SHA-256 of word/document.xml)
    let pinned = [
        (
            "letter-3col",
            7447_usize,
            "eb453775990b7ac68ac799636c8aafbd9b07499f8d88ed313bc70e82cc3889bf",
            "7ee543d269c39a051ef16066ea2c8734edd0cbd51876b04b972396fb23d03c59",
        ),
        (
            // 6458 before landscape pages wrote w:orient="landscape" (21 bytes; this 7-column page is wider than tall).
            "tabloid-7col",
            6479,
            "be417944653abff4ba0796019aa636817a228ef9a563c01bbdd7d4e73a40499b",
            "072d612f94466576f624c1d18dbeab59701d4c8b4f24cb1419202ce4c380010b",
        ),
    ];
    for ((name, d), (pname, len, whole, xml_digest)) in pre_f59_documents().into_iter().zip(pinned)
    {
        assert_eq!(name, pname);
        let bytes = render_docx(&d, &Limits::default()).unwrap();
        assert_eq!(bytes.len(), len, "{name}");
        assert_eq!(sha(&bytes), whole, "{name}: the whole file");
        assert_eq!(
            sha(part_bytes(&bytes).as_bytes()),
            xml_digest,
            "{name}: document.xml"
        );
    }
}

fn part_bytes(bytes: &[u8]) -> String {
    part(bytes, "word/document.xml")
}

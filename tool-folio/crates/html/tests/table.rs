// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Tables: header rows, spans, column widths and alignment (task F7.1).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

mod common;

use common::{body_of, check_structure, doc, render, table, text_cell};
use tool_folio_core::{Emu, FolioError};
use tool_folio_html::{render_html, RenderOptions};
use tool_folio_ir::{Align, Block, Cell, CellValue, ColWidth, ColumnSpec, Table};
use tool_folio_layout::Theme;

fn num(n: &str) -> Cell {
    Cell {
        value: CellValue::Number(n.into()),
        ..text_cell("")
    }
}

fn spec(width: ColWidth, align: Option<Align>) -> ColumnSpec {
    ColumnSpec { width, align }
}

fn wrap(t: Table) -> String {
    let html = render(&doc(vec![Block::Table(t)]));
    check_structure(&html).unwrap();
    body_of(&html).to_string()
}

// REQ: FOLIO-REQ-105
#[test]
fn header_rows_go_in_thead_and_a_span_becomes_colspan_golden() {
    let mut span = text_cell("Wide");
    span.span = 2;
    let t = table(
        2,
        vec![
            vec![span],
            vec![text_cell("a"), text_cell("b")],
            vec![text_cell("c"), num("1.50")],
        ],
        1,
    );
    assert_eq!(
        wrap(t),
        "<section class=\"sec\">\n<table>\n<thead>\n<tr><th scope=\"colgroup\" colspan=\"2\">Wide</th></tr>\n</thead>\n\
         <tbody>\n<tr><td>a</td><td>b</td></tr>\n<tr><td>c</td><td class=\"right\">1.50</td></tr>\n</tbody>\n</table>\n</section>\n"
    );
}

// REQ: FOLIO-REQ-105
#[test]
fn a_table_of_only_header_rows_has_no_tbody_and_no_header_has_no_thead() {
    let only = wrap(table(1, vec![vec![text_cell("h")]], 1));
    assert!(only.contains("<thead>") && !only.contains("<tbody>"));
    let none = wrap(table(1, vec![vec![text_cell("h")]], 0));
    assert!(!none.contains("<thead>") && none.contains("<tbody>"));
    let empty = wrap(table(1, Vec::new(), 0));
    assert_eq!(
        empty,
        "<section class=\"sec\">\n<table>\n</table>\n</section>\n"
    );
}

// REQ: FOLIO-REQ-105
#[test]
fn cell_values_roles_and_row_splitting() {
    let mut t = table(
        4,
        vec![vec![
            Cell {
                value: CellValue::Bool(true),
                ..text_cell("")
            },
            Cell {
                value: CellValue::Bool(false),
                ..text_cell("")
            },
            Cell {
                value: CellValue::Empty,
                role: "bold".into(),
                ..text_cell("")
            },
            Cell {
                value: CellValue::Text("<b>&".into()),
                role: "nosuch".into(),
                ..text_cell("")
            },
        ]],
        0,
    );
    t.rows.first_mut().unwrap().can_split = false;
    assert_eq!(
        wrap(t),
        "<section class=\"sec\">\n<table>\n<tbody>\n<tr class=\"nosplit\"><td>true</td><td>false</td>\
         <td class=\"r-bold\"></td><td>&lt;b&gt;&amp;</td></tr>\n</tbody>\n</table>\n</section>\n"
    );
}

// REQ: FOLIO-REQ-105
#[test]
fn alignment_follows_cell_then_column_then_content() {
    let mut t = table(
        3,
        vec![vec![
            text_cell("l"),
            Cell {
                align: Some(Align::Left),
                ..num("2")
            },
            Cell {
                align: Some(Align::Center),
                ..text_cell("c")
            },
        ]],
        0,
    );
    t.column_specs = vec![
        spec(ColWidth::Auto, Some(Align::Right)),
        spec(ColWidth::Auto, None),
        spec(ColWidth::Auto, Some(Align::Right)),
    ];
    let html = wrap(t);
    assert!(
        html.contains("<td class=\"right\">l</td><td>2</td><td class=\"center\">c</td>"),
        "{html}"
    );
}

// REQ: FOLIO-REQ-105
#[test]
fn a_span_takes_the_alignment_of_its_first_column() {
    let mut s = text_cell("s");
    s.span = 2;
    let mut t = table(3, vec![vec![s, text_cell("x")]], 0);
    t.column_specs = vec![
        spec(ColWidth::Auto, Some(Align::Center)),
        spec(ColWidth::Auto, Some(Align::Right)),
        spec(ColWidth::Auto, Some(Align::Right)),
    ];
    let html = wrap(t);
    assert!(html.contains("<td colspan=\"2\" class=\"center\">s</td><td class=\"right\">x</td>"));
}

// REQ: FOLIO-REQ-105
#[test]
fn percent_fixed_and_auto_widths_golden() {
    let mut t = table(
        3,
        vec![vec![text_cell("a"), text_cell("b"), text_cell("c")]],
        0,
    );
    t.column_specs = vec![
        spec(ColWidth::Percent(2500), None),
        spec(ColWidth::Fixed(Emu::from_points(72).unwrap()), None),
        spec(ColWidth::Auto, None),
    ];
    let html = wrap(t);
    assert!(html.contains(
        "<table>\n<colgroup>\n<col style=\"width:25%\">\n<col style=\"width:72pt\">\n<col>\n</colgroup>\n"
    ));
}

// REQ: FOLIO-REQ-105
#[test]
fn percentages_that_fill_the_table_stay_percentages() {
    let mut t = table(2, vec![vec![text_cell("a"), text_cell("b")]], 0);
    t.column_specs = vec![
        spec(ColWidth::Percent(3333), None),
        spec(ColWidth::Percent(6667), None),
    ];
    let html = wrap(t);
    assert!(html.contains("<col style=\"width:33.33%\">\n<col style=\"width:66.67%\">\n"));
    assert!(html.contains("<table>\n"));
}

// REQ: FOLIO-REQ-105
#[test]
fn a_table_narrower_than_the_text_is_written_in_points() {
    // Text width is 6 in = 432 pt. 25 % is 108 pt, the fixed column 72 pt: no automatic column,
    // so the table is 180 pt wide and every column is in points (a percentage would grow with
    // the table instead).
    let mut t = table(2, vec![vec![text_cell("a"), text_cell("b")]], 0);
    t.column_specs = vec![
        spec(ColWidth::Percent(2500), None),
        spec(ColWidth::Fixed(Emu::from_points(72).unwrap()), None),
    ];
    let html = wrap(t);
    assert!(html.contains(
        "<table style=\"width:180pt\">\n<colgroup>\n<col style=\"width:108pt\">\n<col style=\"width:72pt\">\n</colgroup>\n"
    ));
}

// REQ: FOLIO-REQ-105
#[test]
fn widths_that_do_not_resolve_are_refused() {
    let mut t = table(2, vec![vec![text_cell("a"), text_cell("b")]], 0);
    t.column_specs = vec![
        spec(ColWidth::Percent(6000), None),
        spec(ColWidth::Percent(6000), None),
    ];
    let e = render_html(
        &doc(vec![Block::Table(t)]),
        &Theme::standard(),
        &RenderOptions::default(),
    );
    assert!(matches!(e, Err(FolioError::Invalid(_))));
}

// REQ: FOLIO-REQ-105
#[test]
fn the_stylesheet_asks_for_repeated_headers_and_unsplit_rows() {
    let html = render(&doc(vec![Block::Table(table(
        1,
        vec![vec![text_cell("a")]],
        1,
    ))]));
    assert!(html.contains("thead{display:table-header-group}\n"));
    assert!(html.contains("tr.nosplit,figure.img{break-inside:avoid;page-break-inside:avoid}\n"));
    assert!(html.contains("table-layout:fixed"));
}

// REQ: FOLIO-REQ-105
#[test]
fn each_section_resolves_its_tables_against_its_own_width() {
    use tool_folio_ir::{Body, Document, PageSetup, Section};
    // Section 1: 8 in wide, 1 in margins: 432 pt of text. Section 2: 11 in wide, 0.5 in margins:
    // 720 pt, so a 600 pt column fits there and nowhere in section 1.
    let wide = PageSetup {
        width: Emu::from_inches(11).unwrap(),
        height: Emu::from_inches(8).unwrap(),
        margin: Emu::from_raw(457_200),
    };
    let mut t = table(2, vec![vec![text_cell("a"), text_cell("b")]], 0);
    t.column_specs = vec![
        spec(ColWidth::Fixed(Emu::from_points(600).unwrap()), None),
        spec(ColWidth::Auto, None),
    ];
    let narrow_section = Section::new(common::page(), vec![Block::Table(t.clone())]);
    let d1 = Document {
        meta: common::meta(),
        body: Body::Flow(vec![narrow_section]),
    };
    assert!(
        render_html(&d1, &Theme::standard(), &RenderOptions::default()).is_err(),
        "600 pt does not fit 432 pt"
    );
    let s1 = Section::new(common::page(), vec![common::para("x")]);
    let s2 = Section::new(wide, vec![Block::Table(t)]);
    let d = Document {
        meta: common::meta(),
        body: Body::Flow(vec![s1, s2]),
    };
    let html = render(&d);
    check_structure(&html).unwrap();
    // Each section has its own container width: the first 432 pt, the second 720 pt.
    assert!(html.contains(".sec{max-width:432pt;margin:0 auto}\n"));
    assert!(html.contains("section.s1{page:s1;max-width:720pt}\n"));
    assert!(html.contains(
        "<section class=\"sec s1\">\n<table>\n<colgroup>\n<col style=\"width:600pt\">\n<col>\n"
    ));
    assert!(
        !html.contains("body{margin:0 auto;padding:12pt;max-width"),
        "no body-wide cap"
    );
}

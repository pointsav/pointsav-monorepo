// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Review 12 findings on the F5.10 HTML: paragraph settings belong to paragraphs only, and a cell's
//! own role wins over its row's style, as in layout.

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
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]

mod common;

use common::{check_structure, doc, meta, page};
use tool_folio_core::{Emu, Ink, EMU_PER_POINT};
use tool_folio_html::{render_html, RenderOptions};
use tool_folio_ir::{
    Block, Body, Cell, CellValue, Inline, Pagination, Para, Row, RowRole, Section, Table,
};
use tool_folio_layout::{ParaStyle, RoleStyle, Theme};

fn pts(n: i64) -> Emu {
    Emu::from_raw(n * EMU_PER_POINT)
}

fn styles(t: &str) -> Vec<&str> {
    t.lines().filter(|l| l.contains('{')).collect()
}

// REQ: FOLIO-REQ-124
#[test]
fn paragraph_settings_are_written_for_paragraphs_only_not_for_a_run_or_a_cell() {
    let mut theme = Theme::standard();
    theme.roles.insert(
        "note".into(),
        RoleStyle {
            italic: true,
            para: ParaStyle {
                indent_left: pts(14),
                first_line: pts(6),
                space_before: Some(pts(3)),
                space_after: Some(pts(4)),
                leading: Some(pts(15)),
                ..ParaStyle::default()
            },
            ..RoleStyle::default()
        },
    );
    let para = Block::Para(Para {
        role: "note".into(),
        inlines: vec![
            Inline::Text("a ".into()),
            Inline::Run {
                role: "note".into(),
                text: "run".into(),
            },
        ],
        pagination: Pagination::default(),
        align: None,
    });
    let cell = Cell {
        value: CellValue::Text("c".into()),
        span: 1,
        role: "note".into(),
        align: None,
        indent: 0,
    };
    let table = Block::Table(Table {
        columns: 1,
        column_specs: Vec::new(),
        repeat_header_rows: 0,
        rows: vec![Row {
            cells: vec![cell],
            can_split: true,
            role: RowRole::Body,
        }],
        rules_from_col: None,
    });
    let html = render_html(&doc(vec![para, table]), &theme, &RenderOptions::default()).unwrap();
    check_structure(&html).unwrap();
    assert!(html.contains("<p class=\"r-note\">a <span class=\"r-note\">run</span></p>"));
    assert!(html.contains("<td class=\"r-note\">c</td>"));
    let css = styles(&html);
    let text_rule = css.iter().find(|l| l.starts_with(".r-note{")).unwrap();
    assert_eq!(*text_rule, ".r-note{font-style:italic;}");
    let para_rule = css.iter().find(|l| l.starts_with("p.r-note{")).unwrap();
    for part in [
        "margin-left:14pt",
        "text-indent:6pt",
        "margin-top:3pt",
        "margin-bottom:4pt",
        "line-height:15pt",
    ] {
        assert!(para_rule.contains(part), "{part}");
        assert!(
            !text_rule.contains(part),
            "{part} must not reach a run or a cell"
        );
    }
    // A role with no paragraph settings has no paragraph rule at all.
    let plain = render_html(&doc(vec![]), &Theme::standard(), &RenderOptions::default()).unwrap();
    assert!(!plain.contains("p.r-"));
}

// REQ: FOLIO-REQ-124
#[test]
fn a_cell_role_wins_over_its_row_style_in_the_cascade() {
    let mut theme = Theme::formal();
    theme.row_styles.insert(
        RowRole::Total,
        RoleStyle {
            bold: true,
            size: Some(pts(14)),
            ink: Some(Ink::Gray(0)),
            ..RoleStyle::default()
        },
    );
    theme.roles.insert(
        "small".into(),
        RoleStyle {
            size: Some(pts(8)),
            ink: Some(Ink::Rgb(200, 0, 0)),
            ..RoleStyle::default()
        },
    );
    let cell = |role: &str| Cell {
        value: CellValue::Text("x".into()),
        span: 1,
        role: role.into(),
        align: None,
        indent: 0,
    };
    let table = Block::Table(Table {
        columns: 2,
        column_specs: Vec::new(),
        repeat_header_rows: 0,
        rows: vec![Row {
            cells: vec![cell(""), cell("small")],
            can_split: true,
            role: RowRole::Total,
        }],
        rules_from_col: None,
    });
    let d = tool_folio_ir::Document {
        meta: meta(),
        body: Body::Flow(vec![Section::new(page(), vec![table])]),
    };
    let html = render_html(&d, &theme, &RenderOptions::default()).unwrap();
    let row_rule = html
        .lines()
        .find(|l| l.contains("rr-total") && l.contains('{'))
        .unwrap();
    let cell_rule = html.lines().find(|l| l.starts_with(".r-small{")).unwrap();
    // The row style is written with zero specificity for the row class, so the one-class rule of the
    // cell role beats it whatever the order, as layout applies the row style first and the role after.
    assert!(row_rule.starts_with(":where(tr.rr-total) td"), "{row_rule}");
    assert!(cell_rule.contains("font-size:8pt") && cell_rule.contains("color:#c80000"));
    assert!(row_rule.contains("font-size:14pt") && row_rule.contains("font-weight:bold"));
    // Specificity as (ids, classes, types): the cell rule's is higher than the row rule's.
    let specificity = |sel: &str| -> (u32, u32, u32) {
        let sel = if let Some(i) = sel.find(" td") {
            &sel[..i]
        } else {
            sel
        };
        let sel = sel.replace(":where(tr.rr-total)", "");
        let classes = sel.matches('.').count() as u32;
        (0, classes, 0)
    };
    assert!(specificity(".r-small") > specificity(row_rule.split(',').next().unwrap()));
    assert!(
        html.contains("<td class=\"r-small ru rd\">x</td>")
            || html.contains("<td class=\"r-small ru\">x</td>")
    );
}

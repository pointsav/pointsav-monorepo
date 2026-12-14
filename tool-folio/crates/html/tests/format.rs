// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! HTML formatting of F5.10: row-role classes and rules, cell indents, spacers, paragraph
//! alignment and the role declarations, all as classes with CSS and no inline style.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    clippy::similar_names
)]

mod common;

use common::{body_of, check_structure, doc};
use tool_folio_core::{Emu, EMU_PER_POINT};
use tool_folio_html::{render_html, render_html_with_notes, RenderOptions};
use tool_folio_ir::{
    Align, Block, Cell, CellValue, ColWidth, ColumnSpec, Document, Inline, Pagination, Para, Row,
    RowRole, Table,
};
use tool_folio_layout::{Family, ParaStyle, RoleStyle, Theme};

const PT: i64 = EMU_PER_POINT;

fn pts(n: i64) -> Emu {
    Emu::from_raw(n * PT)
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

fn spec(p: u32) -> ColumnSpec {
    ColumnSpec {
        width: ColWidth::Percent(p),
        align: None,
    }
}

fn statement(from: Option<u32>) -> Document {
    let row = |role, label: &str, indent, amount: &str, split| Row {
        cells: vec![
            cell(label, false, indent),
            cell("", false, 0),
            cell(amount, true, 0),
        ],
        can_split: split,
        role,
    };
    doc(vec![Block::Table(Table {
        columns: 3,
        column_specs: vec![spec(6000), spec(1500), spec(2500)],
        repeat_header_rows: 1,
        rows: vec![
            row(RowRole::Body, "Statement", 0, "2026", true),
            row(RowRole::Banner, "Assets", 0, "", true),
            row(RowRole::Opening, "Opening", 0, "100.00", true),
            row(RowRole::Body, "Cash", 2, "250.00", true),
            row(RowRole::Subtotal, "Current assets", 0, "250.00", true),
            row(RowRole::Total, "Total assets", 0, "350.00", false),
        ],
        rules_from_col: from,
    })])
}

fn html(d: &Document, th: &Theme) -> String {
    let h = render_html(d, th, &RenderOptions::default()).unwrap();
    check_structure(&h).unwrap();
    h
}

fn css_of(h: &str) -> &str {
    let a = h.find("<style>\n").unwrap() + 8;
    &h[a..h.find("</style>").unwrap()]
}

// REQ: FOLIO-REQ-122
#[test]
fn row_roles_are_classes_and_the_rules_are_on_the_cells_from_the_rule_column() {
    let h = html(&statement(Some(2)), &Theme::formal());
    let body = body_of(&h);
    assert!(body.contains("<tr class=\"rr-banner\">"), "{body}");
    assert!(body.contains("<tr class=\"rr-opening\">"));
    assert!(body.contains("<tr class=\"rr-subtotal\">"));
    // A row that may not split keeps `nosplit` before its role class.
    assert!(body.contains("<tr class=\"nosplit rr-total\">"));
    // The money cell of the subtotal has the top rule; the total has the double one too; the
    // label and note cells have none.
    let rows: Vec<&str> = body.split("<tr").collect();
    let sub = rows.iter().find(|r| r.contains("Current assets")).unwrap();
    assert_eq!(sub.matches("<td").count(), 3, "{sub}");
    assert!(
        sub.contains("<td>Current assets</td><td></td><td class=\"right ru\">250.00</td>"),
        "{sub}"
    );
    let total = rows.iter().find(|r| r.contains("Total assets")).unwrap();
    assert!(
        total.contains("<td class=\"right ru rd\">350.00</td>"),
        "{total}"
    );
    assert!(total.contains("<td>Total assets</td><td></td>"));
    // No rule class anywhere else.
    assert_eq!(body.matches(" ru").count(), 2);
    assert_eq!(body.matches(" rd").count(), 1);
    // Without a rule column every cell of a ruled row has the rule.
    let all = body_of(&html(&statement(None), &Theme::formal())).to_string();
    let sub = all
        .split("<tr")
        .find(|r| r.contains("Current assets"))
        .unwrap();
    assert_eq!(
        sub.matches("class=\"ru\"").count() + sub.matches(" ru\"").count(),
        3,
        "{sub}"
    );
}

// REQ: FOLIO-REQ-122
#[test]
fn the_stylesheet_defines_the_rules_the_roles_and_the_indents_the_document_uses() {
    let h = html(&statement(Some(2)), &Theme::formal());
    let css = css_of(&h);
    assert!(
        css.contains(".ru{border-top:0.5pt solid #000000}\n"),
        "{css}"
    );
    // A double rule needs room for both lines: two half-point strokes a point apart is 2 pt.
    assert!(
        css.contains(".rd{border-bottom:2pt double #000000}\n"),
        "{css}"
    );
    assert!(css.contains(":where(tr.rr-total) td,:where(tr.rr-total) th{font-weight:bold;}\n"));
    assert!(css.contains(":where(tr.rr-banner) td,:where(tr.rr-banner) th{font-weight:bold;}\n"));
    assert!(
        !css.contains("rr-subtotal td"),
        "a plain row style adds no rule"
    );
    // A level of two is the 3 pt padding and two 9 pt steps.
    assert!(css.contains(".ci-2{padding-left:21pt}\n"), "{css}");
    assert!(!css.contains(".ci-1"), "only the levels used");
    // The formal theme has no grid and no header shading and no highlight fill.
    assert!(
        css.contains("th,td{padding:3pt;vertical-align:top;"),
        "{css}"
    );
    assert!(css.contains("\nth{font-weight:bold}\n"));
    assert!(css.contains("mark{background:none;color:inherit}"));
    // The standard theme keeps its grid and its shading.
    let std = html(&statement(Some(2)), &Theme::standard());
    let css = css_of(&std);
    assert!(css.contains("border:0.5pt solid var(--rule);"));
    assert!(css.contains("th{background:var(--head-fill);font-weight:bold}"));
    assert!(css.contains("mark{background:var(--mark);color:inherit}"));
    // A document without a total has no `rd` rule, one without row roles has none at all.
    let mut no_total = statement(Some(2));
    if let tool_folio_ir::Body::Flow(s) = &mut no_total.body {
        if let Block::Table(t) = &mut s[0].blocks[0] {
            t.rows.pop();
        }
    }
    assert!(!css_of(&html(&no_total, &Theme::formal())).contains(".rd{"));
}

fn legal_theme() -> Theme {
    let mut t = Theme::formal();
    t.body_family = Family::Serif;
    t.roles.insert(
        "legal".into(),
        RoleStyle {
            para: ParaStyle {
                align: Some(Align::Justify),
                indent_left: Emu::from_raw(180_340),
                first_line: pts(-7),
                space_before: Some(pts(3)),
                space_after: Some(pts(8)),
                leading: Some(pts(14)),
                keep_with_next: true,
                keep_lines: true,
                boxed: false,
            },
            ..RoleStyle::default()
        },
    );
    t.roles.insert(
        "see".into(),
        RoleStyle {
            italic: true,
            underline: true,
            family: Some(Family::Sans),
            ..RoleStyle::default()
        },
    );
    t
}

fn legal_doc() -> Document {
    doc(vec![
        Block::Para(Para {
            role: "legal".into(),
            inlines: vec![Inline::Text("Whereas".into())],
            pagination: Pagination::default(),
            align: None,
        }),
        Block::Spacer(Emu::from_raw(180_340)),
        Block::Para(Para {
            role: String::new(),
            inlines: vec![Inline::Run {
                role: "see".into(),
                text: "see notes".into(),
            }],
            pagination: Pagination::default(),
            align: Some(Align::Right),
        }),
        Block::Spacer(pts(12)),
        Block::Spacer(Emu::from_raw(180_340)),
        Block::Para(Para {
            role: String::new(),
            inlines: vec![Inline::Text("x".into())],
            pagination: Pagination::default(),
            align: Some(Align::Justify),
        }),
    ])
}

// REQ: FOLIO-REQ-122
#[test]
fn paragraph_settings_italic_family_and_spacers_become_classes_and_css() {
    let h = html(&legal_doc(), &legal_theme());
    let body = body_of(&h);
    assert!(body.contains("<p class=\"r-legal\">Whereas</p>"), "{body}");
    assert!(body.contains("<div class=\"sp-180340\" aria-hidden=\"true\"></div>"));
    assert!(body.contains("<div class=\"sp-152400\" aria-hidden=\"true\"></div>"));
    assert!(body.contains("<p class=\"al-right\"><span class=\"r-see\">see notes</span></p>"));
    assert!(body.contains("<p class=\"al-justify\">x</p>"));
    let css = css_of(&h);
    assert!(
        css.contains(".r-legal{text-align:justify;margin-left:14.2pt;text-indent:-7pt;margin-top:3pt;margin-bottom:8pt;line-height:14pt;break-after:avoid;page-break-after:avoid;break-inside:avoid;page-break-inside:avoid;}\n"),
        "{css}"
    );
    assert!(
        css.contains(".r-see{font-style:italic;text-decoration:underline;font-family:Helvetica,Arial,sans-serif;}\n"),
        "{css}"
    );
    assert!(css.contains(".al-justify{text-align:justify}\n"));
    assert!(css.contains(".al-right{text-align:right}\n"));
    assert!(!css.contains(".al-left") && !css.contains(".al-center"));
    // One rule per distinct spacer height, whatever the count.
    assert_eq!(css.matches(".sp-180340{height:14.2pt}\n").count(), 1);
    assert!(css.contains(".sp-152400{height:12pt}\n"));
    // The body is serif.
    assert!(
        css.contains("font-family:Times New Roman,Times,serif;font-size:11pt"),
        "{css}"
    );
    // No inline style and no quote character in the stylesheet.
    assert!(!h.contains(" style=\""), "no inline style");
    assert!(!css.contains('"'));
}

// REQ: FOLIO-REQ-122
#[test]
fn a_document_without_the_features_has_none_of_the_new_classes() {
    let d = statement(None);
    let mut plain = d.clone();
    if let tool_folio_ir::Body::Flow(s) = &mut plain.body {
        if let Block::Table(t) = &mut s[0].blocks[0] {
            for r in &mut t.rows {
                r.role = RowRole::Body;
                for c in &mut r.cells {
                    c.indent = 0;
                }
            }
        }
    }
    let h = html(&plain, &Theme::standard());
    for class in ["ru", "rd", "rr-", "ci-", "sp-", "al-"] {
        assert!(!h.contains(&format!("\"{class}")), "{class}");
        assert!(!h.contains(&format!(" {class}")), "{class}");
    }
    assert!(!h.contains(".ru{") && !h.contains(".ci-") && !h.contains(".sp-"));
}

// REQ: FOLIO-REQ-122
#[test]
fn the_notes_report_the_family_degradation_and_the_output_is_deterministic() {
    let (h, notes) =
        render_html_with_notes(&legal_doc(), &legal_theme(), &RenderOptions::default()).unwrap();
    assert_eq!(
        notes,
        ["a generic family stack: the reader chooses the font"]
    );
    assert_eq!(
        h,
        render_html(&legal_doc(), &legal_theme(), &RenderOptions::default()).unwrap()
    );
    let (_, none) = render_html_with_notes(
        &statement(Some(2)),
        &Theme::formal(),
        &RenderOptions::default(),
    )
    .unwrap();
    assert_eq!(
        none,
        ["repeated only when printed (thead)"],
        "row roles and indents are native in HTML"
    );
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Paragraph boxes and per-side margins in the HTML writer (F5.12): a box is a wrapper class with the rule
//! and the clear space of the theme in the stylesheet, one wrapper per run of boxed paragraphs, no inline
//! style; `@page` takes the margins of each side and each section's container is as wide as its text area.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::many_single_char_names,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::too_many_lines
)]

mod common;

use common::{check_structure, doc, para};
use tool_folio_core::{Emu, EMU_PER_POINT};
use tool_folio_html::{render_html, render_html_with_notes, RenderOptions};
use tool_folio_ir::{Block, Body, Document, Inline, Margins, Pagination, Para, Section};
use tool_folio_layout::{ParaStyle, RoleStyle, Theme};

const PT: i64 = EMU_PER_POINT;

fn pts(n: i64) -> Emu {
    Emu::from_raw(n * PT)
}

fn role_para(role: &str, text: &str, p: Pagination) -> Block {
    Block::Para(Para {
        role: role.into(),
        inlines: vec![Inline::Text(text.into())],
        pagination: p,
        align: None,
    })
}

fn theme() -> Theme {
    let mut t = Theme::formal();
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
    t.roles.insert("note".into(), boxed(0, 0));
    t.roles.insert("deep".into(), boxed(24, 0));
    t.roles.insert("hang".into(), boxed(30, -12));
    t
}

fn html(d: &Document) -> String {
    render_html(d, &theme(), &RenderOptions::default()).unwrap()
}

// REQ: FOLIO-REQ-138
#[test]
fn a_run_of_boxed_paragraphs_is_one_wrapper_with_the_rule_and_clear_space_of_the_theme() {
    let none = Pagination::default();
    let d = doc(vec![
        role_para("note", "One", none),
        role_para("note", "Two", none),
        para("Plain"),
        role_para("note", "Three", none),
    ]);
    let h = html(&d);
    check_structure(&h).unwrap();
    assert_eq!(h.matches("<div class=\"bx\">").count(), 2, "{h}");
    assert!(h.contains(
        "<div class=\"bx\">\n<p class=\"r-note\">One</p>\n<p class=\"r-note\">Two</p>\n</div>\n<p>Plain</p>\n<div class=\"bx\">\n<p class=\"r-note\">Three</p>\n</div>\n"
    ));
    assert!(h.contains(".bx{border:0.5pt solid #000000;padding:4pt;margin:0 0 6pt}\n"));
    assert!(h.contains(".bx>:first-child{margin-top:0}\n.bx>:last-child{margin-bottom:0}\n"));
    assert!(
        !h.contains("style="),
        "a box is a class, never an inline style"
    );
    // The box keeps the border, so a second of a different colour follows the theme's table rule colour.
    let mut t = theme();
    t.table.single = Emu::from_raw(PT);
    t.table.ink = tool_folio_core::Ink::Rgb(10, 20, 30);
    let h = render_html(&d, &t, &RenderOptions::default()).unwrap();
    assert!(
        h.contains(".bx{border:1pt solid #0a141e;padding:4pt;"),
        "{h}"
    );
}

// REQ: FOLIO-REQ-138
#[test]
fn boxes_with_other_left_edges_or_a_page_break_between_are_separate_wrappers_with_their_own_edge() {
    let none = Pagination::default();
    let d = doc(vec![
        role_para("note", "A", none),
        role_para("deep", "B", none),
        role_para("hang", "C", none),
        role_para(
            "note",
            "D",
            Pagination {
                page_break_before: true,
                ..none
            },
        ),
    ]);
    let h = html(&d);
    check_structure(&h).unwrap();
    // 24 pt = 304800 EMU, 30 - 12 = 18 pt = 228600 EMU.
    assert!(h.contains("<div class=\"bx\">\n<p class=\"r-note\">A</p>"));
    assert!(h.contains("<div class=\"bx bx-304800\">\n<p class=\"r-deep\">B</p>"));
    assert!(h.contains("<div class=\"bx bx-228600\">\n<p class=\"r-hang\">C</p>"));
    assert!(h.contains("<div class=\"bx\">\n<p class=\"r-note pbb\">D</p>"));
    assert_eq!(h.matches("<div class=\"bx").count(), 4);
    assert!(h.contains(".bx-304800{margin-left:24pt}\n"));
    assert!(h.contains(".bx-228600{margin-left:18pt}\n"));
    // The paragraph of a hanging role keeps only the part of the indent right of the box edge.
    assert!(
        h.contains("p.r-hang{margin-left:12pt;text-indent:-12pt;margin-bottom:8pt;}\n"),
        "{h}"
    );
    assert!(h.contains("p.r-deep{margin-bottom:8pt;}\n"));
}

// REQ: FOLIO-REQ-138
#[test]
fn a_document_without_a_box_has_no_box_rule_and_boxes_work_in_a_header_and_a_footer() {
    let none = Pagination::default();
    let plain = html(&doc(vec![para("x")]));
    assert!(!plain.contains(".bx") && !plain.contains("class=\"bx"));
    assert_eq!(
        plain,
        render_html(
            &doc(vec![para("x")]),
            &Theme::formal(),
            &RenderOptions::default()
        )
        .unwrap(),
        "a boxed role the document does not use changes nothing"
    );
    let mut s = Section::new(common::page(), vec![para("body")]);
    s.header = vec![role_para("note", "head", none)];
    s.footer = vec![role_para("note", "foot", none)];
    let d = Document {
        meta: common::meta(),
        body: Body::Flow(vec![s]),
    };
    let h = html(&d);
    check_structure(&h).unwrap();
    assert!(h.contains("<header class=\"chrome\">\n<div class=\"bx\">\n<p class=\"r-note\">head</p>\n</div>\n</header>"));
    assert!(h.contains("<footer class=\"chrome\">\n<div class=\"bx\">\n<p class=\"r-note\">foot</p>\n</div>\n</footer>"));
}

// REQ: FOLIO-REQ-138
#[test]
fn boxes_are_native_in_html_so_there_is_no_degradation_note() {
    let d = doc(vec![role_para("note", "x", Pagination::default())]);
    let (_, notes) = render_html_with_notes(&d, &theme(), &RenderOptions::default()).unwrap();
    assert!(notes.iter().all(|n| !n.contains("box")), "{notes:?}");
}

// REQ: FOLIO-REQ-143
#[test]
fn page_margins_per_side_are_in_the_page_rule_and_each_section_container_is_its_text_width() {
    let mut a = Section::new(common::page(), vec![para("a")]);
    a.margins = Some(Margins {
        top: pts(30),
        right: pts(24),
        bottom: pts(40),
        left: pts(60),
    });
    let b = Section::new(common::page(), vec![para("b")]);
    let mut c = Section::new(common::page(), vec![para("c")]);
    c.margins = a.margins;
    let d = Document {
        meta: common::meta(),
        body: Body::Flow(vec![a, b, c]),
    };
    let h = html(&d);
    check_structure(&h).unwrap();
    // The page is 8 inch (576 pt) wide: the first section's text is 576 - 24 - 60 = 492 pt.
    assert!(h.contains(".sec{max-width:492pt;margin:0 auto}"), "{h}");
    assert!(h.contains("@page{size:576pt 792pt;margin:30pt 24pt 40pt 60pt}\n"));
    // The second section has the uniform margin (1 inch): its own page, as before.
    assert!(h.contains("@page s1{size:576pt 792pt;margin:72pt}\n"));
    assert!(h.contains("section.s1{page:s1;max-width:432pt}\n"));
    // The third has the first's margins and so shares its page and container.
    assert!(!h.contains("@page s2"));
    assert!(h.contains("<section class=\"sec\">\n<p>a</p>"));
    assert!(h.contains("<section class=\"sec s1\">\n<p>b</p>"));
    assert!(h.contains("<section class=\"sec\">\n<p>c</p>"));
}

// REQ: FOLIO-REQ-143
#[test]
fn a_table_in_a_section_with_side_margins_resolves_against_its_text_width() {
    use tool_folio_ir::{ColWidth, ColumnSpec};
    let mut t = common::table(
        2,
        vec![vec![common::text_cell("a"), common::text_cell("b")]],
        0,
    );
    t.column_specs = vec![
        ColumnSpec {
            width: ColWidth::Percent(5000),
            align: None,
        },
        ColumnSpec {
            width: ColWidth::Percent(5000),
            align: None,
        },
    ];
    let mut s = Section::new(common::page(), vec![Block::Table(t)]);
    s.margins = Some(Margins {
        top: pts(30),
        right: pts(24),
        bottom: pts(40),
        left: pts(60),
    });
    let d = Document {
        meta: common::meta(),
        body: Body::Flow(vec![s]),
    };
    let h = html(&d);
    assert!(h.contains("<col style=\"width:50%\">"), "{h}");
    // A section whose margins leave less than the minimum text area is refused before writing.
    let mut bad = d.clone();
    if let Body::Flow(s) = &mut bad.body {
        s[0].margins = Some(Margins::uniform(pts(280)));
    }
    assert!(render_html(&bad, &theme(), &RenderOptions::default()).is_err());
}

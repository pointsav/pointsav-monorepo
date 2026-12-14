// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! F5.11 in HTML: rule blocks, slots, fill-in blanks, and the first-page degradation note.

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

use common::{check_structure, doc, para, render, text_cell};
use tool_folio_core::{Emu, EMU_PER_POINT};
use tool_folio_html::{render_html, render_html_with_notes, RenderOptions};
use tool_folio_ir::{Block, Cell, CellValue, FieldKind, Inline, RuleWeight, Section, Slots};
use tool_folio_layout::Theme;

fn pts(n: i64) -> Emu {
    Emu::from_raw(n * EMU_PER_POINT)
}

fn with_chrome(header: Vec<Block>, footer: Vec<Block>) -> tool_folio_ir::Document {
    let mut d = doc(vec![para("body")]);
    if let tool_folio_ir::Body::Flow(s) = &mut d.body {
        s[0].header = header;
        s[0].footer = footer;
    }
    d
}

// REQ: FOLIO-REQ-131
#[test]
fn a_rule_is_an_hr_with_a_class_per_weight_and_css_from_the_theme_for_the_weights_used() {
    let d = with_chrome(
        vec![Block::Rule(RuleWeight::Light)],
        vec![Block::Rule(RuleWeight::Heavy), para("f")],
    );
    let h = render(&d);
    check_structure(&h).unwrap();
    assert!(h.contains("<hr class=\"hr-light\">") && h.contains("<hr class=\"hr-heavy\">"));
    assert!(h.contains("hr.hr-light{border:0;border-top:0.25pt solid #808080;"));
    assert!(h.contains("hr.hr-heavy{border:0;border-top:1pt solid #808080;"));
    assert!(!h.contains("hr-medium"), "only the weights used get a rule");
    let formal = render_html(&d, &Theme::formal(), &RenderOptions::default()).unwrap();
    assert!(
        formal.contains("border-top:1pt solid #000000"),
        "the formal preset is black"
    );
    assert!(!h.contains(" style="), "no inline style");
}

// REQ: FOLIO-REQ-131
#[test]
fn slots_are_a_flex_row_of_three_parts_that_are_all_written() {
    let d = with_chrome(
        vec![],
        vec![Block::Slots(Slots {
            role: String::new(),
            left: vec![],
            centre: vec![
                Inline::Text("Page ".into()),
                Inline::FieldRef(FieldKind::Page),
                Inline::Text(" of ".into()),
                Inline::FieldRef(FieldKind::NumPages),
            ],
            right: vec![Inline::Text("R & D".into())],
        })],
    );
    let h = render(&d);
    check_structure(&h).unwrap();
    assert!(h.contains(
        "<div class=\"sl\"><span class=\"sl-l\"></span><span class=\"sl-c\">Page  of </span><span class=\"sl-r\">R &amp; D</span></div>"
    ));
    assert!(h.contains(".sl{display:flex;"));
    assert!(h.contains(".sl-c{text-align:center}") && h.contains(".sl-r{text-align:right}"));
    let (_, notes) =
        render_html_with_notes(&d, &Theme::standard(), &RenderOptions::default()).unwrap();
    assert!(
        notes.iter().any(|n| n.contains("no pages in HTML")),
        "the page fields are noted as degraded"
    );
    assert!(
        !render(&doc(vec![para("x")])).contains(".sl{"),
        "no slots, no slot CSS"
    );
}

// REQ: FOLIO-REQ-131
#[test]
fn a_blank_is_an_empty_inline_box_with_a_rule_under_it_in_a_paragraph_and_in_a_cell() {
    let p = Block::Para(tool_folio_ir::Para {
        role: String::new(),
        inlines: vec![
            Inline::Text("Name: ".into()),
            Inline::Blank(pts(100)),
            Inline::Text(" end".into()),
        ],
        pagination: tool_folio_ir::Pagination::default(),
        align: None,
    });
    let blank_cell = Cell {
        value: CellValue::Blank(pts(40)),
        span: 1,
        role: String::new(),
        align: None,
        indent: 0,
    };
    let t = Block::Table(common::table(
        2,
        vec![vec![text_cell("Date"), blank_cell]],
        0,
    ));
    let h = render(&doc(vec![p, t]));
    check_structure(&h).unwrap();
    assert!(h.contains("<p>Name: <span class=\"bl-1270000\"></span> end</p>"));
    assert!(h.contains("<td><span class=\"bl-508000\"></span></td>"));
    assert!(h.contains(
        ".bl-1270000{display:inline-block;width:100pt;border-bottom:0.5pt solid var(--text)}"
    ));
    assert!(h.contains(".bl-508000{display:inline-block;width:40pt;"));
    assert!(!h.contains(" style="));
}

// REQ: FOLIO-REQ-131
#[test]
fn a_first_page_header_is_a_degradation_note_and_a_document_without_the_new_blocks_is_unchanged() {
    let mut s = Section::new(common::page(), vec![para("b")]);
    s.different_first_page = true;
    let d = tool_folio_ir::Document {
        meta: common::meta(),
        body: tool_folio_ir::Body::Flow(vec![s]),
    };
    let (_, notes) =
        render_html_with_notes(&d, &Theme::standard(), &RenderOptions::default()).unwrap();
    assert!(notes.iter().any(|n| n.contains("first-page")));
    let plain = render(&doc(vec![para("x")]));
    for needle in ["hr.", ".sl", ".bl-", "<hr"] {
        assert!(!plain.contains(needle), "{needle}");
    }
}

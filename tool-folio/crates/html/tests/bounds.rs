// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Output bounds and determinism (task F7.1).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

mod common;

use common::{check_structure, doc, para, render, table, text_cell};
use tool_folio_core::{FolioError, Limits};
use tool_folio_html::{render_html, RenderOptions};
use tool_folio_ir::{Block, FieldKind, Heading, Inline, Pagination};
use tool_folio_layout::Theme;

// REQ: FOLIO-REQ-102
#[test]
fn the_output_cap_is_enforced_exactly() {
    let d = doc(vec![para("hello")]);
    let full = render(&d);
    let at = |n: usize| RenderOptions {
        limits: Limits::default().with_max_file_bytes(n),
    };
    assert_eq!(
        render_html(&d, &Theme::standard(), &at(full.len())).unwrap(),
        full
    );
    assert_eq!(
        render_html(&d, &Theme::standard(), &at(full.len() - 1)),
        Err(FolioError::Limit("html output bytes"))
    );
    assert_eq!(
        render_html(&d, &Theme::standard(), &at(0)),
        Err(FolioError::Limit("html output bytes"))
    );
}

// REQ: FOLIO-REQ-102
#[test]
fn many_contents_fields_cannot_multiply_past_the_cap() {
    // 200 headings and 200 contents fields would write 40000 entries; the cap stops it early.
    let mut blocks: Vec<Block> = (0..200)
        .map(|i| {
            Block::Heading(Heading {
                level: 1,
                inlines: vec![Inline::Text(format!("Heading number {i}"))],
                pagination: Pagination::default(),
            })
        })
        .collect();
    blocks.extend((0..200).map(|_| Block::Field(FieldKind::Toc)));
    let opts = RenderOptions {
        limits: Limits::default().with_max_file_bytes(100_000),
    };
    assert_eq!(
        render_html(&doc(blocks), &Theme::standard(), &opts),
        Err(FolioError::Limit("html output bytes"))
    );
}

// REQ: FOLIO-REQ-102
#[test]
fn a_large_document_renders_in_bounded_time_and_balanced() {
    let rows: Vec<Vec<_>> = (0..3000)
        .map(|i| vec![text_cell(&format!("r{i}")), text_cell("v")])
        .collect();
    let mut blocks: Vec<Block> = (0..3000).map(|i| para(&format!("paragraph {i}"))).collect();
    blocks.push(Block::Table(table(2, rows, 1)));
    let html = render(&doc(blocks));
    check_structure(&html).unwrap();
    assert!(
        html.len() > 100_000 && html.len() < 5_000_000,
        "{}",
        html.len()
    );
    assert_eq!(html.matches("<p>").count(), 3000);
    assert_eq!(html.matches("<tr").count(), 3000);
}

// REQ: FOLIO-REQ-103
#[test]
fn two_renders_are_byte_identical() {
    let d = doc(vec![
        para("a"),
        Block::Field(FieldKind::Toc),
        Block::Table(table(2, vec![vec![text_cell("x"), text_cell("y")]], 1)),
    ]);
    assert_eq!(render(&d), render(&d));
    let again = doc(vec![
        para("a"),
        Block::Field(FieldKind::Toc),
        Block::Table(table(2, vec![vec![text_cell("x"), text_cell("y")]], 1)),
    ]);
    assert_eq!(render(&d), render(&again));
}

// REQ: FOLIO-REQ-103
#[test]
fn role_rules_are_written_in_name_order_whatever_the_order_of_use() {
    use tool_folio_ir::Para;
    let mk = |roles: [&str; 3]| {
        doc(roles
            .iter()
            .map(|r| {
                Block::Para(Para {
                    role: (*r).into(),
                    inlines: vec![Inline::Text("x".into())],
                    pagination: Pagination::default(),
                    align: None,
                })
            })
            .collect())
    };
    let mut theme = Theme::standard();
    for n in ["alpha", "beta"] {
        theme.roles.insert(
            n.into(),
            tool_folio_layout::RoleStyle {
                bold: true,
                size: None,
                ink: None,
                ..tool_folio_layout::RoleStyle::default()
            },
        );
    }
    let o = RenderOptions::default();
    let a = render_html(&mk(["beta", "alpha", "bold"]), &theme, &o).unwrap();
    let b = render_html(&mk(["bold", "alpha", "beta"]), &theme, &o).unwrap();
    let rules = |h: &str| {
        h.lines()
            .filter(|l| l.starts_with(".r-"))
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    assert_eq!(rules(&a), rules(&b));
    assert_eq!(rules(&a).len(), 3);
    assert!(rules(&a).first().unwrap().starts_with(".r-alpha"));
}

// REQ: FOLIO-REQ-103
#[test]
fn the_date_comes_from_the_document_and_nothing_else_is_dated() {
    let mut d = doc(vec![para("x")]);
    d.meta.date = "2001-02-03".into();
    let html = render(&d);
    assert!(html.contains("content=\"2001-02-03\""));
    assert!(!html.contains("2026"), "no other date");
}

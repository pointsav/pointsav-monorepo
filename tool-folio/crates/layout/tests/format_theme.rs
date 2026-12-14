// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The capability features that come from the theme (italic, family, paragraph formatting).

#![allow(
    clippy::arithmetic_side_effects,
    clippy::unwrap_used,
    clippy::indexing_slicing
)]

mod common;

use common::{para, small};
use tool_folio_ir::{Block, Feature, Inline, Pagination, Para, Target};
use tool_folio_layout::{check_target_themed, theme_features, Family, ParaStyle, RoleStyle, Theme};

fn run_para(role: &str) -> Block {
    Block::Para(Para {
        role: String::new(),
        inlines: vec![Inline::Run {
            role: role.into(),
            text: "x".into(),
        }],
        pagination: Pagination::default(),
        align: None,
    })
}

fn with(role: &str, style: RoleStyle) -> Theme {
    let mut t = Theme::standard();
    t.roles.insert(role.into(), style);
    t
}

// REQ: FOLIO-REQ-114
#[test]
fn italic_family_and_paragraph_formatting_come_from_the_roles_the_document_uses() {
    let d = small(vec![run_para("r")]);
    assert!(theme_features(&d, &Theme::standard()).is_empty());
    let italic = RoleStyle {
        italic: true,
        ..RoleStyle::default()
    };
    assert_eq!(theme_features(&d, &with("r", italic)), [Feature::Italic]);
    let serif = RoleStyle {
        family: Some(Family::Serif),
        ..RoleStyle::default()
    };
    assert_eq!(theme_features(&d, &with("r", serif)), [Feature::FontFamily]);
    // A role the document does not use adds nothing.
    assert!(theme_features(&d, &with("other", italic)).is_empty());
    // A serif body is a font family for every document.
    let mut t = Theme::standard();
    t.body_family = Family::Serif;
    assert_eq!(
        theme_features(&small(vec![para("x")]), &t),
        [Feature::FontFamily]
    );
    // Paragraph formatting counts for a paragraph role.
    let styled = RoleStyle {
        para: ParaStyle {
            keep_lines: true,
            ..ParaStyle::default()
        },
        ..RoleStyle::default()
    };
    let pd = small(vec![Block::Para(Para {
        role: "p".into(),
        inlines: Vec::new(),
        pagination: Pagination::default(),
        align: None,
    })]);
    assert_eq!(
        theme_features(&pd, &with("p", styled)),
        [Feature::ParaFormat]
    );
}

// REQ: FOLIO-REQ-114
#[test]
fn the_themed_check_reports_the_degradation_of_a_serif_family_in_html_only() {
    let d = small(vec![run_para("r")]);
    let serif = with(
        "r",
        RoleStyle {
            family: Some(Family::Serif),
            ..RoleStyle::default()
        },
    );
    for t in [Target::Pdf, Target::Docx] {
        assert!(
            check_target_themed(&d, &serif, t).unwrap().is_empty(),
            "{t:?}"
        );
    }
    let notes = check_target_themed(&d, &serif, Target::Html).unwrap();
    assert_eq!(
        notes,
        ["a generic family stack: the reader chooses the font"]
    );
    // A theme without the feature adds no note.
    assert!(check_target_themed(&d, &Theme::standard(), Target::Html)
        .unwrap()
        .is_empty());
}

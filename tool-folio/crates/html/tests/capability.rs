// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The capability matrix entries for HTML match what the renderer writes (task F7.1).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

mod common;

use common::{doc, para, render, table, text_cell};
use tool_folio_html::{render_html_with_notes, RenderOptions};
use tool_folio_ir::{support, Block, Feature, FieldKind, Support, Target};
use tool_folio_layout::Theme;

// REQ: FOLIO-REQ-106
#[test]
fn natively_rendered_features_are_native_and_degraded_ones_say_why() {
    for f in [
        Feature::Text,
        Feature::List,
        Feature::Table,
        Feature::ColumnSpan,
        Feature::ColumnLayout,
        Feature::ImagePng,
        Feature::ImageJpeg,
        Feature::Links,
        Feature::FlowBody,
        Feature::NumberCell,
    ] {
        assert_eq!(support(f, Target::Html), Support::Native, "{f:?}");
    }
    for f in [
        Feature::RepeatHeader,
        Feature::PageFields,
        Feature::Toc,
        Feature::Breaks,
    ] {
        assert!(
            matches!(support(f, Target::Html), Support::Degraded(_)),
            "{f:?}"
        );
    }
    assert!(matches!(
        support(Feature::Workbook, Target::Html),
        Support::Rejected(_)
    ));
}

// REQ: FOLIO-REQ-106
#[test]
fn degradations_are_reported_and_native_documents_report_none() {
    let plain = doc(vec![
        para("x"),
        Block::Table(table(1, vec![vec![text_cell("a")]], 0)),
    ]);
    let (_, notes) =
        render_html_with_notes(&plain, &Theme::standard(), &RenderOptions::default()).unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    let fancy = doc(vec![
        Block::Field(FieldKind::Toc),
        Block::Field(FieldKind::Page),
        Block::Table(table(1, vec![vec![text_cell("a")]], 1)),
    ]);
    let (html, notes) =
        render_html_with_notes(&fancy, &Theme::standard(), &RenderOptions::default()).unwrap();
    assert_eq!(notes.len(), 3, "{notes:?}");
    assert_eq!(html, render(&fancy));
}

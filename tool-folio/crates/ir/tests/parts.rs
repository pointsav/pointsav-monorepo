// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Part totals and page references in the model (F7.3): validation, dump and capability matrix.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use tool_folio_core::{Emu, FolioError, Limits};
use tool_folio_ir::{
    check_target, dump, features, validate, Block, Body, Document, Feature, FieldKind, Inline,
    Meta, PageSetup, Pagination, Para, Section, Slots, Target,
};

fn page() -> PageSetup {
    let pts = |n: i64| Emu::from_points(n).unwrap();
    PageSetup {
        width: pts(500),
        height: pts(700),
        margin: pts(36),
    }
}

fn para(inlines: Vec<Inline>) -> Block {
    Block::Para(Para {
        role: String::new(),
        inlines,
        pagination: Pagination::default(),
        align: None,
    })
}

fn doc(blocks: Vec<Block>, footer: Vec<Block>) -> Document {
    let mut s = Section::new(page(), blocks);
    s.footer = footer;
    Document {
        meta: Meta {
            title: "Example Co binder".into(),
            author: "Example Co".into(),
            date: "2026-01-01".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![s]),
    }
}

// REQ: FOLIO-REQ-167
#[test]
fn a_page_reference_must_name_an_anchor_in_the_body_and_in_chrome() {
    let empty = || Inline::PageRef(String::new());
    let want = Err(FolioError::Invalid("page reference names no anchor"));
    assert_eq!(
        validate(&doc(vec![para(vec![empty()])], vec![]), &Limits::default()),
        want
    );
    assert_eq!(
        validate(&doc(vec![], vec![para(vec![empty()])]), &Limits::default()),
        want
    );
    let slot = Block::Slots(Slots {
        role: String::new(),
        left: vec![],
        centre: vec![],
        right: vec![empty()],
    });
    assert_eq!(validate(&doc(vec![], vec![slot]), &Limits::default()), want);
    let ok = doc(
        vec![para(vec![
            Inline::Text("Tab 3 page ".into()),
            Inline::PageRef("tab3".into()),
        ])],
        vec![para(vec![Inline::FieldRef(FieldKind::PartPages)])],
    );
    assert_eq!(validate(&ok, &Limits::default()), Ok(()));
}

// REQ: FOLIO-REQ-167
#[test]
fn the_dump_names_part_totals_and_page_references_only_when_used() {
    let plain = dump(&doc(vec![para(vec![Inline::Text("x".into())])], vec![]));
    assert!(!plain.contains("partpages") && !plain.contains("pageref"));
    let d = dump(&doc(
        vec![para(vec![Inline::PageRef("tab3".into())])],
        vec![Block::Field(FieldKind::PartPages)],
    ));
    assert!(d.contains("pageref\"tab3\""), "{d}");
    assert!(d.contains("partpages"), "{d}");
}

// REQ: FOLIO-REQ-167
#[test]
fn part_totals_and_page_references_are_page_fields_in_the_matrix() {
    let d = doc(
        vec![para(vec![Inline::PageRef("tab3".into())])],
        vec![para(vec![Inline::FieldRef(FieldKind::PartPages)])],
    );
    assert!(features(&d).contains(&Feature::PageFields));
    let only_ref = doc(vec![para(vec![Inline::PageRef("tab3".into())])], vec![]);
    assert!(features(&only_ref).contains(&Feature::PageFields));
    assert_eq!(check_target(&d, Target::Pdf), Ok(vec![]));
    assert_eq!(check_target(&d, Target::Docx), Ok(vec![]));
    assert_eq!(check_target(&d, Target::Html), Ok(vec!["no pages in HTML"]));
}

// REQ: FOLIO-REQ-170
#[test]
fn a_part_total_in_a_part_of_several_sections_is_noted_for_docx_only() {
    let sec = |restart: bool, blocks: Vec<Block>| {
        let mut s = Section::new(page(), blocks);
        s.restart_page_numbers = restart;
        s.footer = vec![Block::Field(FieldKind::PartPages)];
        s
    };
    let one = |sections: Vec<Section>| Document {
        meta: doc(vec![], vec![]).meta,
        body: Body::Flow(sections),
    };
    let text = || vec![para(vec![Inline::Text("x".into())])];
    let note = |d: &Document, t: Target| {
        check_target(d, t)
            .unwrap()
            .iter()
            .any(|n| n.contains("SECTIONPAGES"))
    };
    // Every section its own part (the binder): the counts agree, no note.
    let binder = one(vec![
        sec(false, text()),
        sec(true, text()),
        sec(true, text()),
    ]);
    assert!(!note(&binder, Target::Docx));
    // A part of two sections: Word counts each section alone.
    let wide = one(vec![sec(false, text()), sec(false, text())]);
    assert!(note(&wide, Target::Docx));
    assert!(!note(&wide, Target::Pdf) && !note(&wide, Target::Html));
    // A restart in a section without blocks starts no part, so the part still has two sections.
    let empty = one(vec![
        sec(false, text()),
        sec(true, vec![]),
        sec(true, text()),
    ]);
    assert!(note(&empty, Target::Docx));
    // Several sections but no part total: nothing to note.
    let mut plain = one(vec![sec(false, text()), sec(false, text())]);
    let Body::Flow(ss) = &mut plain.body else {
        panic!("flow");
    };
    for s in ss.iter_mut() {
        s.footer.clear();
    }
    assert!(!note(&plain, Target::Docx));
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! DOCX field refresh and page-number restart tests (tasks F3.6, F3.7).

#![allow(clippy::unwrap_used)]

mod common;
use common::{part, well_formed};
use tool_folio_codec::ZipArchive;
use tool_folio_core::{Emu, Limits};
use tool_folio_docx::render_docx;
use tool_folio_ir::{
    Block, Body, Document, FieldKind, Inline, Meta, PageSetup, Pagination, Para, Section,
};

fn page() -> PageSetup {
    PageSetup {
        width: Emu::from_points(612).unwrap(),
        height: Emu::from_points(792).unwrap(),
        margin: Emu::from_points(72).unwrap(),
    }
}
fn doc(sections: Vec<Section>) -> Document {
    Document {
        meta: Meta {
            title: "T".into(),
            author: "A".into(),
            date: "2026-11-22".into(),
            lang: "en".into(),
        },
        body: Body::Flow(sections),
    }
}
fn text_para(s: &str) -> Block {
    Block::Para(Para {
        role: String::new(),
        inlines: vec![Inline::Text(s.into())],
        pagination: Pagination::default(),
        align: None,
    })
}

// REQ: FOLIO-REQ-031
#[test]
fn update_fields_is_set_only_when_fields_need_it() {
    // A table of contents and a total-page count need a refresh; a PAGE field does not (Word fills it as it lays the page out).
    for f in [FieldKind::Toc, FieldKind::NumPages] {
        let b = render_docx(
            &doc(vec![Section::new(page(), vec![Block::Field(f)])]),
            &Limits::default(),
        )
        .unwrap();
        let s = part(&b, "word/settings.xml");
        assert!(s.contains("<w:updateFields w:val=\"true\"/>") && well_formed(&s));
        assert!(part(&b, "[Content_Types].xml").contains("/word/settings.xml"));
        assert!(part(&b, "word/_rels/document.xml.rels").contains("Target=\"settings.xml\""));
    }
    for blocks in [vec![Block::Field(FieldKind::Page)], vec![text_para("x")]] {
        let b = render_docx(&doc(vec![Section::new(page(), blocks)]), &Limits::default()).unwrap();
        assert!(ZipArchive::parse(&b, &Limits::default())
            .unwrap()
            .find("word/settings.xml")
            .is_none());
    }
}

// REQ: FOLIO-REQ-031
#[test]
fn a_page_number_in_a_footer_does_not_ask_word_to_update_fields() {
    let mut s = Section::new(page(), vec![]);
    s.footer = vec![Block::Field(FieldKind::Page)];
    let b = render_docx(&doc(vec![s]), &Limits::default()).unwrap();
    assert!(ZipArchive::parse(&b, &Limits::default())
        .unwrap()
        .find("word/settings.xml")
        .is_none());
}

// REQ: FOLIO-REQ-031
#[test]
fn a_total_page_count_in_a_footer_triggers_update() {
    let mut s = Section::new(page(), vec![]);
    s.footer = vec![Block::Para(Para {
        role: String::new(),
        inlines: vec![Inline::FieldRef(FieldKind::NumPages)],
        pagination: Pagination::default(),
        align: None,
    })];
    let b = render_docx(&doc(vec![s]), &Limits::default()).unwrap();
    assert!(part(&b, "word/settings.xml").contains("updateFields"));
}

// REQ: FOLIO-REQ-031
#[test]
fn page_numbers_restart_per_section() {
    let a = Section::new(page(), vec![text_para("a")]);
    let mut c = Section::new(page(), vec![text_para("c")]);
    c.restart_page_numbers = true;
    c.different_first_page = true;
    let x = part(
        &render_docx(&doc(vec![a, c]), &Limits::default()).unwrap(),
        "word/document.xml",
    );
    assert_eq!(x.matches("<w:pgNumType w:start=\"1\"/>").count(), 1);
    assert!(x.contains("<w:pgNumType w:start=\"1\"/><w:titlePg/></w:sectPr>"));
    assert!(well_formed(&x));
}

fn ref_para(name: &str) -> Block {
    Block::Para(Para {
        role: String::new(),
        inlines: vec![
            Inline::Text("Tab 3 page ".into()),
            Inline::PageRef(name.into()),
        ],
        pagination: Pagination::default(),
        align: None,
    })
}

fn anchor_para(name: &str) -> Block {
    Block::Para(Para {
        role: String::new(),
        inlines: vec![Inline::Text("Tab 3".into()), Inline::Anchor(name.into())],
        pagination: Pagination::default(),
        align: None,
    })
}

// REQ: FOLIO-REQ-170
#[test]
fn a_part_total_is_a_sectionpages_field_that_asks_word_to_update() {
    let mut s = Section::new(page(), vec![text_para("Example Co")]);
    s.footer = vec![Block::Para(Para {
        role: String::new(),
        inlines: vec![
            Inline::Text("Page ".into()),
            Inline::FieldRef(FieldKind::Page),
            Inline::Text(" of ".into()),
            Inline::FieldRef(FieldKind::PartPages),
        ],
        pagination: Pagination::default(),
        align: None,
    })];
    let b = render_docx(&doc(vec![s]), &Limits::default()).unwrap();
    let footer = part(&b, "word/footer1.xml");
    assert!(
        footer.contains(
            "<w:fldSimple w:instr=\" SECTIONPAGES \"><w:r><w:t>1</w:t></w:r></w:fldSimple>"
        ),
        "{footer}"
    );
    assert!(well_formed(&footer));
    assert!(part(&b, "word/settings.xml").contains("updateFields"));
    let b = render_docx(
        &doc(vec![Section::new(
            page(),
            vec![Block::Field(FieldKind::PartPages)],
        )]),
        &Limits::default(),
    )
    .unwrap();
    assert!(part(&b, "word/document.xml").contains(" SECTIONPAGES "));
}

// REQ: FOLIO-REQ-170
#[test]
fn a_page_reference_is_a_pageref_field_to_an_existing_bookmark() {
    let d = doc(vec![Section::new(
        page(),
        vec![ref_para("tab3"), anchor_para("tab3")],
    )]);
    let b = render_docx(&d, &Limits::default()).unwrap();
    let x = part(&b, "word/document.xml");
    assert!(
        x.contains(
            "<w:fldSimple w:instr=\" PAGEREF tab3 \\h \"><w:r><w:t>1</w:t></w:r></w:fldSimple>"
        ),
        "{x}"
    );
    assert!(x.contains("w:name=\"tab3\""));
    assert!(well_formed(&x));
    assert!(part(&b, "word/settings.xml").contains("updateFields"));
    let missing = doc(vec![Section::new(page(), vec![ref_para("tab3")])]);
    assert!(render_docx(&missing, &Limits::default()).is_err());
    let bad = doc(vec![Section::new(page(), vec![ref_para("3tab")])]);
    assert!(render_docx(&bad, &Limits::default()).is_err());
}

// REQ: FOLIO-REQ-170
#[test]
fn a_count_field_in_any_header_or_footer_slot_asks_word_to_update() {
    let field = |k: FieldKind| vec![Block::Field(k)];
    // Each slot alone, with a per-part field and a document total: the first-page footer and
    // header, the ordinary header and footer.
    for k in [FieldKind::PartPages, FieldKind::NumPages] {
        let slots: [fn(&mut Section, Vec<Block>); 4] = [
            |s, b| s.first_footer = Some(b),
            |s, b| s.first_header = b,
            |s, b| s.footer = b,
            |s, b| s.header = b,
        ];
        for (n, set) in slots.iter().enumerate() {
            let mut s = Section::new(page(), vec![text_para("body")]);
            s.different_first_page = true;
            set(&mut s, field(k));
            let b = render_docx(&doc(vec![s]), &Limits::default()).unwrap();
            assert!(
                part(&b, "word/settings.xml").contains("updateFields"),
                "slot {n} with {k:?}"
            );
        }
    }
    // A page-number field alone in the first-page footer needs no refresh.
    let mut s = Section::new(page(), vec![text_para("body")]);
    s.different_first_page = true;
    s.first_footer = Some(field(FieldKind::Page));
    let b = render_docx(&doc(vec![s]), &Limits::default()).unwrap();
    assert!(ZipArchive::parse(&b, &Limits::default())
        .unwrap()
        .find("word/settings.xml")
        .is_none());
}

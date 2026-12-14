// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! DOCX header and footer tests (task F3.4).

#![allow(clippy::unwrap_used, clippy::many_single_char_names)]

mod common;
use common::{part, well_formed};
use tool_folio_codec::ZipArchive;
use tool_folio_core::{Emu, FolioError, Limits};
use tool_folio_docx::render_docx;
use tool_folio_ir::{
    Block, Body, Document, FieldKind, Inline, Meta, PageSetup, Pagination, Para, Section,
};

fn para(inl: Vec<Inline>) -> Block {
    Block::Para(Para {
        role: "chrome".into(),
        inlines: inl,
        pagination: Pagination::default(),
        align: None,
    })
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
fn page() -> PageSetup {
    PageSetup {
        width: Emu::from_points(612).unwrap(),
        height: Emu::from_points(792).unwrap(),
        margin: Emu::from_points(72).unwrap(),
    }
}
fn names(b: &[u8]) -> Vec<String> {
    let z = ZipArchive::parse(b, &Limits::default()).unwrap();
    z.entries().iter().map(|e| e.name().to_string()).collect()
}

// REQ: FOLIO-REQ-029
#[test]
fn header_and_footer_parts_references_and_content_types() {
    let mut s = Section::new(page(), vec![para(vec![Inline::Text("body".into())])]);
    s.header = vec![para(vec![Inline::Text("Running".into())])];
    s.footer = vec![para(vec![Inline::FieldRef(FieldKind::Page)])];
    s.different_first_page = true;
    let b = render_docx(&doc(vec![s]), &Limits::default()).unwrap();
    let n = names(&b);
    assert!(
        n.contains(&"word/header1.xml".to_string()) && n.contains(&"word/footer1.xml".to_string())
    );
    let d = part(&b, "word/document.xml");
    assert!(d.contains("<w:headerReference w:type=\"default\" r:id=\"rIdH1\"/>"));
    assert!(d.contains("<w:footerReference w:type=\"default\" r:id=\"rIdF1\"/>"));
    assert!(d.contains("<w:footerReference w:type=\"first\" r:id=\"rIdF1\"/>"));
    // A distinct first page with no first header still gets an (empty) first-header part, so the section does
    // not inherit the previous section's first-page header.
    assert!(d.contains("<w:headerReference w:type=\"first\" r:id=\"rIdH1f\"/>"));
    assert!(!part(&b, "word/header1f.xml").contains("<w:t"));
    assert!(d.contains("<w:titlePg/>"));
    // References precede page geometry in sectPr.
    assert!(d.find("headerReference").unwrap() < d.find("<w:pgSz").unwrap());
    let r = part(&b, "word/_rels/document.xml.rels");
    assert!(r.contains("Id=\"rIdH1\"") && r.contains("Target=\"header1.xml\""));
    assert!(r.contains("Id=\"rIdF1\"") && r.contains("/footer\" Target=\"footer1.xml\""));
    let ct = part(&b, "[Content_Types].xml");
    assert!(ct.contains("/word/header1.xml") && ct.contains("wordprocessingml.footer+xml"));
    for p in [
        "word/header1.xml",
        "word/footer1.xml",
        "word/document.xml",
        "[Content_Types].xml",
        "word/_rels/document.xml.rels",
    ] {
        assert!(well_formed(&part(&b, p)), "{p}");
    }
    assert!(part(&b, "word/footer1.xml").contains("w:instr=\" PAGE \""));
}

// REQ: FOLIO-REQ-029
#[test]
fn each_section_gets_its_own_parts() {
    let mut a = Section::new(page(), vec![]);
    a.footer = vec![para(vec![Inline::Text("A".into())])];
    let mut c = Section::new(page(), vec![]);
    c.footer = vec![para(vec![Inline::Text("C".into())])];
    let b = render_docx(&doc(vec![a, c]), &Limits::default()).unwrap();
    assert!(part(&b, "word/footer1.xml").contains(">A<"));
    assert!(part(&b, "word/footer2.xml").contains(">C<"));
    assert!(part(&b, "word/document.xml").contains("rIdF2"));
}

// REQ: FOLIO-REQ-029
#[test]
fn external_links_in_chrome_are_rejected() {
    let mut s = Section::new(page(), vec![]);
    s.header = vec![para(vec![Inline::Link {
        target: "https://example.com".into(),
        text: "x".into(),
    }])];
    assert!(matches!(
        render_docx(&doc(vec![s]), &Limits::default()),
        Err(FolioError::Unsupported(_))
    ));
}

// REQ: FOLIO-REQ-029
#[test]
fn chrome_is_validated_too() {
    use tool_folio_ir::Heading;
    let mut s = Section::new(page(), vec![]);
    s.footer = vec![Block::Heading(Heading {
        level: 9,
        inlines: vec![],
        pagination: Pagination::default(),
    })];
    assert!(matches!(
        render_docx(&doc(vec![s]), &Limits::default()),
        Err(FolioError::Invalid(_))
    ));
}

// REQ: FOLIO-REQ-029
#[test]
fn a_first_page_has_its_own_header_and_footer() {
    let mut s = Section::new(page(), vec![para(vec![Inline::Text("body".into())])]);
    s.header = vec![para(vec![Inline::Text("Running".into())])];
    s.footer = vec![para(vec![Inline::FieldRef(FieldKind::Page)])];
    s.different_first_page = true;
    s.first_header = vec![para(vec![Inline::Text("DRAFT stamp".into())])];
    s.first_footer = Some(vec![]);
    let b = render_docx(&doc(vec![s]), &Limits::default()).unwrap();
    let n = names(&b);
    for p in [
        "word/header1.xml",
        "word/header1f.xml",
        "word/footer1.xml",
        "word/footer1f.xml",
    ] {
        assert!(n.contains(&p.to_string()), "{p}");
    }
    let d = part(&b, "word/document.xml");
    assert!(d.contains("<w:headerReference w:type=\"first\" r:id=\"rIdH1f\"/>"));
    assert!(d.contains("<w:footerReference w:type=\"first\" r:id=\"rIdF1f\"/>"));
    assert!(d.contains("<w:titlePg/>"));
    assert!(part(&b, "word/header1f.xml").contains("DRAFT stamp"));
    let first_footer = part(&b, "word/footer1f.xml");
    assert!(
        well_formed(&first_footer) && !first_footer.contains("PAGE"),
        "the first footer is empty"
    );
    assert!(part(&b, "word/footer1.xml").contains("PAGE"));
    let ct = part(&b, "[Content_Types].xml");
    assert!(ct.contains("/word/header1f.xml") && ct.contains("/word/footer1f.xml"));
}

// REQ: FOLIO-REQ-029
#[test]
fn without_a_first_footer_the_footer_repeats_on_the_first_page_and_there_is_no_first_header() {
    let mut s = Section::new(page(), vec![para(vec![Inline::Text("body".into())])]);
    s.footer = vec![para(vec![Inline::FieldRef(FieldKind::Page)])];
    s.different_first_page = true;
    let b = render_docx(&doc(vec![s]), &Limits::default()).unwrap();
    let d = part(&b, "word/document.xml");
    assert!(d.contains("<w:footerReference w:type=\"first\" r:id=\"rIdF1\"/>"));
    assert!(!d.contains("headerReference"));
    assert!(!names(&b).contains(&"word/header1f.xml".to_string()));
}

// REQ: FOLIO-REQ-029
#[test]
fn a_cover_section_after_a_section_with_a_first_page_header_has_an_empty_first_header() {
    use tool_folio_ir::Cover;
    let mut first = Section::new(page(), vec![para(vec![Inline::Text("one".into())])]);
    first.different_first_page = true;
    first.first_header = vec![para(vec![Inline::Text("FIRST HEADER".into())])];
    let cover = Cover {
        offset: Emu::from_points(72).unwrap(),
        title: "Cover".into(),
        subtitle: String::new(),
        date: String::new(),
        parties: Vec::new(),
    };
    let covered = Section::with_cover(page(), &cover, Vec::new());
    let b = render_docx(&doc(vec![first, covered]), &Limits::default()).unwrap();
    let d = part(&b, "word/document.xml");
    assert!(d.contains("<w:headerReference w:type=\"first\" r:id=\"rIdH1f\"/>"));
    assert!(
        d.contains("<w:headerReference w:type=\"first\" r:id=\"rIdH2f\"/>"),
        "the cover section names its own first header"
    );
    assert!(part(&b, "word/header1f.xml").contains("FIRST HEADER"));
    let empty = part(&b, "word/header2f.xml");
    assert!(well_formed(&empty) && !empty.contains("<w:t") && empty.contains("<w:p/>"));
    // Its first footer is empty too.
    assert!(!part(&b, "word/footer2f.xml").contains("<w:t"));
}

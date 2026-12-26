// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! PDF and DOCX parity of a typed clause label (REQ-245): one IR paragraph with a hanging role
//! and `label<TAB>text`. DOCX writes the hanging indent as `w:ind w:left w:hanging` and the tab
//! as `w:tab`, with no `w:defaultTabStop`, so Word puts the text at its implicit stop on the left
//! indent (default stops every 720 twips); the PDF layout puts the text after the tab at the
//! same position from the margin.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use tool_folio::{
    render_with, Block, Body, Document, Emu, Inline, Level, Limits, Meta, Options, PageSetup,
    Pagination, Para, ParaStyle, RoleStyle, Section, Target, Theme,
};
use tool_folio_layout::{layout, Fonts, ItemKind, Options as LayoutOptions};

fn pts(n: i64) -> Emu {
    Emu::from_points(n).unwrap()
}

fn clause_doc(texts: &[&str]) -> Document {
    let blocks = texts
        .iter()
        .map(|t| {
            Block::Para(Para {
                role: "clause".into(),
                inlines: vec![Inline::Text((*t).into())],
                pagination: Pagination::default(),
                align: None,
            })
        })
        .collect();
    let page = PageSetup {
        width: pts(612),
        height: pts(792),
        margin: pts(72),
    };
    Document {
        meta: Meta {
            title: "Clause labels".into(),
            author: "Synthetic".into(),
            date: "2026-01-01".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![Section::new(page, blocks)]),
    }
}

fn theme() -> Theme {
    let mut t = Theme::standard();
    t.roles.insert(
        "clause".into(),
        RoleStyle {
            para: ParaStyle {
                indent_left: pts(36),
                first_line: pts(-36),
                ..ParaStyle::default()
            },
            ..RoleStyle::default()
        },
    );
    t
}

fn part(bytes: &[u8], name: &str) -> String {
    let z = tool_folio_codec::ZipArchive::parse(bytes, &Limits::default()).unwrap();
    z.find(name).map_or_else(String::new, |e| {
        String::from_utf8(z.read(e).unwrap()).unwrap()
    })
}

// REQ: FOLIO-REQ-245
#[test]
fn a_clause_label_and_tab_land_on_the_left_indent_in_pdf_layout_and_in_docx() {
    let d = clause_doc(&["1.1\tThe first clause.", "(a)\tA sub-clause."]);
    let opts = Options {
        theme: theme(),
        level: Level::Store,
        ..Options::default()
    };
    let docx = render_with(&d, Target::Docx, &opts).unwrap();
    let body = part(&docx.bytes, "word/document.xml");
    let styles = part(&docx.bytes, "word/styles.xml");
    let settings = part(&docx.bytes, "word/settings.xml");
    assert!(body.contains("1.1</w:t><w:tab/>"), "{body}");
    assert!(body.contains("(a)</w:t><w:tab/>"));
    assert!(
        styles.contains("<w:ind w:left=\"720\" w:hanging=\"720\"/>"),
        "{styles}"
    );
    // Written only for some documents; never with a default tab stop of its own.
    assert!(!settings.contains("defaultTabStop"));

    let t = layout(
        &d,
        &Fonts::tinos(&Limits::default()).unwrap(),
        &opts.theme,
        &LayoutOptions::default(),
    )
    .unwrap();
    let margin = pts(72).raw();
    let starts: Vec<(i64, String)> = t.pages[0]
        .items
        .iter()
        .filter_map(|it| match &it.kind {
            ItemKind::Text(x) => Some((it.x.raw() - margin, x.text.clone())),
            _ => None,
        })
        .collect();
    for word in ["The", "A"] {
        let x = starts.iter().find(|s| s.1.starts_with(word)).unwrap().0;
        assert_eq!(x, pts(36).raw(), "{word}: the w:left of the DOCX style");
    }
    for label in ["1.1 ", "(a) "] {
        assert!(starts.iter().any(|s| s.0 == 0 && s.1 == label));
    }
    // PDF renders and the HTML writer keeps the tab character (a browser shows it as white
    // space: HTML has no hanging tab stop; documented in CONSUMING.md).
    assert!(render_with(&d, Target::Pdf, &opts).is_ok());
    let html = render_with(&d, Target::Html, &opts).unwrap();
    assert!(String::from_utf8(html.bytes)
        .unwrap()
        .contains("1.1\tThe first clause."));
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Document shell and block structure: hand-checked goldens (task F7.1).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

mod common;

use common::{body_of, check_structure, doc, meta, para, render};
use tool_folio_core::{Emu, FolioError, Limits};
use tool_folio_html::{render_html, render_html_with_notes, RenderOptions};
use tool_folio_ir::{
    Block, Body, BreakKind, Document, FieldKind, Heading, Inline, List, PageSetup, Pagination,
    Para, Section, Sheet,
};
use tool_folio_layout::{RoleStyle, Theme};

fn heading(level: u8, t: &str) -> Block {
    Block::Heading(Heading {
        level,
        inlines: vec![Inline::Text(t.into())],
        pagination: Pagination::default(),
    })
}

// REQ: FOLIO-REQ-098
#[test]
fn the_shell_is_a_complete_html5_document() {
    let html = render(&doc(vec![para("Hello")]));
    check_structure(&html).unwrap();
    assert!(
        html.starts_with("<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n")
    );
    assert!(html.contains(
        "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data:; style-src 'unsafe-inline'\">\n"
    ));
    assert!(html.contains("<meta name=\"author\" content=\"A. Author\">\n"));
    assert!(html.contains("<meta name=\"dcterms.created\" content=\"2026-11-21\">\n"));
    assert!(html.contains("<title>Report</title>\n<style>\n"));
    assert!(html.ends_with("</main>\n</body>\n</html>\n"));
    assert_eq!(
        body_of(&html),
        "<section class=\"sec\">\n<p>Hello</p>\n</section>\n"
    );
    assert!(
        !html.contains("http://") && !html.contains("https://"),
        "no external reference"
    );
}

// REQ: FOLIO-REQ-098
#[test]
fn a_blank_title_and_author_are_handled() {
    let mut d = doc(vec![para("x")]);
    d.meta.title = "  ".into();
    d.meta.author = String::new();
    let html = render(&d);
    assert!(html.contains("<title>Untitled</title>"));
    assert!(!html.contains("name=\"author\""));
    check_structure(&html).unwrap();
}

// REQ: FOLIO-REQ-098
#[test]
fn a_workbook_is_unsupported_through_the_matrix() {
    let d = Document {
        meta: meta(),
        body: Body::Workbook(vec![Sheet {
            name: "S".into(),
            columns: 1,
            ..Sheet::default()
        }]),
    };
    let e = render_html(&d, &Theme::standard(), &RenderOptions::default());
    assert_eq!(
        e,
        Err(FolioError::Unsupported(
            "HTML output of a workbook is not written yet"
        ))
    );
}

// REQ: FOLIO-REQ-098
#[test]
fn validation_and_theme_errors_pass_through() {
    let mut d = doc(vec![heading(7, "x")]);
    assert!(matches!(
        render_html(&d, &Theme::standard(), &RenderOptions::default()),
        Err(FolioError::Invalid(_))
    ));
    d = doc(vec![para("x")]);
    let mut theme = Theme::standard();
    theme.leading_percent = 1;
    assert_eq!(
        render_html(&d, &theme, &RenderOptions::default()),
        Err(FolioError::Invalid("theme value out of range"))
    );
    d.meta.lang = String::new();
    assert!(render_html(&d, &Theme::standard(), &RenderOptions::default()).is_err());
}

// REQ: FOLIO-REQ-104
#[test]
fn headings_paragraphs_and_inlines_golden() {
    let mut theme = Theme::standard();
    theme.roles.insert(
        "note".into(),
        RoleStyle {
            bold: false,
            size: Some(Emu::from_points(9).unwrap()),
            ink: None,
            ..tool_folio_layout::RoleStyle::default()
        },
    );
    let p = Block::Para(Para {
        role: "note".into(),
        inlines: vec![
            Inline::Text("a ".into()),
            Inline::Run {
                role: "bold".into(),
                text: "b".into(),
            },
            Inline::Run {
                role: "note".into(),
                text: "n".into(),
            },
            Inline::Run {
                role: "nosuch".into(),
                text: "u".into(),
            },
            Inline::Highlight("h".into()),
            Inline::Anchor("top".into()),
            Inline::Link {
                target: "https://x.example/p?a=1&b=2".into(),
                text: "L".into(),
            },
            Inline::Link {
                target: "#top".into(),
                text: "up".into(),
            },
            Inline::FieldRef(FieldKind::Page),
        ],
        pagination: Pagination {
            keep_with_next: true,
            widow_orphan: true,
            page_break_before: true,
        },
        align: None,
    });
    let d = doc(vec![heading(1, "Title"), heading(3, "Sub"), p]);
    let html = render_html(&d, &theme, &RenderOptions::default()).unwrap();
    check_structure(&html).unwrap();
    assert_eq!(
        body_of(&html),
        "<section class=\"sec\">\n<h1 id=\"h-1\">Title</h1>\n<h3 id=\"h-2\">Sub</h3>\n\
         <p class=\"r-note kwn pbb\">a <strong class=\"r-bold\">b</strong>\
         <span class=\"r-note\">n</span>u<mark>h</mark><a id=\"a-top\"></a>\
         <a href=\"https://x.example/p?a=1&amp;b=2\" rel=\"noopener noreferrer\">L</a>\
         <a href=\"#a-top\">up</a></p>\n</section>\n"
    );
    assert!(html.contains(".r-note{font-size:9pt;}\n"));
    assert!(html.contains(".r-bold{font-weight:bold;}\n"));
    assert!(!html.contains(".r-nosuch"));
}

// REQ: FOLIO-REQ-104
#[test]
fn lists_breaks_and_fields_golden() {
    let item = |t: &str| vec![Inline::Text(t.into())];
    let d = doc(vec![
        Block::List(List {
            numbering: 1,
            ordered: false,
            items: vec![item("a"), item("b")],
        }),
        Block::List(List {
            numbering: 2,
            ordered: true,
            items: vec![item("c")],
        }),
        Block::Break(BreakKind::Page),
        Block::Break(BreakKind::Line),
        Block::Field(FieldKind::Page),
        Block::Field(FieldKind::NumPages),
    ]);
    let html = render(&d);
    check_structure(&html).unwrap();
    assert_eq!(
        body_of(&html),
        "<section class=\"sec\">\n<ul>\n<li>a</li>\n<li>b</li>\n</ul>\n<ol>\n<li>c</li>\n</ol>\n\
         <div class=\"page-break\" aria-hidden=\"true\"></div>\n<br>\n</section>\n"
    );
    let (_, notes) =
        render_html_with_notes(&d, &Theme::standard(), &RenderOptions::default()).unwrap();
    assert!(notes.contains(&"no pages in HTML") && notes.contains(&"page break is a CSS hint"));
}

// REQ: FOLIO-REQ-104
#[test]
fn the_contents_field_lists_body_headings_with_working_links() {
    let d = doc(vec![
        Block::Field(FieldKind::Toc),
        heading(1, "One & <Two>"),
        para("x"),
        heading(2, "Three"),
    ]);
    let html = render(&d);
    check_structure(&html).unwrap();
    assert_eq!(
        body_of(&html),
        "<section class=\"sec\">\n<nav class=\"toc\" aria-label=\"Contents\">\n<ol>\n\
         <li class=\"toc-l1\"><a href=\"#h-1\">One &amp; &lt;Two&gt;</a></li>\n\
         <li class=\"toc-l2\"><a href=\"#h-2\">Three</a></li>\n</ol>\n</nav>\n\
         <h1 id=\"h-1\">One &amp; &lt;Two&gt;</h1>\n<p>x</p>\n<h2 id=\"h-2\">Three</h2>\n</section>\n"
    );
    // No headings: nothing is written, not an empty list.
    assert_eq!(
        body_of(&render(&doc(vec![Block::Field(FieldKind::Toc)]))),
        "<section class=\"sec\">\n</section>\n"
    );
}

// REQ: FOLIO-REQ-104
#[test]
fn sections_with_headers_footers_and_their_own_page() {
    let big = PageSetup {
        width: Emu::from_inches(11).unwrap(),
        height: Emu::from_inches(8).unwrap(),
        margin: Emu::from_inches(1).unwrap(),
    };
    let mut s1 = Section::new(common::page(), vec![heading(1, "A")]);
    s1.header = vec![heading(1, "Chrome"), Block::Field(FieldKind::Toc)];
    s1.footer = vec![para("foot"), Block::Field(FieldKind::Page)];
    let s2 = Section::new(big, vec![heading(1, "B")]);
    let d = Document {
        meta: meta(),
        body: Body::Flow(vec![s1, s2]),
    };
    let html = render(&d);
    check_structure(&html).unwrap();
    assert_eq!(
        body_of(&html),
        "<section class=\"sec\">\n<header class=\"chrome\">\n<h1>Chrome</h1>\n</header>\n\
         <h1 id=\"h-1\">A</h1>\n<footer class=\"chrome\">\n<p>foot</p>\n</footer>\n</section>\n\
         <section class=\"sec s1\">\n<h1 id=\"h-2\">B</h1>\n</section>\n"
    );
    assert!(html.contains("@page{size:576pt 792pt;margin:72pt}\n"));
    assert!(html
        .contains("@page s1{size:792pt 576pt;margin:72pt}\nsection.s1{page:s1;max-width:648pt}\n"));
}

// REQ: FOLIO-REQ-104
#[test]
fn an_empty_document_renders_an_empty_main() {
    let html = render(&doc(Vec::new()));
    check_structure(&html).unwrap();
    assert_eq!(body_of(&html), "<section class=\"sec\">\n</section>\n");
    let _ = Limits::default();
}

// REQ: FOLIO-REQ-098
#[test]
fn the_meta_elements_come_in_a_fixed_order_charset_then_policy() {
    let html = render(&doc(vec![para("x")]));
    let at = |needle: &str| {
        html.find(needle)
            .unwrap_or_else(|| panic!("missing {needle}"))
    };
    let order = [
        at("<meta charset=\"utf-8\">"),
        at("http-equiv=\"Content-Security-Policy\""),
        at("name=\"viewport\""),
        at("name=\"generator\""),
        at("name=\"author\""),
        at("name=\"dcterms.created\""),
        at("<title>"),
        at("<style>"),
    ];
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
}

// REQ: FOLIO-REQ-099
#[test]
fn anchor_ids_are_unique_and_links_reach_the_first_and_the_headings() {
    let anchor = |n: &str| Para {
        role: String::new(),
        inlines: vec![Inline::Anchor(n.into())],
        pagination: Pagination::default(),
        align: None,
    };
    let link = |t: &str| Para {
        role: String::new(),
        inlines: vec![Inline::Link {
            target: t.into(),
            text: "l".into(),
        }],
        pagination: Pagination::default(),
        align: None,
    };
    let mut s1 = Section::new(
        common::page(),
        vec![
            Block::Para(anchor("x")),
            Block::Para(anchor("x")),
            heading(1, "H"),
            Block::Para(link("#x")),
            Block::Para(link("#h-1")),
            Block::Para(link("#x2")),
        ],
    );
    s1.header = vec![Block::Para(anchor("x"))];
    let d = Document {
        meta: meta(),
        body: Body::Flow(vec![s1]),
    };
    let html = render(&d);
    check_structure(&html).unwrap();
    assert_eq!(html.matches("id=\"a-x\"").count(), 1);
    assert_eq!(html.matches("id=\"a-x~2\"").count(), 1);
    assert_eq!(html.matches("id=\"a-x~3\"").count(), 1);
    assert!(
        html.contains("<a href=\"#a-x\">l</a>"),
        "links go to the first"
    );
    assert!(html.contains("<a href=\"#h-1\">l</a>") && html.contains("<h1 id=\"h-1\">"));
    assert!(html.contains("<a href=\"#a-x2\">l</a>"));
    // An anchor really called "x~2" cannot take the suffixed id: `~` is encoded.
    assert_ne!(common::render(&doc(vec![Block::Para(anchor("x~2"))])), html);
    assert!(common::render(&doc(vec![Block::Para(anchor("x~2"))])).contains("id=\"a-x_7e2\""));
}

// REQ: FOLIO-REQ-171
#[test]
fn part_totals_and_page_references_are_omitted_and_noted() {
    let d = doc(vec![
        Block::Para(Para {
            role: String::new(),
            inlines: vec![
                Inline::Text("Tab 3 page ".into()),
                Inline::PageRef("tab3".into()),
                Inline::Anchor("tab3".into()),
            ],
            pagination: Pagination::default(),
            align: None,
        }),
        Block::Field(FieldKind::PartPages),
    ]);
    let html = render(&d);
    check_structure(&html).unwrap();
    assert_eq!(
        body_of(&html),
        "<section class=\"sec\">\n<p>Tab 3 page<a id=\"a-tab3\"></a></p>\n</section>\n"
    );
    let (_, notes) =
        render_html_with_notes(&d, &Theme::standard(), &RenderOptions::default()).unwrap();
    assert!(
        notes.iter().any(|n| n.contains("no pages in HTML")),
        "{notes:?}"
    );
}

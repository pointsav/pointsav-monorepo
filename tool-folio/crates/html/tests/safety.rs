// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Escaping, the URL allow-list and the absence of active content (task F7.1).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

mod common;

use common::{check_structure, doc, meta, para, render, table, text_cell};
use tool_folio_core::FolioError;
use tool_folio_html::{render_html, RenderOptions};
use tool_folio_ir::{Block, Body, Document, Heading, Inline, Pagination, Para, Section};
use tool_folio_layout::{RoleStyle, Theme};

const EVIL: &str = "<script>alert(1)</script>\"><img src=x onerror=alert(1)>'&";

fn para_of(inlines: Vec<Inline>) -> Block {
    Block::Para(Para {
        role: String::new(),
        inlines,
        pagination: Pagination::default(),
        align: None,
    })
}

// REQ: FOLIO-REQ-099
#[test]
fn hostile_text_in_every_text_position_is_inert() {
    let mut d = doc(vec![
        para(EVIL),
        para_of(vec![
            Inline::Run {
                role: "bold".into(),
                text: EVIL.into(),
            },
            Inline::Highlight(EVIL.into()),
            Inline::Link {
                target: "https://a.example/?q=\"><script>".into(),
                text: EVIL.into(),
            },
            Inline::Anchor(EVIL.into()),
        ]),
        Block::Heading(Heading {
            level: 2,
            inlines: vec![Inline::Text(EVIL.into())],
            pagination: Pagination::default(),
        }),
        Block::Table(table(1, vec![vec![text_cell(EVIL)]], 1)),
    ]);
    d.meta.title = EVIL.into();
    d.meta.author = EVIL.into();
    let html = render(&d);
    check_structure(&html).unwrap();
    assert!(!html.contains("<script"), "no script element");
    assert!(!html.contains("<img src=x"), "no injected element");
    assert!(!html.contains("onerror=alert") || html.contains("&lt;img src=x onerror=alert"));
    assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;&quot;&gt;&lt;img src=x onerror=alert(1)&gt;&#39;&amp;"));
}

// REQ: FOLIO-REQ-099
#[test]
fn language_and_role_names_cannot_break_out() {
    let mut theme = Theme::standard();
    let evil_role = "x\"><script>alert(1)</script>";
    theme.roles.insert(
        evil_role.into(),
        RoleStyle {
            bold: true,
            size: None,
            ink: None,
            ..tool_folio_layout::RoleStyle::default()
        },
    );
    let d = doc(vec![para_of(vec![Inline::Run {
        role: evil_role.into(),
        text: "t".into(),
    }])]);
    let html = render_html(&d, &theme, &RenderOptions::default()).unwrap();
    check_structure(&html).unwrap();
    assert!(html.contains("class=\"r-x_22_3e_3cscript_3ealert_281_29_3c_2fscript_3e\""));
    assert!(html.contains(".r-x_22_3e_3cscript_3ealert_281_29_3c_2fscript_3e{font-weight:bold;}"));
    assert!(!html.contains("<script"));
    // A language tag is validated by the IR; a bad one never reaches the attribute.
    let mut bad = doc(vec![para("x")]);
    bad.meta.lang = "en\"><script>".into();
    assert!(render_html(&bad, &Theme::standard(), &RenderOptions::default()).is_err());
}

// REQ: FOLIO-REQ-099
#[test]
fn dangerous_link_targets_are_refused_and_good_ones_pass() {
    for bad in [
        "javascript:alert(1)",
        "JAVASCRIPT:alert(1)",
        " javascript:alert(1)",
        "java\tscript:alert(1)",
        "data:text/html;base64,PHNjcmlwdD4=",
        "vbscript:msgbox",
        "file:///etc/passwd",
        "//evil.example",
        "\\\\evil.example",
        "blob:x",
        "",
    ] {
        let d = doc(vec![para_of(vec![Inline::Link {
            target: bad.into(),
            text: "x".into(),
        }])]);
        assert_eq!(
            render_html(&d, &Theme::standard(), &RenderOptions::default()),
            Err(FolioError::Invalid("link target is not an allowed URL")),
            "{bad:?}"
        );
    }
    for good in [
        "http://a.example",
        "https://a.example/a?b=c&d=e",
        "mailto:x@a.example",
        "doc.html",
        "../x/y.html#z",
    ] {
        let d = doc(vec![para_of(vec![Inline::Link {
            target: good.into(),
            text: "x".into(),
        }])]);
        let html = render(&d);
        check_structure(&html).unwrap();
        assert!(html.contains("<a href=\""));
    }
}

// REQ: FOLIO-REQ-099
#[test]
fn a_link_in_a_header_or_footer_is_checked_too() {
    let mut s = Section::new(common::page(), vec![para("x")]);
    s.footer = vec![para_of(vec![Inline::Link {
        target: "javascript:1".into(),
        text: "x".into(),
    }])];
    let d = Document {
        meta: meta(),
        body: Body::Flow(vec![s]),
    };
    assert!(render_html(&d, &Theme::standard(), &RenderOptions::default()).is_err());
}

// REQ: FOLIO-REQ-099
#[test]
fn no_active_content_and_a_strict_policy_in_every_output() {
    let d = doc(vec![
        para("x"),
        Block::Table(table(1, vec![vec![text_cell("y")]], 1)),
    ]);
    let html = render(&d);
    let lower = html.to_ascii_lowercase();
    for banned in [
        "<script",
        "<iframe",
        "<object",
        "<embed",
        "<link",
        "<base",
        "<form",
        "javascript:",
        "@import",
        "url(",
        "srcdoc",
        " on",
    ] {
        assert!(!lower.contains(banned), "{banned}");
    }
    assert_eq!(html.matches("Content-Security-Policy").count(), 1);
    assert!(html.find("Content-Security-Policy").unwrap() < html.find("<style>").unwrap());
}

// REQ: FOLIO-REQ-099
#[test]
fn control_characters_in_text_become_replacement_characters() {
    let html = render(&doc(vec![para("a\u{1}b\u{0}c\u{85}d")]));
    check_structure(&html).unwrap();
    assert!(html.contains("<p>a\u{FFFD}b\u{FFFD}c\u{FFFD}d</p>"));
}

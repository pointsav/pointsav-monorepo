// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The stylesheet follows the theme (task F7.1).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

mod common;

use common::{doc, para};
use tool_folio_core::{Emu, Ink};
use tool_folio_html::{render_html, RenderOptions};
use tool_folio_layout::Theme;

fn css_of(theme: &Theme) -> String {
    let html = render_html(&doc(vec![para("x")]), theme, &RenderOptions::default()).unwrap();
    let start = html.find("<style>\n").unwrap() + 8;
    let end = html.find("</style>").unwrap();
    html[start..end].to_string()
}

// REQ: FOLIO-REQ-101
#[test]
fn the_standard_theme_golden_head_of_the_stylesheet() {
    let css = css_of(&Theme::standard());
    assert!(css.starts_with(
        ":root{color-scheme:light;--text:#000000;--link:#0563c1;--rule:#808080;--head-fill:#e6e6e6;--mark:#ffff00}\n\
         body{margin:0 auto;padding:12pt;background:#ffffff;color:var(--text);\
         font-family:Helvetica,Arial,sans-serif;font-size:11pt;line-height:120%}\n\
         .sec{max-width:432pt;margin:0 auto}\n\
         p{margin:0 0 6pt}\n\
         h1{font-size:24pt;margin:12pt 0 6pt}\n"
    ), "{css}");
    assert!(css.contains("h6{font-size:11pt;margin:12pt 0 6pt}\n"));
    assert!(css.contains("th,td{padding:3pt;border:0.5pt solid var(--rule);"));
}

// REQ: FOLIO-REQ-101
#[test]
fn changing_a_theme_token_changes_the_css_and_nothing_is_hard_coded_for_it() {
    let mut t = Theme::standard();
    t.body_size = Emu::from_points(14).unwrap();
    t.link_ink = Ink::Rgb(1, 2, 3);
    t.header_fill = Ink::Cmyk(0, 0, 0, 255);
    t.leading_percent = 150;
    t.cell_padding = Emu::from_points(5).unwrap();
    let css = css_of(&t);
    assert!(css.contains("--link:#010203"));
    assert!(css.contains("--head-fill:#000000"));
    assert!(css.contains("font-size:14pt;line-height:150%"));
    assert!(css.contains("th,td{padding:5pt;"));
    assert!(!css.contains("11pt;line-height"), "old value gone");
}

// REQ: FOLIO-REQ-101
#[test]
fn print_rules_page_breaks_and_the_light_scheme() {
    let css = css_of(&Theme::standard());
    for want in [
        "@page{size:576pt 792pt;margin:72pt}\n",
        "h1,h2,h3,h4,h5,h6{break-after:avoid;page-break-after:avoid}\n",
        ".kwn{break-after:avoid;page-break-after:avoid}\n",
        ".pbb{break-before:page;page-break-before:always}\n",
        "thead{display:table-header-group}\n",
        "@media print{body{padding:0}\nsection.sec{max-width:none}\n",
        "color-scheme:light",
    ] {
        assert!(css.contains(want), "{want}");
    }
    assert!(!css.contains("prefers-color-scheme"), "no dark mode");
    assert!(!css.contains("url("), "no external resource");
}

// REQ: FOLIO-REQ-101
#[test]
fn toc_indent_follows_the_theme_per_level() {
    let css = css_of(&Theme::standard());
    assert!(css.contains(".toc-l2{padding-left:12pt}\n"));
    assert!(css.contains(".toc-l6{padding-left:60pt}\n"));
}

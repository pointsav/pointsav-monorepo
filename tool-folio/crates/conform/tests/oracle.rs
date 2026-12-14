// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The synthetic statement, legal-paragraph, page-chrome and binder documents of the accountants' acceptance tests,
//! written to disk for the one-time external oracles (`pdftotext`, `pdftoppm`, `pdffonts`,
//! python-docx, `LibreOffice`) when `FOLIO_ORACLE_DIR` names a directory; skipped otherwise. The same documents
//! are checked across writers in `formatting.rs`.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

mod fixtures;

use fixtures::binder::{binder_doc, binder_theme};
use fixtures::{accountant_theme, chrome_doc, paragraph_doc, statement_doc};
use tool_folio_codec::Level;
use tool_folio_core::Limits;
use tool_folio_docx::render_docx_themed;
use tool_folio_html::{render_html, RenderOptions as HtmlOptions};
use tool_folio_layout::Fonts;
use tool_folio_pdf::{render_pdf, RenderOptions};

/// Two lists (numbered, bulleted) for the one-time check that DOCX writes real numbering.
fn lists_doc() -> tool_folio_ir::Document {
    use tool_folio_ir::{Block, Body, Document, Inline, List, Meta, PageSetup, Section};
    let items = |n: &[&str]| n.iter().map(|s| vec![Inline::Text((*s).into())]).collect();
    let pt = |n: i64| tool_folio_core::Emu::from_points(n).unwrap();
    Document {
        meta: Meta {
            title: "Lists".into(),
            author: "Synthetic".into(),
            date: "2026-03-04".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: pt(612),
                height: pt(792),
                margin: pt(72),
            },
            vec![
                Block::List(List {
                    numbering: 1,
                    ordered: true,
                    items: items(&["first", "second", "third"]),
                }),
                Block::List(List {
                    numbering: 2,
                    ordered: false,
                    items: items(&["alpha", "beta"]),
                }),
            ],
        )]),
    }
}

#[test]
fn write_the_documents_for_the_external_oracles() {
    let Some(dir) = std::env::var_os("FOLIO_ORACLE_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let theme = accountant_theme();
    let tinos = Fonts::tinos(&Limits::default()).unwrap();
    let opts = RenderOptions::default();
    for (name, d) in [
        ("statement", statement_doc()),
        ("paragraph", paragraph_doc()),
        ("chrome", chrome_doc()),
        ("lists", lists_doc()),
        ("binder", binder_doc()),
    ] {
        let theme = if name == "binder" {
            binder_theme()
        } else {
            theme.clone()
        };
        let pdf = render_pdf(&d, &tinos, &theme, &opts).unwrap();
        std::fs::write(dir.join(format!("{name}.pdf")), pdf).unwrap();
        let docx = render_docx_themed(&d, &theme, &Limits::default(), Level::Default).unwrap();
        std::fs::write(dir.join(format!("{name}.docx")), docx).unwrap();
        let html = render_html(&d, &theme, &HtmlOptions::default()).unwrap();
        std::fs::write(dir.join(format!("{name}.html")), html).unwrap();
    }
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The facade (task F7.1): each target renders a small synthetic document, a wrong body is a
//! typed error before any rendering, two renders agree, and the facade's bytes are the backend's
//! own bytes. Requirements FOLIO-REQ-163 to 166 (traced in `assurance/TRACE.tsv`).

#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::too_many_lines)]

use tool_folio::{
    render, render_with, Align, Artifact, Block, Body, BodyKind, BreakKind, Cell, CellValue,
    ColWidth, ColumnSpec, Document, EdgeBand, EdgeSide, Emu, Error, FieldKind, FolioError,
    FontChoice, Heading, Inline, Level, Limits, Meta, Options, PageSetup, Pagination, Para, Row,
    RowRole, Section, Sheet, StyleMap, Table, Target, Theme,
};

fn cell(v: CellValue) -> Cell {
    Cell {
        value: v,
        span: 1,
        role: String::new(),
        align: None,
        indent: 0,
    }
}

fn row(cells: Vec<Cell>) -> Row {
    Row {
        cells,
        can_split: false,
        role: RowRole::Body,
    }
}

fn meta() -> Meta {
    Meta {
        title: "Facade sample".into(),
        author: "Synthetic".into(),
        date: "2026-01-01".into(),
        lang: "en".into(),
    }
}

fn pts(n: i64) -> Emu {
    Emu::from_points(n).unwrap()
}

fn text(s: &str) -> Vec<Inline> {
    vec![Inline::Text(s.into())]
}

/// A heading, a paragraph and a two-column table.
fn flow() -> Document {
    let table = Table {
        columns: 2,
        column_specs: vec![
            ColumnSpec {
                width: ColWidth::Auto,
                align: None,
            },
            ColumnSpec {
                width: ColWidth::Auto,
                align: Some(Align::Right),
            },
        ],
        repeat_header_rows: 1,
        rows: vec![
            row(vec![
                cell(CellValue::Text("Item".into())),
                cell(CellValue::Text("Amount".into())),
            ]),
            row(vec![
                cell(CellValue::Text("Widgets".into())),
                cell(CellValue::Number("12.50".into())),
            ]),
        ],
        rules_from_col: None,
    };
    let blocks = vec![
        Block::Heading(Heading {
            level: 1,
            inlines: text("Facade sample"),
            pagination: Pagination::default(),
        }),
        Block::Para(Para {
            role: String::new(),
            inlines: text("One paragraph of invented text."),
            pagination: Pagination::default(),
            align: None,
        }),
        Block::Table(table),
    ];
    let page = PageSetup {
        width: pts(595),
        height: pts(842),
        margin: pts(56),
    };
    Document {
        meta: meta(),
        body: Body::Flow(vec![Section::new(page, blocks)]),
    }
}

/// One sheet: a header row, two data rows and a formula cell with its cached value.
fn workbook() -> Document {
    let sheet = Sheet {
        name: "Ledger".into(),
        columns: 2,
        rows: vec![
            row(vec![
                cell(CellValue::Text("Item".into())),
                cell(CellValue::Text("Amount".into())),
            ]),
            row(vec![
                cell(CellValue::Text("Widgets".into())),
                cell(CellValue::Number("12.50".into())),
            ]),
            row(vec![
                cell(CellValue::Text("=cmd".into())),
                cell(CellValue::Number("7".into())),
            ]),
        ],
        ..Sheet::default()
    };
    Document {
        meta: meta(),
        body: Body::Workbook(vec![sheet]),
    }
}

fn all_targets() -> [Target; 5] {
    [
        Target::Pdf,
        Target::Docx,
        Target::Html,
        Target::Xlsx,
        Target::Csv,
    ]
}

fn doc_for(t: Target) -> Document {
    match t {
        Target::Pdf | Target::Docx | Target::Html => flow(),
        Target::Xlsx | Target::Csv => workbook(),
    }
}

fn zip_has(bytes: &[u8], name: &str) -> bool {
    let z = tool_folio_codec::ZipArchive::parse(bytes, &Limits::default()).unwrap();
    z.find(name).is_some()
}

// REQ: FOLIO-REQ-163
#[test]
fn every_target_renders_a_synthetic_document_with_default_options() {
    let pdf = render(&flow(), Target::Pdf).unwrap();
    assert!(pdf.bytes.starts_with(b"%PDF-"));
    assert_eq!((pdf.media_type, pdf.extension), ("application/pdf", "pdf"));

    let docx = render(&flow(), Target::Docx).unwrap();
    assert!(zip_has(&docx.bytes, "word/document.xml"));
    assert_eq!(docx.extension, "docx");
    assert!(docx.media_type.ends_with("wordprocessingml.document"));

    let html = render(&flow(), Target::Html).unwrap();
    let page = String::from_utf8(html.bytes.clone()).unwrap();
    assert!(page.starts_with("<!DOCTYPE html>") || page.starts_with("<!doctype html>"));
    assert!(page.contains("Facade sample"));
    assert_eq!(
        (html.media_type, html.extension),
        ("text/html; charset=utf-8", "html")
    );

    let xlsx = render(&workbook(), Target::Xlsx).unwrap();
    assert!(zip_has(&xlsx.bytes, "xl/workbook.xml"));
    assert_eq!(xlsx.extension, "xlsx");
    assert!(xlsx.media_type.ends_with("spreadsheetml.sheet"));

    let csv = render(&workbook(), Target::Csv).unwrap();
    let rows = String::from_utf8(csv.bytes.clone()).unwrap();
    assert!(rows.starts_with("Item,Amount\r\n"));
    // The default CSV options neutralise a formula-looking text cell.
    assert!(rows.contains("'=cmd"));
    assert_eq!(
        (csv.media_type, csv.extension),
        ("text/csv; charset=utf-8", "csv")
    );
    for a in [&pdf, &docx, &html, &xlsx, &csv] {
        assert!(!a.bytes.is_empty());
    }
}

// REQ: FOLIO-REQ-164
#[test]
fn a_body_the_target_cannot_write_is_a_typed_error_before_rendering() {
    for t in [Target::Pdf, Target::Docx, Target::Html] {
        assert_eq!(
            render(&workbook(), t).unwrap_err(),
            Error::WrongBody {
                target: t,
                expected: BodyKind::Flow,
                found: BodyKind::Workbook
            }
        );
    }
    for t in [Target::Xlsx, Target::Csv] {
        assert_eq!(
            render(&flow(), t).unwrap_err(),
            Error::WrongBody {
                target: t,
                expected: BodyKind::Workbook,
                found: BodyKind::Flow
            }
        );
    }
    let msg = render(&flow(), Target::Csv).unwrap_err().to_string();
    assert!(msg.contains("Workbook") && msg.contains("Flow"), "{msg}");
}

// REQ: FOLIO-REQ-164
#[test]
fn a_backend_refusal_arrives_unchanged_in_a_typed_variant() {
    let mut opts = Options {
        csv_sheet: 3,
        ..Options::default()
    };
    let err = render_with(&workbook(), Target::Csv, &opts).unwrap_err();
    assert_eq!(
        err,
        Error::Backend {
            target: Target::Csv,
            source: FolioError::Invalid("sheet index out of range")
        }
    );
    let mut bad = flow();
    bad.meta.date = "not a date".into();
    let err = render(&bad, Target::Docx).unwrap_err();
    assert!(matches!(
        err,
        Error::Backend {
            target: Target::Docx,
            ..
        }
    ));
    opts.limits = Limits::default().with_max_file_bytes(8);
    let err = render_with(&flow(), Target::Html, &opts).unwrap_err();
    assert!(matches!(
        err,
        Error::Backend {
            target: Target::Html,
            source: FolioError::Limit(_)
        }
    ));
}

// REQ: FOLIO-REQ-165
#[test]
fn two_renders_of_the_same_document_are_byte_identical() {
    for t in all_targets() {
        let doc = doc_for(t);
        let a = render(&doc, t).unwrap();
        let b = render(&doc, t).unwrap();
        assert_eq!(a, b, "{t:?}");
        let opts = Options {
            level: Level::Store,
            fonts: FontChoice::Std14,
            ..Options::default()
        };
        assert_eq!(
            render_with(&doc, t, &opts).unwrap(),
            render_with(&doc, t, &opts).unwrap(),
            "{t:?} with options"
        );
    }
}

/// A flow document that exercises what the themes draw differently (a highlight, subtotal and
/// total rules, a shaded header) and what some targets degrade (a table of contents field and a
/// page break: DOCX and HTML note the first, HTML the second).
fn rich_flow() -> Document {
    let mut doc = flow();
    let Body::Flow(sections) = &mut doc.body else {
        unreachable!()
    };
    let blocks = &mut sections[0].blocks;
    blocks.insert(1, Block::Field(FieldKind::Toc));
    blocks.insert(
        3,
        Block::Para(Para {
            role: String::new(),
            inlines: vec![
                Inline::Text("A ".into()),
                Inline::Highlight("marked".into()),
                Inline::Text(" word.".into()),
            ],
            pagination: Pagination::default(),
            align: None,
        }),
    );
    blocks.push(Block::Break(BreakKind::Page));
    let Some(Block::Table(t)) = blocks.iter_mut().find(|b| matches!(b, Block::Table(_))) else {
        unreachable!()
    };
    t.rows[0].role = RowRole::Banner;
    let mut sub = row(vec![
        cell(CellValue::Text("Subtotal".into())),
        cell(CellValue::Number("12.50".into())),
    ]);
    sub.role = RowRole::Subtotal;
    let mut total = sub.clone();
    total.role = RowRole::Total;
    t.rows.push(sub);
    t.rows.push(total);
    doc
}

/// Two sheets with different content, a styled role, an indent, a row role and a date, so the
/// workbook targets degrade (row roles, indent) and a style map and a sheet choice show in bytes.
fn rich_workbook() -> Document {
    let mut doc = workbook();
    let Body::Workbook(sheets) = &mut doc.body else {
        unreachable!()
    };
    sheets[0].rows[0].cells[0].role = "head".into();
    sheets[0].rows[1].role = RowRole::Total;
    sheets[0].rows[1].cells[0].indent = 1;
    let second = Sheet {
        name: "Second".into(),
        columns: 2,
        rows: vec![row(vec![
            cell(CellValue::Text("Other".into())),
            cell(CellValue::Number("99".into())),
        ])],
        ..Sheet::default()
    };
    sheets.push(second);
    doc
}

fn rich_for(t: Target) -> Document {
    match t {
        Target::Pdf | Target::Docx | Target::Html => rich_flow(),
        Target::Xlsx | Target::Csv => rich_workbook(),
    }
}

fn head_styles() -> StyleMap {
    let mut m = StyleMap::new();
    m.insert(
        "head",
        tool_folio::CellStyle {
            bold: true,
            fill: Some(tool_folio::Ink::Gray(200)),
            ..tool_folio::CellStyle::default()
        },
    );
    m
}

/// A theme that differs from the standard one in what PDF and DOCX both write: the body size and
/// family (plus the formal theme's rules and fills).
fn alt_theme() -> Theme {
    let mut t = Theme::formal();
    t.body_size = Emu::from_points(13).unwrap();
    t.body_family = tool_folio_layout::Family::Serif;
    t
}

fn pdf_options() -> tool_folio::PdfOptions {
    tool_folio::PdfOptions {
        tagged: false,
        creator: Some("facade test".into()),
        subject: Some("subject".into()),
        compress_content: true,
        ..tool_folio::PdfOptions::default()
    }
}

/// Bytes and notes from the backend entry points, called the way the facade documents.
fn direct(doc: &Document, t: Target, opts: &Options) -> (Vec<u8>, Vec<&'static str>) {
    let notes = match doc.body {
        Body::Flow(_) => tool_folio_layout::check_target_themed(doc, &opts.theme, t).unwrap(),
        Body::Workbook(_) => tool_folio_ir::check_target(doc, t).unwrap(),
    };
    let bytes = match t {
        Target::Pdf => {
            let fonts = match opts.fonts {
                FontChoice::Tinos => tool_folio::Fonts::tinos(&opts.limits).unwrap(),
                FontChoice::Std14 => tool_folio::Fonts::std14(),
                FontChoice::Std14WithTinos => {
                    tool_folio::Fonts::std14_with_tinos(&opts.limits).unwrap()
                }
                _ => unreachable!(),
            };
            let mut o = opts.pdf.clone();
            o.limits = opts.limits;
            tool_folio_pdf::render_pdf(doc, &fonts, &opts.theme, &o).unwrap()
        }
        Target::Docx => tool_folio_docx::render_docx_opts(
            doc,
            &opts.theme,
            &opts.limits,
            opts.level,
            &opts.docx,
        )
        .unwrap(),
        Target::Html => {
            let o = tool_folio_html::RenderOptions {
                limits: opts.limits,
            };
            let (text, html_notes) =
                tool_folio_html::render_html_with_notes(doc, &opts.theme, &o).unwrap();
            assert_eq!(html_notes, notes, "html notes");
            text.into_bytes()
        }
        Target::Xlsx => {
            tool_folio_xlsx::render_xlsx_with(doc, &opts.styles, &opts.limits, opts.level).unwrap()
        }
        Target::Csv => {
            tool_folio_csv::render_csv(doc, opts.csv_sheet, opts.csv, &opts.limits).unwrap()
        }
    };
    (bytes, notes)
}

fn assert_matches_backend(doc: &Document, t: Target, opts: &Options, what: &str) -> Artifact {
    let got = render_with(doc, t, opts).unwrap();
    let (bytes, notes) = direct(doc, t, opts);
    assert_eq!(got.bytes, bytes, "{t:?} {what}: bytes");
    assert_eq!(got.notes, notes, "{t:?} {what}: notes");
    assert_eq!(got.target, t);
    got
}

// REQ: FOLIO-REQ-166
#[test]
fn the_facade_writes_exactly_the_bytes_of_the_backend_entry_point() {
    for t in all_targets() {
        let doc = doc_for(t);
        let got: Artifact = render(&doc, t).unwrap();
        assert_eq!(got.bytes, direct(&doc, t, &Options::default()).0, "{t:?}");
        assert_eq!(got.target, t);
    }
    // Non-default limits (large enough to succeed), every font choice, PDF switches, styles,
    // CSV sheet, theme, level and CSV dialect, each on a document where it is visible.
    let limits = Limits::default()
        .with_max_file_bytes(1 << 24)
        .with_max_cells(500_000);
    for fonts in [
        FontChoice::Tinos,
        FontChoice::Std14,
        FontChoice::Std14WithTinos,
    ] {
        let opts = Options {
            fonts,
            limits,
            pdf: pdf_options(),
            ..Options::default()
        };
        assert_matches_backend(&rich_flow(), Target::Pdf, &opts, &format!("{fonts:?}"));
    }
    let opts = Options {
        theme: alt_theme(),
        level: Level::Store,
        limits,
        pdf: pdf_options(),
        styles: head_styles(),
        csv: tool_folio::CsvOptions {
            bom: true,
            ..tool_folio::CsvOptions::default()
        },
        csv_sheet: 1,
        ..Options::default()
    };
    for t in all_targets() {
        assert_matches_backend(&rich_for(t), t, &opts, "non-default options");
    }

    // Each option changes the bytes, so the comparison above is not vacuous.
    let bytes = |doc: &Document, t, o: &Options| render_with(doc, t, o).unwrap().bytes;
    let differs = |a: Vec<u8>, b: Vec<u8>, what: &str| assert!(a != b, "{what}");
    let flow_bytes = |t, o: Options| bytes(&rich_flow(), t, &o);
    let themed = || Options {
        theme: alt_theme(),
        ..Options::default()
    };
    for t in [Target::Pdf, Target::Docx] {
        differs(
            flow_bytes(t, Options::default()),
            flow_bytes(t, themed()),
            &format!("{t:?} theme"),
        );
    }
    let pdf_with = |fonts, pdf| {
        flow_bytes(
            Target::Pdf,
            Options {
                fonts,
                pdf,
                ..Options::default()
            },
        )
    };
    let plain = tool_folio::PdfOptions::default;
    let tinos = pdf_with(FontChoice::Tinos, plain());
    differs(tinos.clone(), pdf_with(FontChoice::Std14, plain()), "std14");
    differs(
        tinos.clone(),
        pdf_with(FontChoice::Tinos, pdf_options()),
        "pdf options",
    );
    differs(
        tinos,
        flow_bytes(Target::Docx, Options::default()),
        "target",
    );
    // A serif body is where Std14WithTinos differs from Std14.
    let serif = |fonts| Options { fonts, ..themed() };
    differs(
        flow_bytes(Target::Pdf, serif(FontChoice::Std14)),
        flow_bytes(Target::Pdf, serif(FontChoice::Std14WithTinos)),
        "std14 with tinos",
    );
    let xlsx = |o: Options| bytes(&rich_workbook(), Target::Xlsx, &o);
    differs(
        xlsx(Options {
            styles: head_styles(),
            ..Options::default()
        }),
        xlsx(Options::default()),
        "styles",
    );
    let csv = |o: Options| bytes(&rich_workbook(), Target::Csv, &o);
    differs(
        csv(Options {
            csv_sheet: 1,
            ..Options::default()
        }),
        csv(Options::default()),
        "csv sheet",
    );
    let bom = render_with(&workbook(), Target::Csv, &opts).unwrap_err();
    // csv_sheet 1 does not exist in the one-sheet workbook: the backend's refusal, unchanged.
    assert!(matches!(
        bom,
        Error::Backend {
            target: Target::Csv,
            ..
        }
    ));
    let bom = render_with(&rich_workbook(), Target::Csv, &opts).unwrap();
    assert!(bom.bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
    assert!(String::from_utf8_lossy(&bom.bytes).contains("Other"));
}

// REQ: FOLIO-REQ-166
#[test]
fn loss_notes_are_the_capability_matrix_notes_for_every_target() {
    // PDF never degrades a flow document (the matrix has no degraded flow feature for it), so its
    // notes are empty by construction; CSV and XLSX degrade row roles and indent. Equality with
    // the backend's own notes is asserted for all five, and the non-empty ones are named.
    for t in all_targets() {
        let got = assert_matches_backend(&rich_for(t), t, &Options::default(), "notes");
        match t {
            Target::Pdf => assert!(got.notes.is_empty(), "{:?}", got.notes),
            Target::Docx => assert_eq!(got.notes, ["field updated on open"]),
            Target::Html => assert!(got.notes.len() >= 2, "{:?}", got.notes),
            Target::Xlsx | Target::Csv => assert!(!got.notes.is_empty(), "{t:?}"),
        }
    }
    // A theme feature adds its note too: a serif body degrades in HTML.
    let mut theme = Theme::standard();
    theme.body_family = tool_folio_layout::Family::Serif;
    let opts = Options {
        theme,
        ..Options::default()
    };
    let got = assert_matches_backend(&rich_flow(), Target::Html, &opts, "serif");
    assert!(got.notes.iter().any(|n| n.contains("generic family")));
}

fn tiny() -> Limits {
    Limits::default().with_max_file_bytes(8)
}

// REQ: FOLIO-REQ-164
// REQ: FOLIO-REQ-166
#[test]
fn a_limit_reaches_every_backend() {
    let opts = Options {
        limits: tiny(),
        ..Options::default()
    };
    let std14 = Options {
        fonts: FontChoice::Std14,
        ..opts.clone()
    };
    let check = |doc: Document, t: Target, o: &Options| {
        let err = render_with(&doc, t, o).unwrap_err();
        assert!(
            matches!(err, Error::Backend { target, source: FolioError::Limit(_) } if target == t),
            "{t:?}: {err:?}"
        );
    };
    check(flow(), Target::Pdf, &std14);
    check(flow(), Target::Docx, &opts);
    check(flow(), Target::Html, &opts);
    check(workbook(), Target::Xlsx, &opts);
    check(workbook(), Target::Csv, &opts);
}

// REQ: FOLIO-REQ-166
#[test]
fn options_limits_replace_the_limits_inside_the_pdf_options() {
    // Only pdf.limits is tiny: Options.limits (default) wins, so the render succeeds.
    for fonts in [FontChoice::Tinos, FontChoice::Std14] {
        let pdf = tool_folio::PdfOptions {
            limits: tiny(),
            ..tool_folio::PdfOptions::default()
        };
        let opts = Options {
            fonts,
            pdf,
            ..Options::default()
        };
        assert!(
            render_with(&flow(), Target::Pdf, &opts).is_ok(),
            "{fonts:?}"
        );
    }
    // Options.limits tiny: the font loader refuses Tinos, the writer refuses Std14.
    let tinos = Options {
        limits: tiny(),
        ..Options::default()
    };
    assert!(matches!(
        render_with(&flow(), Target::Pdf, &tinos).unwrap_err(),
        Error::Fonts(FolioError::Limit(_))
    ));
    let std14 = Options {
        limits: tiny(),
        fonts: FontChoice::Std14,
        ..Options::default()
    };
    assert!(matches!(
        render_with(&flow(), Target::Pdf, &std14).unwrap_err(),
        Error::Backend {
            target: Target::Pdf,
            source: FolioError::Limit(_)
        }
    ));
}

// REQ: FOLIO-REQ-164
#[test]
fn a_font_loading_failure_is_error_fonts_with_text_and_source() {
    use std::error::Error as _;
    let opts = Options {
        limits: tiny(),
        ..Options::default()
    };
    let err = render_with(&flow(), Target::Pdf, &opts).unwrap_err();
    let Error::Fonts(inner) = err else {
        panic!("{err:?}")
    };
    let shown = err.to_string();
    assert!(shown.starts_with("fonts: "), "{shown}");
    assert!(shown.contains(&inner.to_string()));
    assert_eq!(err.source().unwrap().to_string(), inner.to_string());
    // The other variants: Backend carries its source, WrongBody has none.
    let wrong = render(&workbook(), Target::Pdf).unwrap_err();
    assert!(wrong.source().is_none() && !wrong.to_string().is_empty());
    let backend = render_with(&flow(), Target::Html, &opts).unwrap_err();
    assert!(backend.source().is_some() && !backend.to_string().is_empty());
}

/// A two-part binder: a contents page that refers to the anchor on tab 1's second page, then a
/// tab of two pages that restarts its numbering, carries a part total in its footer and an edge
/// band on its side margin.
fn binder() -> Document {
    let para = |inlines: Vec<Inline>| {
        Block::Para(Para {
            role: String::new(),
            inlines,
            pagination: Pagination::default(),
            align: None,
        })
    };
    let page = || PageSetup {
        width: pts(612),
        height: pts(792),
        margin: pts(72),
    };
    let contents = Section::new(
        page(),
        vec![para(vec![
            Inline::Text("Tab 1 closing, page ".into()),
            Inline::PageRef("tab1_close".into()),
        ])],
    );
    let mut tab = Section::new(
        page(),
        vec![
            para(text("Tab 1 opening")),
            Block::Break(BreakKind::Page),
            para(vec![
                Inline::Text("Tab 1 closing".into()),
                Inline::Anchor("tab1_close".into()),
            ]),
        ],
    );
    tab.restart_page_numbers = true;
    tab.footer = vec![para(vec![
        Inline::Text("Page ".into()),
        Inline::FieldRef(FieldKind::Page),
        Inline::Text(" of ".into()),
        Inline::FieldRef(FieldKind::PartPages),
    ])];
    tab.edge_band = Some(EdgeBand {
        side: EdgeSide::Right,
        width: pts(24),
        top: pts(100),
        height: pts(60),
        ink: tool_folio::Ink::Rgb(204, 51, 51),
    });
    Document {
        meta: meta(),
        body: Body::Flow(vec![contents, tab]),
    }
}

// REQ: FOLIO-REQ-166
#[test]
fn part_totals_page_references_and_edge_bands_render_through_every_flow_target() {
    let doc = binder();
    let opts = Options {
        fonts: FontChoice::Std14,
        pdf: tool_folio::PdfOptions {
            tagged: false,
            ..tool_folio::PdfOptions::default()
        },
        ..Options::default()
    };
    // PDF: the same bytes as the backend, the band painted, the part total and the reference
    // resolved (the contents page shows page 2 of the tab, the tab's own footers read n of 2).
    let pdf = assert_matches_backend(&doc, Target::Pdf, &opts, "binder");
    let text = String::from_utf8_lossy(&pdf.bytes);
    // The band is the first thing on the tab's pages: a saved state, the fill colour, the
    // rectangle at the right edge (612 - 24 = 588 across, 792 - 100 - 60 = 632 up, 24 by 60
    // points) and its fill, then the restored state.
    assert!(
        text.contains("q\n0.8 0.2 0.2 rg\n588 632 24 60 re\nf\nQ\n"),
        "band"
    );
    // Only the two tab pages carry it, not the contents page.
    assert_eq!(text.matches("588 632 24 60 re").count(), 2, "band pages");
    assert!(text.contains("(2)"), "page reference shows the label 2");
    // DOCX: both fields, and the loss of the band is a note, not an error.
    let docx = assert_matches_backend(&doc, Target::Docx, &opts, "binder");
    let z = tool_folio_codec::ZipArchive::parse(&docx.bytes, &Limits::default()).unwrap();
    let xml: String = z
        .entries()
        .iter()
        .filter(|e| e.name().starts_with("word/"))
        .map(|e| String::from_utf8_lossy(&z.read(e).unwrap()).into_owned())
        .collect();
    assert!(xml.contains("SECTIONPAGES") && xml.contains("PAGEREF tab1_close"));
    assert!(!docx.notes.is_empty());
    // HTML renders and says what it leaves out.
    let html = assert_matches_backend(&doc, Target::Html, &opts, "binder");
    assert!(!html.notes.is_empty());
    // A workbook target still refuses a flow body before anything is rendered.
    assert!(matches!(
        render(&doc, Target::Xlsx),
        Err(Error::WrongBody { .. })
    ));
}

// REQ: FOLIO-REQ-166
#[test]
fn parts_rendered_through_the_facade_merge_and_the_merge_can_be_merged_again() {
    let opts = Options {
        pdf: tool_folio::PdfOptions {
            tagged: false,
            ..tool_folio::PdfOptions::default()
        },
        ..Options::default()
    };
    let one = render_with(&binder(), Target::Pdf, &opts).unwrap();
    let two = render_with(&flow(), Target::Pdf, &opts).unwrap();
    let parts = [
        tool_folio::MergePart {
            title: "Binder",
            bytes: &one.bytes,
        },
        tool_folio::MergePart {
            title: "Flow",
            bytes: &two.bytes,
        },
    ];
    let mo = tool_folio::MergeOptions {
        info: tool_folio::PdfInfo {
            title: Some("Merged".into()),
            ..tool_folio::PdfInfo::default()
        },
        ..tool_folio::MergeOptions::default()
    };
    let merged = tool_folio::merge_pdfs(&parts, &mo).unwrap();
    assert!(merged.starts_with(b"%PDF-"));
    assert_eq!(merged, tool_folio::merge_pdfs(&parts, &mo).unwrap());
    // The merged file is itself a part; a merge of one part is accepted.
    let again = tool_folio::merge_pdfs(
        &[tool_folio::MergePart {
            title: "Again",
            bytes: &merged,
        }],
        &mo,
    )
    .unwrap();
    assert!(again.starts_with(b"%PDF-"));
    // A file this crate did not write is refused with the backend's own error.
    let bad = tool_folio::merge_pdfs(
        &[tool_folio::MergePart {
            title: "x",
            bytes: b"%PDF-1.4\n",
        }],
        &mo,
    );
    assert!(matches!(bad, Err(FolioError::Unsupported(_))), "{bad:?}");
}

// REQ: FOLIO-REQ-192
#[test]
fn recalc_on_load_reaches_the_xlsx_through_the_options() {
    let plain = render(&workbook(), Target::Xlsx).unwrap();
    let opts = Options {
        xlsx: tool_folio::XlsxOptions::default().with_recalc_on_load(true),
        ..Options::default()
    };
    let on = render_with(&workbook(), Target::Xlsx, &opts).unwrap();
    assert_ne!(plain.bytes, on.bytes);
    assert_eq!(
        on.bytes,
        tool_folio_xlsx::render_xlsx_opts(
            &workbook(),
            &opts.styles,
            &opts.limits,
            opts.level,
            &opts.xlsx
        )
        .unwrap()
    );
}

// REQ: FOLIO-REQ-199
#[test]
fn a_dense_table_size_is_set_through_a_theme_role_the_facade_can_name() {
    // `RoleStyle` is re-exported by the facade, so a consumer can give a cell role a smaller size
    // without naming the layout crate; the cells that carry the role are set smaller.
    let mut doc = flow();
    if let Body::Flow(sections) = &mut doc.body {
        for s in sections {
            for b in &mut s.blocks {
                if let Block::Table(t) = b {
                    for r in &mut t.rows {
                        for c in &mut r.cells {
                            c.role = "dense".into();
                        }
                    }
                }
            }
        }
    }
    let mut theme = Theme::standard();
    theme.roles.insert(
        "dense".into(),
        tool_folio::RoleStyle {
            size: Some(pts(7)),
            ..tool_folio::RoleStyle::default()
        },
    );
    let opts = Options {
        theme,
        ..Options::default()
    };
    let plain = render(&doc, Target::Pdf).unwrap();
    let dense = render_with(&doc, Target::Pdf, &opts).unwrap();
    assert_ne!(plain.bytes, dense.bytes);
    assert!(dense.bytes.starts_with(b"%PDF-"));
}

// REQ: FOLIO-REQ-210
#[test]
fn render_binder_writes_the_backend_bytes_and_takes_fonts_theme_and_limits_from_the_options() {
    use tool_folio::{Binder, BinderOptions, BinderSection, PdfInfo};
    let info = PdfInfo {
        title: Some("Facade binder".into()),
        creation_date: Some("2026-02-03".into()),
        lang: Some("en".into()),
        ..PdfInfo::default()
    };
    let make = |opts: &Options| {
        let a = render_with(&flow(), Target::Pdf, opts).unwrap();
        let b = render_with(&binder(), Target::Pdf, opts).unwrap();
        (a.bytes, b.bytes)
    };
    for fonts in [FontChoice::Tinos, FontChoice::Std14] {
        let opts = Options {
            fonts,
            ..Options::default()
        };
        let (a, b) = make(&opts);
        let secs = [
            BinderSection::new("Flow", &a).with_subtitle("A table"),
            BinderSection::new("Binder", &b).with_label("with page references"),
        ];
        let binder = Binder::new("Facade package", &secs)
            .with_options(BinderOptions::default().with_info(info.clone()));
        let art = tool_folio::render_binder(&binder, &opts).unwrap();
        assert_eq!(
            (art.target, art.extension, art.media_type),
            (Target::Pdf, "pdf", "application/pdf")
        );
        assert!(art.notes.is_empty() && art.bytes.starts_with(b"%PDF-"));
        let faces = match fonts {
            FontChoice::Std14 => tool_folio::Fonts::std14(),
            _ => tool_folio::Fonts::tinos(&Limits::default()).unwrap(),
        };
        let direct = tool_folio_pdf::assemble_binder(&binder, &faces, &Theme::standard()).unwrap();
        assert_eq!(art.bytes, direct, "{fonts:?}");
        assert_eq!(
            art.bytes,
            tool_folio::render_binder(&binder, &opts).unwrap().bytes
        );
    }
    // The options' limits replace the binder's own and arrive as the backend's typed error.
    let (a, b) = make(&Options::default());
    let secs = [
        BinderSection::new("Flow", &a),
        BinderSection::new("Binder", &b),
    ];
    let binder = Binder::new("Facade package", &secs);
    let tight = Options {
        limits: Limits::default().with_max_zip_entries(2),
        ..Options::default()
    };
    assert!(matches!(
        tool_folio::render_binder(&binder, &tight),
        Err(Error::Backend {
            target: Target::Pdf,
            source: FolioError::Limit("section count")
        })
    ));
    // A file tool-folio did not write is refused with the backend's own error.
    let bad = [BinderSection::new("x", b"%PDF-1.4\n")];
    let refused = tool_folio::render_binder(&Binder::new("T", &bad), &Options::default());
    assert!(matches!(
        refused,
        Err(Error::Backend {
            source: FolioError::Unsupported(_),
            ..
        })
    ));
}

// REQ: FOLIO-REQ-229
#[test]
fn the_facade_names_the_binder_options_and_render_binder_writes_the_backend_bytes_with_them() {
    use tool_folio::{
        ActiveRow, Binder, BinderOptions, BinderSection, IndexPlacement, IndexStyle, IndexTarget,
        OutlineTarget, PdfInfo, SlipEntry, SlipKind, SlipStyle, SlipTarget,
    };
    let info = PdfInfo {
        title: Some("Facade binder".into()),
        creation_date: Some("2026-02-03".into()),
        lang: Some("en".into()),
        ..PdfInfo::default()
    };
    let opts = Options {
        fonts: FontChoice::Std14,
        ..Options::default()
    };
    let cover = render_with(&flow(), Target::Pdf, &opts).unwrap().bytes;
    let tab = render_with(&binder(), Target::Pdf, &opts).unwrap().bytes;
    let secs = [
        BinderSection::front_matter("Cover", &cover).with_outline_entry(true),
        BinderSection::new("Tab one", &tab)
            .with_subtitle("A table")
            .with_index(IndexPlacement::Left),
        BinderSection::new("Tab two", &tab).with_index(IndexPlacement::Off),
    ];
    let rows = [
        SlipEntry::group("Tabs").with_rule(),
        SlipEntry::section(1).with_label("1").with_page("3"),
        SlipEntry::section(2).with_indent().with_note("later"),
        SlipEntry::line("Cover").with_target(SlipTarget::Page {
            section: 0,
            page: 0,
        }),
    ];
    assert!(matches!(rows[0].kind, SlipKind::Group { rule: true, .. }));
    let style = SlipStyle::default()
        .with_sub_line("Synthetic entity")
        .with_rule(true)
        .with_footer("A slip sheet.")
        .with_active(ActiveRow::default().with_box(true));
    let o = BinderOptions::default()
        .with_info(info)
        .with_slip_style(style)
        .with_index_style(IndexStyle::default().with_size(pts(54), pts(14)))
        .with_index_target(IndexTarget::FirstSlipSheet)
        .with_outline_target(OutlineTarget::RowPage);
    let b = Binder::new("Facade package", &secs)
        .with_slip_list(&rows)
        .with_options(o);
    let art = tool_folio::render_binder(&b, &opts).unwrap();
    let direct =
        tool_folio_pdf::assemble_binder(&b, &tool_folio::Fonts::std14(), &Theme::standard())
            .unwrap();
    assert_eq!(art.bytes, direct);
    assert!(art.notes.is_empty() && art.extension == "pdf");
    // The default options through the facade write the bytes of `assemble_binder` with the
    // default options, twice the same; that those are the bytes the binder wrote before the
    // options existed is pinned by SHA-256 in the pdf crate's tests, not here.
    let plain = [BinderSection::new("Tab one", &tab)];
    let before = tool_folio::render_binder(&Binder::new("Plain", &plain), &opts).unwrap();
    let again = tool_folio::render_binder(&Binder::new("Plain", &plain), &opts).unwrap();
    assert_eq!(before.bytes, again.bytes);
    let direct = tool_folio_pdf::assemble_binder(
        &Binder::new("Plain", &plain),
        &tool_folio::Fonts::std14(),
        &Theme::standard(),
    )
    .unwrap();
    assert_eq!(before.bytes, direct);
}

// REQ: FOLIO-REQ-251
// REQ: FOLIO-REQ-257
#[test]
fn docx_options_reach_the_writer_and_the_default_is_unchanged() {
    use tool_folio::{CompatMode, DocxOptions};
    let doc = rich_for(Target::Docx);
    // The default options are the bytes of the themed writer, as before this field existed.
    let plain = render_with(&doc, Target::Docx, &Options::default()).unwrap();
    let themed = tool_folio_docx::render_docx_themed(
        &doc,
        &Theme::standard(),
        &Limits::default(),
        Level::Default,
    )
    .unwrap();
    assert_eq!(plain.bytes, themed);
    let docx = DocxOptions::new()
        .with_lang(true)
        .with_compat_mode(Some(CompatMode::Word2013))
        .with_ts_only_styles(true)
        .with_direct_formatting(true);
    let opts = Options {
        docx,
        ..Options::default()
    };
    let got = assert_matches_backend(&doc, Target::Docx, &opts, "docx options");
    assert_ne!(got.bytes, plain.bytes);
    assert_eq!(
        got.bytes,
        render_with(&doc, Target::Docx, &opts).unwrap().bytes
    );
    assert!(zip_has(&got.bytes, "word/settings.xml"));
    // A refusal of the options arrives as the backend's typed error.
    let mut bad = doc.clone();
    bad.meta.lang = "en-x-private".into();
    assert!(matches!(
        render_with(&bad, Target::Docx, &opts),
        Err(Error::Backend {
            target: Target::Docx,
            source: FolioError::Invalid(_)
        })
    ));
}

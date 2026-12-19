// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The synthetic corpus behind the `determinism` and `golden` gates: a fixed set of documents
//! that between them reach every target, built and rendered here and nowhere else. All content
//! is invented. Adding or changing a document changes the pinned tables (see
//! `assurance/README.md`: re-baselining needs operator approval).

use crate::util::Res;
use tool_folio::{
    merge_pdfs, render_with, Align, Block, Body, BreakKind, Cell, CellStyle, CellValue, ColWidth,
    ColumnSpec, CsvOptions, Document, EdgeBand, EdgeSide, Emu, FieldKind, FontChoice, Heading,
    Image, Inline, Level, List, Margins, MergeOptions, MergePart, Meta, Options, PageSetup,
    Pagination, Para, PdfA, PdfInfo, PrintSetup, Row, RowRole, RuleWeight, Section, Sheet, Slots,
    StyleMap, Table, Target, Theme,
};
use tool_folio_core::{Ink, EMU_PER_POINT};
use tool_folio_ir::{
    FitToPages, Formula, ImageFormat, Orientation, PageMargins, Paper, Range, RowSpan,
};
use tool_folio_layout::{ParaStyle, RoleStyle};

/// A small grey-scale PNG with a transparency key, from the pdf crate's test data.
const PNG: &[u8] = include_bytes!("../../crates/pdf/tests/data/gray16-trns.png");

/// A 32 by 16 baseline RGB JPEG, from the pdf crate's test data.
const JPEG: &[u8] = include_bytes!("../../crates/pdf/tests/data/rgb-baseline.jpg");

/// One corpus document with the targets it is rendered to.
pub(crate) struct Entry {
    /// Stable identifier, used in the pinned tables.
    pub(crate) id: &'static str,
    /// The document.
    pub(crate) doc: Document,
    /// Theme for flow documents (`None` is the standard theme).
    pub(crate) theme: Option<Theme>,
    /// Facade options (the theme above replaces `options.theme` when set).
    pub(crate) options: Options,
    /// Whether the golden gate dumps this document (a document shared by several entries is
    /// dumped once).
    pub(crate) golden: bool,
    /// Targets rendered for this document.
    pub(crate) targets: Vec<Target>,
}

/// One rendered output of the corpus.
#[derive(Debug)]
pub(crate) struct Sample {
    /// Document identifier.
    pub(crate) id: String,
    /// Target label (`pdf`, `docx`, `html`, `xlsx`, `csv`, `pdf-merge`).
    pub(crate) target: &'static str,
    /// The bytes written.
    pub(crate) bytes: Vec<u8>,
}

/// Table label of a target.
pub(crate) fn label(t: Target) -> &'static str {
    match t {
        Target::Pdf => "pdf",
        Target::Docx => "docx",
        Target::Html => "html",
        Target::Xlsx => "xlsx",
        Target::Csv => "csv",
    }
}

fn pts(n: i64) -> Emu {
    Emu::from_raw(n.saturating_mul(EMU_PER_POINT))
}

fn txt(s: &str) -> Vec<Inline> {
    vec![Inline::Text(s.into())]
}

fn para(role: &str, inlines: Vec<Inline>) -> Block {
    Block::Para(Para {
        role: role.into(),
        inlines,
        pagination: Pagination::default(),
        align: None,
    })
}

fn heading(level: u8, s: &str) -> Block {
    Block::Heading(Heading {
        level,
        inlines: txt(s),
        pagination: Pagination::default(),
    })
}

fn cell(value: CellValue) -> Cell {
    Cell {
        value,
        span: 1,
        role: String::new(),
        align: None,
        indent: 0,
    }
}

fn text_cell(s: &str) -> Cell {
    cell(CellValue::Text(s.into()))
}

fn num_cell(s: &str) -> Cell {
    cell(CellValue::Number(s.into()))
}

fn row(role: RowRole, cells: Vec<Cell>) -> Row {
    Row {
        cells,
        can_split: true,
        role,
    }
}

fn meta(title: &str) -> Meta {
    Meta {
        title: title.into(),
        author: "Synthetic".into(),
        date: "2026-01-01".into(),
        lang: "en".into(),
    }
}

fn page(w: i64, h: i64, margin: i64) -> PageSetup {
    PageSetup {
        width: pts(w),
        height: pts(h),
        margin: pts(margin),
    }
}

/// A table of five roles, spans, a date and column specs.
fn statement_table() -> Table {
    let spec = |width, align| ColumnSpec { width, align };
    let mut span = text_cell("A spanning caption");
    span.span = 2;
    Table {
        columns: 3,
        column_specs: vec![
            spec(ColWidth::Percent(5000), None),
            spec(ColWidth::Percent(2000), Some(Align::Center)),
            spec(ColWidth::Auto, Some(Align::Right)),
        ],
        repeat_header_rows: 1,
        rows: vec![
            row(
                RowRole::Banner,
                vec![text_cell("Item"), text_cell("Due"), text_cell("Amount")],
            ),
            row(
                RowRole::Opening,
                vec![
                    text_cell("Opening"),
                    cell(CellValue::Empty),
                    num_cell("100.00"),
                ],
            ),
            row(
                RowRole::Body,
                vec![
                    text_cell("Widgets"),
                    cell(CellValue::Date("2026-01-31".into())),
                    num_cell("1234.50"),
                ],
            ),
            row(RowRole::Body, vec![span, num_cell("-36.00")]),
            row(
                RowRole::Subtotal,
                vec![
                    text_cell("Subtotal"),
                    cell(CellValue::Empty),
                    num_cell("1298.50"),
                ],
            ),
            row(
                RowRole::Total,
                vec![
                    text_cell("Total"),
                    cell(CellValue::Empty),
                    num_cell("1298.50"),
                ],
            ),
        ],
        rules_from_col: Some(1),
    }
}

fn statement_blocks() -> Vec<Block> {
    let image = Image {
        alt_text: "A synthetic mark".into(),
        decorative: false,
        format: ImageFormat::Png,
        data: PNG.to_vec(),
        width: Some(pts(48)),
        height: Some(pts(48)),
    };
    let rich = vec![
        Inline::Text("Plain, ".into()),
        Inline::Run {
            role: "bold".into(),
            text: "bold".into(),
        },
        Inline::Text(" and ".into()),
        Inline::Highlight("highlighted".into()),
        Inline::Link {
            target: "https://example.org/a".into(),
            text: " a link".into(),
        },
        Inline::Anchor("here".into()),
    ];
    vec![
        heading(1, "Statement of position"),
        para("strong", rich),
        Block::List(List {
            numbering: 1,
            ordered: true,
            items: vec![txt("first item"), txt("second item")],
        }),
        Block::List(List {
            numbering: 2,
            ordered: false,
            items: vec![txt("a bullet"), txt("another bullet")],
        }),
        Block::Rule(RuleWeight::Medium),
        Block::Spacer(pts(6)),
        Block::Table(statement_table()),
        Block::Image(image),
        Block::Break(BreakKind::Page),
        heading(2, "Notes"),
        para("", txt("A closing paragraph of invented text, long enough to wrap onto a second line of the page.")),
    ]
}

fn statement() -> Entry {
    let mut s = Section::new(page(300, 400, 36), statement_blocks());
    s.footer = vec![para(
        "",
        vec![
            Inline::Text("p. ".into()),
            Inline::FieldRef(FieldKind::Page),
            Inline::Text(" of ".into()),
            Inline::FieldRef(FieldKind::NumPages),
        ],
    )];
    Entry {
        id: "flow-statement",
        doc: Document {
            meta: meta("Statement"),
            body: Body::Flow(vec![s]),
        },
        theme: None,
        options: Options::default(),
        golden: true,
        targets: vec![Target::Pdf, Target::Docx, Target::Html],
    }
}

fn slots(left: &str, right: Vec<Inline>) -> Block {
    Block::Slots(Slots {
        role: String::new(),
        left: txt(left),
        centre: Vec::new(),
        right,
    })
}

fn binder_section(title: &str, pages: usize, anchor: &str, restart: bool) -> Section {
    let mut blocks = Vec::new();
    for p in 1..=pages {
        if p > 1 {
            blocks.push(Block::Break(BreakKind::Page));
        }
        let mut inl = vec![Inline::Text(format!("{title} sheet {p}"))];
        if p == pages {
            inl.push(Inline::Anchor(anchor.into()));
        }
        blocks.push(para("notice", inl));
    }
    let mut s = Section::new(page(300, 260, 48), blocks);
    s.header = vec![
        slots("Example Co", txt("Synthetic")),
        Block::Rule(RuleWeight::Light),
    ];
    s.footer = vec![
        Block::Rule(RuleWeight::Light),
        slots(
            title,
            vec![
                Inline::Text("Page ".into()),
                Inline::FieldRef(FieldKind::Page),
                Inline::Text(" of ".into()),
                Inline::FieldRef(FieldKind::PartPages),
            ],
        ),
    ];
    s.restart_page_numbers = restart;
    s.different_first_page = restart;
    s.first_header = vec![slots("First page", Vec::new())];
    s.edge_band = Some(EdgeBand {
        side: EdgeSide::Outer,
        width: pts(12),
        top: pts(40),
        height: pts(90),
        ink: Ink::Rgb(0, 90, 160),
    });
    s
}

fn boxed_theme() -> Theme {
    let mut t = Theme::standard();
    t.roles.insert(
        "notice".into(),
        RoleStyle {
            para: ParaStyle {
                boxed: true,
                space_after: Some(pts(8)),
                ..ParaStyle::default()
            },
            ..RoleStyle::default()
        },
    );
    t
}

fn binder() -> Entry {
    let mut contents = Section::new(
        page(300, 260, 48),
        vec![
            para(
                "",
                vec![
                    Inline::Text("Tab 1 closing, page ".into()),
                    Inline::PageRef("t1".into()),
                ],
            ),
            para(
                "",
                vec![
                    Inline::Text("Tab 2 closing, page ".into()),
                    Inline::PageRef("t2".into()),
                ],
            ),
        ],
    );
    contents.footer = vec![slots("Contents", Vec::new())];
    Entry {
        id: "flow-binder",
        doc: Document {
            meta: meta("Binder"),
            body: Body::Flow(vec![
                contents,
                binder_section("Tab 1", 2, "t1", true),
                binder_section("Tab 2", 3, "t2", true),
            ]),
        },
        theme: Some(boxed_theme()),
        options: Options::default(),
        golden: true,
        targets: vec![Target::Pdf, Target::Docx, Target::Html],
    }
}

/// Enough rows to split a table over several pages with a repeated header.
fn long() -> Entry {
    let mut rows = vec![row(
        RowRole::Banner,
        vec![text_cell("Line"), text_cell("Amount")],
    )];
    for i in 0..70_u32 {
        rows.push(row(
            RowRole::Body,
            vec![
                text_cell(&format!("Line item {i}")),
                num_cell(&format!("{i}.25")),
            ],
        ));
    }
    let table = Table {
        columns: 2,
        column_specs: Vec::new(),
        repeat_header_rows: 1,
        rows,
        rules_from_col: None,
    };
    let words = "alpha beta gamma delta epsilon zeta eta theta iota kappa ".repeat(12);
    let blocks = vec![
        heading(1, "A long register"),
        para("", txt(&words)),
        Block::Table(table),
        para("", txt(&words)),
    ];
    Entry {
        id: "flow-long",
        doc: Document {
            meta: meta("Long register"),
            body: Body::Flow(vec![Section::new(page(420, 595, 48), blocks)]),
        },
        theme: None,
        options: Options::default(),
        golden: true,
        targets: vec![Target::Pdf, Target::Docx, Target::Html],
    }
}

fn ledger_sheet() -> Sheet {
    let data = |name: &str, date: &str, amount: &str, flag: bool| {
        row(
            RowRole::Body,
            vec![
                text_cell(name),
                cell(CellValue::Date(date.into())),
                num_cell(amount),
                cell(CellValue::Bool(flag)),
                num_cell(amount),
            ],
        )
    };
    Sheet {
        name: "Ledger".into(),
        columns: 5,
        freeze_rows: 1,
        rows: vec![
            row(
                RowRole::Body,
                ["Item", "Date", "Amount", "Paid", "Copy"]
                    .map(text_cell)
                    .to_vec(),
            ),
            data("Rent, \"fixed\"", "2026-01-31", "1200.50", true),
            data("Utilities", "2026-02-28", "-84.25", false),
            data("Supplies", "2026-03-31", "0.75", true),
            row(
                RowRole::Body,
                vec![
                    text_cell("Total"),
                    cell(CellValue::Empty),
                    num_cell("1117.00"),
                    cell(CellValue::Empty),
                    num_cell("1117.00"),
                ],
            ),
        ],
        col_widths: vec![18, 12, 12, 8, 12],
        formulas: vec![
            Formula {
                row: 4,
                col: 2,
                text: "SUM(C2:C4)".into(),
            },
            Formula {
                row: 4,
                col: 4,
                text: "SUM(E2:E4)".into(),
            },
        ],
        ..Sheet::default()
    }
}

fn notes_sheet() -> Sheet {
    Sheet {
        name: "Notes".into(),
        columns: 2,
        rows: vec![
            row(RowRole::Body, vec![text_cell("=cmd"), num_cell("7")]),
            row(
                RowRole::Body,
                vec![text_cell("a,b;c"), cell(CellValue::Empty)],
            ),
        ],
        ..Sheet::default()
    }
}

fn ledger() -> Entry {
    Entry {
        id: "book-ledger",
        doc: Document {
            meta: meta("Ledger"),
            body: Body::Workbook(vec![ledger_sheet(), notes_sheet()]),
        },
        theme: None,
        options: Options::default(),
        golden: true,
        targets: vec![Target::Xlsx, Target::Csv],
    }
}

/// A table with a header row and a blank cell.
fn varied_table() -> Table {
    Table {
        columns: 2,
        column_specs: Vec::new(),
        repeat_header_rows: 1,
        rows: vec![
            row(
                RowRole::Banner,
                vec![text_cell("Field"), text_cell("Entry")],
            ),
            row(
                RowRole::Body,
                vec![text_cell("Signed"), cell(CellValue::Blank(pts(72)))],
            ),
            row(
                RowRole::Body,
                vec![text_cell("Paid"), cell(CellValue::Bool(true))],
            ),
        ],
        rules_from_col: None,
    }
}

/// A flow document that uses what the first tier leaves out: heading levels 1 to 6, a line
/// break, a heavy rule, a fill-in blank, a table of contents field, a table with a blank cell,
/// a JPEG, a left edge band and per-side margins.
fn varied_flow_doc() -> Document {
    let jpeg = Image {
        alt_text: "A synthetic photograph".into(),
        decorative: false,
        format: ImageFormat::Jpeg,
        data: JPEG.to_vec(),
        width: Some(pts(64)),
        height: Some(pts(32)),
    };
    let mut blocks = vec![
        heading(1, "Varied document"),
        Block::Field(FieldKind::Toc),
        heading(2, "Second level"),
        heading(3, "Third level"),
        heading(4, "Fourth level"),
        heading(5, "Fifth level"),
        heading(6, "Sixth level"),
        para(
            "",
            vec![
                Inline::Text("Name: ".into()),
                Inline::Blank(pts(90)),
                Inline::Text(" date: ".into()),
                Inline::Blank(pts(60)),
            ],
        ),
        Block::Break(BreakKind::Line),
        para("", txt("Text after a line break.")),
        Block::Rule(RuleWeight::Heavy),
        Block::Table(varied_table()),
        Block::Image(jpeg),
    ];
    blocks.push(Block::Break(BreakKind::Page));
    blocks.push(heading(2, "Back to level two"));
    blocks.push(para("", txt("The last paragraph of the varied document.")));
    let mut s = Section::new(page(300, 400, 36), blocks);
    s.margins = Some(Margins {
        top: pts(40),
        right: pts(30),
        bottom: pts(44),
        left: pts(50),
    });
    s.edge_band = Some(EdgeBand {
        side: EdgeSide::Left,
        width: pts(10),
        top: pts(20),
        height: pts(80),
        ink: Ink::Gray(60),
    });
    s.footer = vec![para(
        "",
        vec![
            Inline::FieldRef(FieldKind::Page),
            Inline::Text(" / ".into()),
            Inline::FieldRef(FieldKind::NumPages),
        ],
    )];
    Document {
        meta: meta("Varied document"),
        body: Body::Flow(vec![s]),
    }
}

fn varied_entry(id: &'static str, golden: bool, target: Target, options: Options) -> Entry {
    Entry {
        id,
        doc: varied_flow_doc(),
        theme: None,
        options,
        golden,
        targets: vec![target],
    }
}

/// PDF writer switches that are not the defaults, with the information dictionary set.
fn plain_pdf_options() -> Options {
    let mut o = Options::default();
    o.pdf.tagged = false;
    o.pdf.compress = false;
    o.pdf.compress_content = true;
    o.pdf.creation_date = Some("2026-02-03".into());
    o.pdf.subject = Some("A synthetic subject".into());
    o.pdf.keywords = Some("synthetic, corpus".into());
    o.pdf.creator = Some("Synthetic Creator".into());
    o
}

fn pdfa_options(part: PdfA, ua: bool) -> Options {
    let mut o = Options::default();
    o.pdf.pdfa = Some(part);
    o.pdf.pdfua = ua;
    o.pdf.creation_date = Some("2026-02-03".into());
    o
}

fn level_options(level: Level) -> Options {
    Options {
        level,
        ..Options::default()
    }
}

/// The documents of the second tier that share the varied flow document.
fn varied_flow_entries() -> Vec<Entry> {
    vec![
        varied_entry("varied-pdf", true, Target::Pdf, Options::default()),
        varied_entry(
            "varied-pdfa",
            false,
            Target::Pdf,
            pdfa_options(PdfA::A2b, false),
        ),
        varied_entry(
            "varied-pdfua",
            false,
            Target::Pdf,
            pdfa_options(PdfA::A3b, true),
        ),
        varied_entry(
            "varied-std14",
            false,
            Target::Pdf,
            Options {
                fonts: FontChoice::Std14,
                ..Options::default()
            },
        ),
        varied_entry("varied-plain", false, Target::Pdf, plain_pdf_options()),
        varied_entry(
            "varied-formal",
            false,
            Target::Pdf,
            Options {
                theme: Theme::formal(),
                ..Options::default()
            },
        ),
        varied_entry(
            "varied-docx-store",
            false,
            Target::Docx,
            level_options(Level::Store),
        ),
        varied_entry(
            "varied-docx-fast",
            false,
            Target::Docx,
            level_options(Level::Fast),
        ),
        varied_entry(
            "varied-html-formal",
            false,
            Target::Html,
            Options {
                theme: Theme::formal(),
                ..Options::default()
            },
        ),
    ]
}

fn varied_sheet() -> Sheet {
    let mut sheet = Sheet {
        name: "Styled".into(),
        columns: 3,
        freeze_rows: 1,
        freeze_cols: 1,
        rows: vec![
            row(
                RowRole::Banner,
                vec![text_cell("Item"), text_cell("Note"), text_cell("Amount")],
            ),
            row(
                RowRole::Body,
                vec![
                    text_cell("=sum"),
                    cell(CellValue::Blank(pts(40))),
                    num_cell("10.50"),
                ],
            ),
            row(
                RowRole::Total,
                vec![
                    text_cell("Total"),
                    cell(CellValue::Empty),
                    num_cell("10.50"),
                ],
            ),
        ],
        col_widths: vec![20, 14, 12],
        ..Sheet::default()
    };
    sheet.print = PrintSetup {
        orientation: Some(Orientation::Landscape),
        fit: Some(FitToPages::default()),
        area: Some(Range {
            row: 0,
            col: 0,
            rows: 3,
            cols: 3,
        }),
        title_rows: Some(RowSpan { first: 0, count: 1 }),
        centre_horizontally: true,
        margins: Some(PageMargins::default()),
        paper: Some(Paper::A4),
    };
    sheet
}

fn varied_styles() -> StyleMap {
    let mut styles = StyleMap::new();
    styles.insert(
        "banner",
        CellStyle {
            bold: true,
            fill: Some(Ink::Rgb(220, 230, 240)),
            ..CellStyle::default()
        },
    );
    styles.insert(
        "total",
        CellStyle {
            bold: true,
            italic: true,
            num_fmt: Some("#,##0.00".into()),
            color: Some(Ink::Gray(40)),
            ..CellStyle::default()
        },
    );
    styles
}

fn varied_book() -> Document {
    Document {
        meta: meta("Varied workbook"),
        body: Body::Workbook(vec![varied_sheet(), notes_sheet()]),
    }
}

fn book_entry(id: &'static str, golden: bool, target: Target, options: Options) -> Entry {
    Entry {
        id,
        doc: varied_book(),
        theme: None,
        options,
        golden,
        targets: vec![target],
    }
}

/// The workbook documents of the second tier.
fn varied_book_entries() -> Vec<Entry> {
    let styled = |level| Options {
        level,
        styles: varied_styles(),
        ..Options::default()
    };
    vec![
        book_entry(
            "varied-book-xlsx",
            true,
            Target::Xlsx,
            styled(Level::Default),
        ),
        book_entry(
            "varied-xlsx-store",
            false,
            Target::Xlsx,
            styled(Level::Store),
        ),
        book_entry("varied-xlsx-fast", false, Target::Xlsx, styled(Level::Fast)),
        book_entry(
            "varied-csv",
            false,
            Target::Csv,
            Options {
                csv: CsvOptions {
                    bom: true,
                    neutralise_formulas: false,
                },
                csv_sheet: 1,
                ..Options::default()
            },
        ),
    ]
}

/// The corpus documents, in table order.
pub(crate) fn entries() -> Vec<Entry> {
    let mut all = vec![statement(), binder(), long(), ledger()];
    all.extend(varied_flow_entries());
    all.extend(varied_book_entries());
    all
}

/// Render one document to one target through the facade.
pub(crate) fn render_one(e: &Entry, target: Target) -> Res<Vec<u8>> {
    let mut opts = e.options.clone();
    if let Some(t) = &e.theme {
        opts.theme = t.clone();
    }
    render_with(&e.doc, target, &opts)
        .map(|a| a.bytes)
        .map_err(|err| format!("{} {}: {err}", e.id, label(target)))
}

/// Merge parts that were each rendered twice. A part whose two renders differ is reported as
/// `two renders differ` with its id before any merge is attempted, so that nondeterministic input
/// is not seen as an obscure merge parse error.
pub(crate) fn merge_checked(
    id: &str,
    parts: &[(&str, Vec<u8>, Vec<u8>)],
    opts: &MergeOptions,
) -> Res<Sample> {
    for (title, a, b) in parts {
        if a != b {
            return Err(format!("{id} pdf-merge: part {title}: two renders differ"));
        }
    }
    let list: Vec<MergePart<'_>> = parts
        .iter()
        .map(|(title, bytes, _)| MergePart { title, bytes })
        .collect();
    let bytes = merge_pdfs(&list, opts).map_err(|e| format!("{id}: merge-pdf: {e}"))?;
    Ok(Sample {
        id: id.to_string(),
        target: "pdf-merge",
        bytes,
    })
}

fn merge_info() -> PdfInfo {
    PdfInfo {
        title: Some("Merged synthetic parts".into()),
        author: Some("Synthetic".into()),
        subject: Some("A synthetic merge".into()),
        keywords: Some("synthetic".into()),
        creator: Some("Synthetic Creator".into()),
        creation_date: Some("2026-02-03".into()),
        lang: Some("en".into()),
    }
}

/// Render the whole corpus once: every (document, target), then the merges of the PDF parts.
pub(crate) fn render_all() -> Res<Vec<Sample>> {
    let list = entries();
    let mut out = Vec::new();
    for e in &list {
        for target in e.targets.iter().copied() {
            out.push(Sample {
                id: e.id.to_string(),
                target: label(target),
                bytes: render_one(e, target)?,
            });
        }
    }
    let part = |id: &str| -> Res<(&'static str, Vec<u8>, Vec<u8>)> {
        let e = list
            .iter()
            .find(|e| e.id == id)
            .ok_or_else(|| format!("{id}: not in the corpus"))?;
        Ok((
            e.id,
            render_one(e, Target::Pdf)?,
            render_one(e, Target::Pdf)?,
        ))
    };
    let plain: Vec<_> = ["flow-statement", "flow-binder", "flow-long"]
        .into_iter()
        .map(part)
        .collect::<Res<_>>()?;
    out.push(merge_checked(
        "merge-pdf",
        &plain,
        &MergeOptions::default(),
    )?);
    let archival: Vec<_> = ["varied-pdfa", "varied-pdfua"]
        .into_iter()
        .map(part)
        .collect::<Res<_>>()?;
    let opts = MergeOptions {
        info: merge_info(),
        pdfa: Some(PdfA::A3b),
        pdfua: true,
        ..MergeOptions::default()
    };
    out.push(merge_checked("merge-pdfa", &archival, &opts)?);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{merge_checked, render_all};
    use tool_folio::MergeOptions;

    /// A part whose two renders differ is named, not reported as a merge parse error.
    // REQ: FOLIO-REQ-186
    #[test]
    fn a_differing_part_is_reported_before_the_merge() {
        let parts = [("p", b"%PDF-a".to_vec(), b"%PDF-b".to_vec())];
        let e = merge_checked("m", &parts, &MergeOptions::default()).unwrap_err();
        assert!(e.contains("two renders differ") && e.contains("m "), "{e}");
    }

    /// The second tier is part of the corpus and every sample has bytes.
    // REQ: FOLIO-REQ-188
    #[test]
    fn the_second_tier_renders() {
        let all = render_all().unwrap();
        for id in ["varied-pdfa", "varied-pdfua", "varied-csv", "merge-pdfa"] {
            assert!(all.iter().any(|s| s.id == id), "no {id}");
        }
    }
}

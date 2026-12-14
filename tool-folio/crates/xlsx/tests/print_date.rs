// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! XLSX print setup, date cells and the new formula functions (task F6.5).

#![allow(clippy::unwrap_used, clippy::too_many_lines)]

mod common;
use common::{part, well_formed};
use tool_folio_core::{FolioError, Limits};
use tool_folio_ir::{
    Body, Cell, CellValue, DefinedName, Document, Formula, Meta, Orientation, PageMargins, Paper,
    PrintSetup, Range, Row, RowSpan, Sheet,
};
use tool_folio_xlsx::{render_xlsx, CellStyle, StyleMap};

fn cell(v: CellValue, role: &str) -> Cell {
    Cell {
        value: v,
        span: 1,
        role: role.into(),
        align: None,
        indent: 0,
    }
}
fn book(sheets: Vec<Sheet>) -> Document {
    Document {
        meta: Meta {
            title: "T".into(),
            author: "A".into(),
            date: "2026-11-22".into(),
            lang: "en".into(),
        },
        body: Body::Workbook(sheets),
    }
}
fn sheet(name: &str, print: PrintSetup) -> Sheet {
    let row = |cells| Row {
        cells,
        can_split: true,
        role: tool_folio_ir::RowRole::Body,
    };
    Sheet {
        name: name.into(),
        columns: 3,
        rows: vec![
            row(vec![
                cell(CellValue::Text("Region".into()), ""),
                cell(CellValue::Text("Amount".into()), ""),
                cell(CellValue::Text("Due".into()), ""),
            ]),
            row(vec![
                cell(CellValue::Text("north".into()), ""),
                cell(CellValue::Number("10.50".into()), ""),
                cell(CellValue::Date("2026-01-31".into()), ""),
            ]),
            row(vec![
                cell(CellValue::Text("south".into()), ""),
                cell(CellValue::Number("4".into()), ""),
                cell(CellValue::Date("1900-03-01".into()), ""),
            ]),
        ],
        print,
        ..Sheet::default()
    }
}
fn render(d: &Document) -> Vec<u8> {
    render_xlsx(d, &StyleMap::new(), &Limits::default()).unwrap()
}
fn full() -> PrintSetup {
    PrintSetup {
        orientation: Some(Orientation::Portrait),
        fit: Some(tool_folio_ir::FitToPages::default()),
        area: Some(Range {
            row: 0,
            col: 0,
            rows: 3,
            cols: 2,
        }),
        title_rows: Some(RowSpan { first: 0, count: 1 }),
        centre_horizontally: true,
        margins: Some(PageMargins {
            left: 500,
            right: 500,
            top: 1_000,
            bottom: 1_250,
            header: 300,
            footer: 0,
        }),
        paper: Some(Paper::A4),
    }
}

// REQ: FOLIO-REQ-150
#[test]
fn print_setup_elements_are_written_in_schema_order() {
    let b = render(&book(vec![sheet("Data", full())]));
    let x = part(&b, "xl/worksheets/sheet1.xml");
    assert!(well_formed(&x));
    assert!(x.contains("<sheetPr><pageSetUpPr fitToPage=\"1\"/></sheetPr><sheetViews>"));
    assert!(x.contains("<printOptions horizontalCentered=\"1\"/>"));
    assert!(x.contains(
        "<pageMargins left=\"0.5\" right=\"0.5\" top=\"1\" bottom=\"1.25\" header=\"0.3\" footer=\"0\"/>"
    ));
    assert!(x.contains(
        "<pageSetup paperSize=\"9\" orientation=\"portrait\" fitToWidth=\"1\" fitToHeight=\"1\"/>"
    ));
    // CT_Worksheet order: sheetPr, sheetViews, sheetFormatPr, sheetData, printOptions,
    // pageMargins, pageSetup.
    let at = |t: &str| x.find(t).unwrap();
    let order = [
        "<sheetPr>",
        "<sheetViews>",
        "<sheetFormatPr",
        "<sheetData>",
        "<printOptions",
        "<pageMargins",
        "<pageSetup",
        "</worksheet>",
    ];
    assert!(order.windows(2).all(|w| at(w[0]) < at(w[1])));
}

// REQ: FOLIO-REQ-150
#[test]
fn print_area_and_titles_are_sheet_scoped_defined_names() {
    let mut second = sheet("It's 2", PrintSetup::default());
    second.print.area = Some(Range {
        row: 1,
        col: 1,
        rows: 2,
        cols: 2,
    });
    second.print.title_rows = Some(RowSpan { first: 1, count: 2 });
    let mut first = sheet("Data", PrintSetup::default());
    first.names = vec![DefinedName {
        name: "Totals".into(),
        row: 1,
        col: 1,
        rows: 1,
        cols: 1,
    }];
    let b = render(&book(vec![first, second]));
    let w = part(&b, "xl/workbook.xml");
    assert!(well_formed(&w));
    assert!(w.contains("<definedName name=\"Totals\">'Data'!$B$2:$B$2</definedName>"));
    assert!(w.contains(
        "<definedName name=\"_xlnm.Print_Area\" localSheetId=\"1\">'It''s 2'!$B$2:$C$3</definedName>"
    ));
    assert!(w.contains(
        "<definedName name=\"_xlnm.Print_Titles\" localSheetId=\"1\">'It''s 2'!$2:$3</definedName>"
    ));
    assert!(!w.contains("localSheetId=\"0\""));
}

// REQ: FOLIO-REQ-150
#[test]
fn print_setup_pieces_and_the_default_stay_independent() {
    let only_paper = PrintSetup {
        paper: Some(Paper::Letter),
        ..PrintSetup::default()
    };
    let x = part(
        &render(&book(vec![sheet("S", only_paper)])),
        "xl/worksheets/sheet1.xml",
    );
    assert!(x.contains("<pageSetup paperSize=\"1\"/>"));
    assert!(!x.contains("<sheetPr>") && !x.contains("printOptions"));
    assert!(x.contains("<pageMargins left=\"0.7\" right=\"0.7\" top=\"0.75\""));
    let fit = PrintSetup {
        fit: Some(tool_folio_ir::FitToPages {
            width: 2,
            height: 0,
        }),
        orientation: Some(Orientation::Landscape),
        ..PrintSetup::default()
    };
    let x = part(
        &render(&book(vec![sheet("S", fit)])),
        "xl/worksheets/sheet1.xml",
    );
    assert!(x.contains("<pageSetup orientation=\"landscape\" fitToWidth=\"2\" fitToHeight=\"0\"/>"));
    let plain = part(
        &render(&book(vec![sheet("S", PrintSetup::default())])),
        "xl/worksheets/sheet1.xml",
    );
    assert!(!plain.contains("pageSetup"));
    let w = part(
        &render(&book(vec![sheet("S", PrintSetup::default())])),
        "xl/workbook.xml",
    );
    assert!(!w.contains("definedNames"));
}

// REQ: FOLIO-REQ-150
#[test]
fn hostile_print_setup_is_refused_before_writing() {
    let bad = |f: &dyn Fn(&mut PrintSetup)| {
        let mut p = PrintSetup::default();
        f(&mut p);
        render_xlsx(
            &book(vec![sheet("S", p)]),
            &StyleMap::new(),
            &Limits::default(),
        )
    };
    assert!(matches!(
        bad(&|p| p.area = Some(Range {
            row: 0,
            col: 0,
            rows: 4,
            cols: 3
        })),
        Err(FolioError::Invalid(_))
    ));
    assert!(matches!(
        bad(&|p| {
            p.margins = Some(PageMargins {
                top: 1_000_000,
                ..PageMargins::default()
            });
        }),
        Err(FolioError::Invalid(_))
    ));
    assert!(matches!(
        bad(&|p| p.title_rows = Some(RowSpan { first: 2, count: 2 })),
        Err(FolioError::Invalid(_))
    ));
}

// REQ: FOLIO-REQ-150
#[test]
fn paper_is_honoured_with_landscape_fit_width() {
    let page = |paper| {
        let mut s = sheet(
            "S",
            PrintSetup {
                paper,
                ..PrintSetup::default()
            },
        );
        s.landscape_fit_width = true;
        part(&render(&book(vec![s])), "xl/worksheets/sheet1.xml")
    };
    assert!(page(Some(Paper::A4)).contains(
        "<pageSetup paperSize=\"9\" orientation=\"landscape\" fitToWidth=\"1\" fitToHeight=\"0\"/>"
    ));
    assert!(page(Some(Paper::Letter)).contains("<pageSetup paperSize=\"1\" orientation"));
    assert!(page(None)
        .contains("<pageSetup orientation=\"landscape\" fitToWidth=\"1\" fitToHeight=\"0\"/>"));
}

// REQ: FOLIO-REQ-151
#[test]
fn date_cells_are_serials_with_a_date_format() {
    let mut m = StyleMap::new();
    m.insert(
        "d",
        CellStyle {
            bold: true,
            ..CellStyle::default()
        },
    );
    let mut s = sheet("S", PrintSetup::default());
    s.rows[1].cells[2].role = "d".into();
    let b = render_xlsx(&book(vec![s]), &m, &Limits::default()).unwrap();
    let x = part(&b, "xl/worksheets/sheet1.xml");
    assert!(x.contains("<c r=\"C2\" s=\"1\"><v>46053</v></c>"), "{x}");
    assert!(x.contains("<c r=\"C3\" s=\"2\"><v>61</v></c>"));
    let st = part(&b, "xl/styles.xml");
    assert!(well_formed(&st));
    assert!(st.contains("<numFmt numFmtId=\"164\" formatCode=\"yyyy\\-mm\\-dd\"/>"));
    // Both date styles use the date format; the bold one keeps its font.
    assert_eq!(st.matches("numFmtId=\"164\" fontId").count(), 2);
    assert!(st.contains("<cellXfs count=\"3\">"));
}

// REQ: FOLIO-REQ-151
#[test]
fn a_date_with_its_own_number_format_keeps_it() {
    let mut m = StyleMap::new();
    m.insert(
        "d",
        CellStyle {
            num_fmt: Some("dd/mm/yyyy".into()),
            ..CellStyle::default()
        },
    );
    let mut s = sheet("S", PrintSetup::default());
    s.rows[1].cells[2].role = "d".into();
    s.rows[2].cells[2].role = "d".into();
    let b = render_xlsx(&book(vec![s]), &m, &Limits::default()).unwrap();
    let st = part(&b, "xl/styles.xml");
    assert!(st.contains("formatCode=\"dd/mm/yyyy\""));
    assert!(!st.contains("yyyy\\-mm"));
    assert!(st.contains("<cellXfs count=\"2\">"));
}

// REQ: FOLIO-REQ-151
#[test]
fn bad_dates_are_refused() {
    for bad in ["1899-12-31", "1900-02-29", "2026-02-29", "0000-01-01", "x"] {
        let mut s = sheet("S", PrintSetup::default());
        s.rows[1].cells[2].value = CellValue::Date(bad.into());
        let r = render_xlsx(&book(vec![s]), &StyleMap::new(), &Limits::default());
        assert!(matches!(r, Err(FolioError::Invalid(_))), "{bad:?}");
    }
}

// REQ: FOLIO-REQ-149
#[test]
fn every_new_function_is_written_with_escaped_criteria_and_its_cached_value() {
    let formulas = [
        (
            "SUMIF(A2:A3,\"north\",B2:B3)",
            CellValue::Number("10.5".into()),
        ),
        (
            "SUMIFS(B2:B3,A2:A3,\"<>south\",B2:B3,\">=5\")",
            CellValue::Number("10.5".into()),
        ),
        ("COUNTIF(A2:A3,\"s*\")", CellValue::Number("1".into())),
        ("COUNTA(A2:C3)", CellValue::Number("6".into())),
        ("ROUNDDOWN(B2/3,1)", CellValue::Number("3.5".into())),
        (
            "UPPER(A2)&\" & \"&\"<x>\"",
            CellValue::Text("NORTH & <x>".into()),
        ),
        ("IFERROR(B2/0,\"n/a\")", CellValue::Text("n/a".into())),
        ("NOT(B2>20)", CellValue::Bool(true)),
    ];
    let mut s = sheet("S", PrintSetup::default());
    s.columns = 3;
    let mut rows = Vec::new();
    for (i, (f, v)) in formulas.iter().enumerate() {
        rows.push(Row {
            cells: vec![
                cell(v.clone(), ""),
                cell(CellValue::Empty, ""),
                cell(CellValue::Empty, ""),
            ],
            can_split: true,
            role: tool_folio_ir::RowRole::Body,
        });
        s.formulas.push(Formula {
            row: u32::try_from(i + 3).unwrap(),
            col: 0,
            text: (*f).into(),
        });
    }
    s.rows.extend(rows);
    let b = render(&book(vec![s]));
    let x = part(&b, "xl/worksheets/sheet1.xml");
    assert!(well_formed(&x));
    assert!(x.contains("<f>SUMIF(A2:A3,&quot;north&quot;,B2:B3)</f><v>10.5</v>"));
    assert!(
        x.contains("<f>SUMIFS(B2:B3,A2:A3,&quot;&lt;&gt;south&quot;,B2:B3,&quot;&gt;=5&quot;)</f>")
    );
    assert!(x.contains("<f>COUNTIF(A2:A3,&quot;s*&quot;)</f><v>1</v>"));
    assert!(x.contains("<f>COUNTA(A2:C3)</f>"));
    assert!(x.contains("<f>ROUNDDOWN(B2/3,1)</f><v>3.5</v>"));
    assert!(x.contains(
        "<f>UPPER(A2)&amp;&quot; &amp; &quot;&amp;&quot;&lt;x&gt;&quot;</f><v>NORTH &amp; &lt;x&gt;</v>"
    ));
    assert!(x.contains("<f>IFERROR(B2/0,&quot;n/a&quot;)</f><v>n/a</v>"));
    assert!(x.contains("t=\"b\"><f>NOT(B2&gt;20)</f><v>1</v>"));
}

// REQ: FOLIO-REQ-149
#[test]
fn overlong_criteria_and_unlisted_functions_are_refused() {
    let mut s = sheet("S", PrintSetup::default());
    s.formulas = vec![Formula {
        row: 1,
        col: 1,
        text: format!("COUNTIF(A1:A2,\"{}\")", "z".repeat(300)),
    }];
    let r = render_xlsx(&book(vec![s]), &StyleMap::new(), &Limits::default());
    assert!(matches!(r, Err(FolioError::Invalid(_))));
    let mut s = sheet("S", PrintSetup::default());
    s.formulas = vec![Formula {
        row: 1,
        col: 1,
        text: "SUMPRODUCT(A1:A2)".into(),
    }];
    let r = render_xlsx(&book(vec![s]), &StyleMap::new(), &Limits::default());
    assert!(matches!(r, Err(FolioError::Invalid(_))));
}

// REQ: FOLIO-REQ-153
#[test]
fn a_workbook_without_the_new_features_has_no_trace_of_them() {
    let b = render(&book(vec![sheet("S", PrintSetup::default())]));
    let x = part(&b, "xl/worksheets/sheet1.xml");
    // Only the date cells differ; the page elements are the old defaults.
    assert!(x.ends_with("<pageMargins left=\"0.7\" right=\"0.7\" top=\"0.75\" bottom=\"0.75\" header=\"0.3\" footer=\"0.3\"/></worksheet>"));
    assert!(!part(&b, "xl/workbook.xml").contains("_xlnm"));
}

/// Manual oracle: with `FOLIO_ORACLE_DIR` set, write the sample workbook there for openpyxl and
/// `LibreOffice` (no effect on the gate otherwise).
// REQ: FOLIO-REQ-150
#[test]
fn oracle_workbook_is_written_on_request() {
    let Some(dir) = std::env::var_os("FOLIO_ORACLE_DIR") else {
        return;
    };
    let mut s = sheet("Q1 it's", full());
    let f = [
        ("SUMIF(A2:A3,\"north\",B2:B3)", "10.5"),
        ("SUMIFS(B2:B3,A2:A3,\"<>south\",B2:B3,\">=5\")", "10.5"),
        ("COUNTIF(A2:A3,\"s*\")", "1"),
        ("COUNTA(A2:C3)", "6"),
        ("ROUNDDOWN(B2/3,1)", "3.5"),
    ];
    for (i, (t, v)) in f.iter().enumerate() {
        s.rows.push(Row {
            cells: vec![
                cell(CellValue::Number((*v).into()), ""),
                cell(CellValue::Empty, ""),
                cell(CellValue::Empty, ""),
            ],
            can_split: true,
            role: tool_folio_ir::RowRole::Body,
        });
        s.formulas.push(Formula {
            row: u32::try_from(i + 3).unwrap(),
            col: 0,
            text: (*t).into(),
        });
    }
    for (i, (t, v)) in [
        ("UPPER(A2)", CellValue::Text("NORTH".into())),
        ("IFERROR(B2/0,\"n/a\")", CellValue::Text("n/a".into())),
        ("NOT(B2>20)", CellValue::Bool(true)),
    ]
    .into_iter()
    .enumerate()
    {
        s.rows.push(Row {
            cells: vec![
                cell(v, ""),
                cell(CellValue::Empty, ""),
                cell(CellValue::Empty, ""),
            ],
            can_split: true,
            role: tool_folio_ir::RowRole::Body,
        });
        s.formulas.push(Formula {
            row: u32::try_from(i + 8).unwrap(),
            col: 0,
            text: t.into(),
        });
    }
    s.print.area = Some(Range {
        row: 0,
        col: 0,
        rows: 11,
        cols: 3,
    });
    let b = render(&book(vec![s]));
    std::fs::write(std::path::Path::new(&dir).join("print-date.xlsx"), b).unwrap();
}

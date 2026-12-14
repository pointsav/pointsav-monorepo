// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The formula verifier over a rendered synthetic workbook (task F6.3): a deliberately wrong
//! cached value is flagged, a workbook that uses all 18 whitelisted functions verifies clean,
//! and verification changes no output byte.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines
)]

use tool_folio_calc::{verify, workbook_sheets, CalcError, CalcLimits, Value};
use tool_folio_codec::ZipArchive;
use tool_folio_core::Limits;
use tool_folio_ir::{
    validate, Body, Cell, CellValue, Document, Formula, Meta, Row, RowRole, Sheet,
    FORMULA_FUNCTIONS,
};
use tool_folio_xlsx::{render_xlsx, StyleMap};

fn cell(v: CellValue) -> Cell {
    Cell {
        value: v,
        span: 1,
        role: String::new(),
        align: None,
        indent: 0,
    }
}

fn num(s: &str) -> CellValue {
    CellValue::Number(s.into())
}

fn text(s: &str) -> CellValue {
    CellValue::Text(s.into())
}

/// Items in columns A to D, one formula per function in column F, every cached value as Excel
/// would store it. (Invented ledger lines.)
fn workbook(wrong: Option<&(usize, CellValue)>) -> Document {
    let items = [
        ("rent", "fixed", "1200.50", true),
        ("power", "var", "85.25", false),
        ("water", "var", "40", true),
        ("fees", "fixed", "19.99", false),
    ];
    let cases: [(&str, CellValue); 18] = [
        ("SUM(C1:C4)", num("1345.74")),
        ("AVERAGE(C1:C4)", num("336.435")),
        ("MIN(C1:C4)", num("19.99")),
        ("MAX(C1:C4)", num("1200.5")),
        ("COUNT(C1:C4)", num("4")),
        ("ROUND(C2/3,2)", num("28.42")),
        ("ABS(0-C3)", num("40")),
        ("IF(C1>1000,\"high\",\"low\")", text("high")),
        ("AND(D1,D3)", CellValue::Bool(true)),
        ("OR(D2,D4)", CellValue::Bool(false)),
        ("SUMIF(B1:B4,\"var\",C1:C4)", num("125.25")),
        ("SUMIFS(C1:C4,B1:B4,\"fixed\",D1:D4,TRUE)", num("1200.5")),
        ("COUNTIF(B1:B4,\"fixed\")", num("2")),
        ("COUNTA(A1:C4)", num("12")),
        ("ROUNDDOWN(C2/3,2)", num("28.41")),
        ("UPPER(A1&\"-\"&B1)", text("RENT-FIXED")),
        ("IFERROR(C1/0,\"n/a\")", text("n/a")),
        ("NOT(D1)", CellValue::Bool(false)),
    ];
    let mut rows = Vec::new();
    let mut formulas = Vec::new();
    for (i, (f, cached)) in cases.iter().enumerate() {
        let item = items.get(i);
        let name = item.map_or(CellValue::Empty, |x| text(x.0));
        let kind = item.map_or(CellValue::Empty, |x| text(x.1));
        let amount = item.map_or(CellValue::Empty, |x| num(x.2));
        let flag = item.map_or(CellValue::Empty, |x| CellValue::Bool(x.3));
        let shown = match wrong {
            Some((w, v)) if *w == i => v.clone(),
            _ => cached.clone(),
        };
        rows.push(Row {
            cells: [name, kind, amount, flag, CellValue::Empty, shown]
                .into_iter()
                .map(cell)
                .collect(),
            can_split: true,
            role: RowRole::Body,
        });
        formulas.push(Formula {
            row: u32::try_from(i).unwrap(),
            col: 5,
            text: (*f).into(),
        });
    }
    let sheet = Sheet {
        name: "Ledger".into(),
        columns: 6,
        rows,
        formulas,
        ..Sheet::default()
    };
    Document {
        meta: Meta {
            title: "Ledger".into(),
            author: "A".into(),
            date: "2026-12-01".into(),
            lang: "en".into(),
        },
        body: Body::Workbook(vec![sheet]),
    }
}

fn sheet_xml(bytes: &[u8]) -> String {
    let z = ZipArchive::parse(bytes, &Limits::default()).unwrap();
    let e = z.find("xl/worksheets/sheet1.xml").unwrap();
    String::from_utf8(z.read(e).unwrap()).unwrap()
}

// REQ: FOLIO-REQ-162
#[test]
fn a_rendered_workbook_with_all_eighteen_functions_verifies_clean() {
    let doc = workbook(None);
    let used: Vec<String> = match &doc.body {
        Body::Workbook(s) => s[0].formulas.iter().map(|f| f.text.clone()).collect(),
        Body::Flow(_) => unreachable!(),
    };
    for name in FORMULA_FUNCTIONS {
        assert!(
            used.iter().any(|f| f.starts_with(&format!("{name}("))),
            "{name} is not exercised"
        );
    }
    validate(&doc, &Limits::default()).unwrap();
    let bytes = render_xlsx(&doc, &StyleMap::default(), &Limits::default()).unwrap();
    let xml = sheet_xml(&bytes);
    assert!(
        xml.contains("<f>SUMIFS(C1:C4,B1:B4,&quot;fixed&quot;,D1:D4,TRUE)</f>"),
        "{xml}"
    );
    assert!(xml.contains("336.435"));
    let sheets = workbook_sheets(&doc).unwrap();
    assert!(verify(sheets, &CalcLimits::default()).is_empty());
}

// REQ: FOLIO-REQ-162
#[test]
fn a_deliberately_wrong_cached_value_is_flagged_in_a_rendered_workbook() {
    let wrong = workbook(Some(&(5, num("28.41"))));
    validate(&wrong, &Limits::default()).unwrap();
    let bytes = render_xlsx(&wrong, &StyleMap::default(), &Limits::default()).unwrap();
    // The writer stores what it is given: the wrong cache reaches the file.
    assert!(sheet_xml(&bytes).contains("28.41"));
    let m = verify(workbook_sheets(&wrong).unwrap(), &CalcLimits::default());
    assert_eq!(m.len(), 1, "{m:#?}");
    assert_eq!(
        (
            m[0].sheet.as_str(),
            m[0].cell.as_str(),
            m[0].formula.as_str()
        ),
        ("Ledger", "F6", "ROUND(C2/3,2)")
    );
    assert_eq!(m[0].cached, num("28.41"));
    assert_eq!(
        m[0].evaluated.as_ref().map(ToString::to_string),
        Ok("28.42".to_string())
    );
    // A text where a number belongs is flagged too.
    let typed = workbook(Some(&(0, text("1345.74"))));
    assert_eq!(
        verify(workbook_sheets(&typed).unwrap(), &CalcLimits::default()).len(),
        1
    );
}

// REQ: FOLIO-REQ-162
#[test]
fn verifying_changes_no_output_byte_and_a_flow_document_has_no_sheets() {
    let doc = workbook(None);
    let before = render_xlsx(&doc, &StyleMap::default(), &Limits::default()).unwrap();
    let _ = verify(workbook_sheets(&doc).unwrap(), &CalcLimits::default());
    let after = render_xlsx(&doc, &StyleMap::default(), &Limits::default()).unwrap();
    assert_eq!(before, after);
    let flow = Document {
        meta: doc.meta.clone(),
        body: Body::Flow(vec![]),
    };
    assert!(workbook_sheets(&flow).is_none());
}

// REQ: FOLIO-REQ-162
#[test]
fn a_formula_the_verifier_cannot_evaluate_is_reported_not_skipped() {
    let mut doc = workbook(None);
    if let Body::Workbook(s) = &mut doc.body {
        s[0].formulas[0].text = "SUM(C1:C4)+Nope!A1".into();
    }
    let m = verify(workbook_sheets(&doc).unwrap(), &CalcLimits::default());
    assert_eq!(m.len(), 1);
    assert_eq!(
        m[0].evaluated,
        Ok(Value::Error(tool_folio_calc::ErrorKind::Ref))
    );
    assert_ne!(m[0].evaluated, Err(CalcError::NoCell));
}

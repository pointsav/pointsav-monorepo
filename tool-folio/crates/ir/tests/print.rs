// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Print setup, date cells and the new formula functions in the IR (task F6.5).

#![allow(clippy::unwrap_used, clippy::too_many_lines)]

use tool_folio_core::{FolioError, Limits};
use tool_folio_ir::{
    check_formula_text, check_target, dump, excel_serial, features, support, validate, Body, Cell,
    CellValue, Document, Feature, FitToPages, Meta, Orientation, PageMargins, Paper, PrintSetup,
    Range, Row, RowSpan, Sheet, Support, Target, FORMULA_FUNCTIONS,
};

fn meta() -> Meta {
    Meta {
        title: "T".into(),
        author: "A".into(),
        date: "2026-11-21".into(),
        lang: "en".into(),
    }
}
fn cell(v: CellValue) -> Cell {
    Cell {
        value: v,
        span: 1,
        role: String::new(),
        align: None,
        indent: 0,
    }
}
fn sheet(print: PrintSetup) -> Sheet {
    Sheet {
        name: "S".into(),
        columns: 2,
        rows: (0..4)
            .map(|_| Row {
                cells: vec![
                    cell(CellValue::Text("a".into())),
                    cell(CellValue::Number("1".into())),
                ],
                can_split: true,
                role: tool_folio_ir::RowRole::Body,
            })
            .collect(),
        print,
        ..Sheet::default()
    }
}
fn book(s: Sheet) -> Document {
    Document {
        meta: meta(),
        body: Body::Workbook(vec![s]),
    }
}
fn invalid(s: Sheet) -> bool {
    matches!(
        validate(&book(s), &Limits::default()),
        Err(FolioError::Invalid(_))
    )
}
fn ok(s: Sheet) -> bool {
    validate(&book(s), &Limits::default()).is_ok()
}

// REQ: FOLIO-REQ-149
#[test]
fn new_functions_and_text_criteria_pass_the_whitelist() {
    for f in [
        "SUMIF",
        "SUMIFS",
        "COUNTIF",
        "COUNTA",
        "ROUNDDOWN",
        "UPPER",
        "IFERROR",
        "NOT",
    ] {
        assert!(FORMULA_FUNCTIONS.contains(&f), "{f}");
    }
    for good in [
        "SUMIF(A1:A9,\"north\",B1:B9)",
        "SUMIFS(C1:C9,A1:A9,\"a b\",B1:B9,\">=10\")",
        "COUNTIF(A1:A9,\"<>\")",
        "COUNTA(A1:A9)",
        "ROUNDDOWN(A1/3,1)",
        "UPPER(A1)&\"-x\"",
        "IFERROR(A1/B1,\"n/a\")",
        "NOT(A1>2)",
        "sumif(A1:A2,\"say \"\"hi\"\"\",B1:B2)",
        "SUMIF(A1:A9, \"x\",B1:B9)",
    ] {
        assert!(check_formula_text(good).is_ok(), "{good:?}");
    }
    for bad in [
        "SUMIF(A1:A9,\"x\",B1:B9",
        "SUMIFX(A1,\"x\")",
        "SUMIF (A1:A9,\"x\",B1:B9)+HYPERLINK(\"u\")",
        "COUNTIF(A1:A9,\"x)",
    ] {
        assert!(check_formula_text(bad).is_err(), "{bad:?}");
    }
}

// REQ: FOLIO-REQ-149
#[test]
fn criteria_strings_are_capped_at_255_characters() {
    let lit = |n: usize| format!("COUNTIF(A1:A2,\"{}\")", "x".repeat(n));
    assert!(check_formula_text(&lit(255)).is_ok());
    assert!(check_formula_text(&lit(256)).is_err());
    // A doubled quote counts once.
    let doubled = format!("COUNTIF(A1:A2,\"{}\")", "\"\"".repeat(255));
    assert!(check_formula_text(&doubled).is_ok());
    let over = format!("COUNTIF(A1:A2,\"{}\")", "\"\"".repeat(256));
    assert!(check_formula_text(&over).is_err());
    // The cap is per literal, not per formula.
    let two = format!(
        "COUNTIF(A1:A2,\"{0}\")+COUNTIF(B1:B2,\"{0}\")",
        "y".repeat(255)
    );
    assert!(check_formula_text(&two).is_ok());
}

// REQ: FOLIO-REQ-149
#[test]
fn criteria_strings_count_utf16_units() {
    let lit = |n: usize| format!("COUNTIF(A1:A2,\"{}\")", "\u{1F600}".repeat(n));
    // An emoji is two UTF-16 units: 127 fit (254), 128 do not (256).
    assert!(check_formula_text(&lit(127)).is_ok());
    assert!(check_formula_text(&lit(128)).is_err());
    assert!(check_formula_text(&lit(200)).is_err());
    // 127 emoji plus one ASCII character is exactly 255.
    let exact = format!("COUNTIF(A1:A2,\"{}x\")", "\u{1F600}".repeat(127));
    assert!(check_formula_text(&exact).is_ok());
    let over = format!("COUNTIF(A1:A2,\"{}xx\")", "\u{1F600}".repeat(127));
    assert!(check_formula_text(&over).is_err());
}

// REQ: FOLIO-REQ-150
#[test]
fn vertical_margin_bound_and_fit_with_landscape_flag() {
    let m = |top, bottom| PrintSetup {
        margins: Some(PageMargins {
            top,
            bottom,
            ..PageMargins::default()
        }),
        ..PrintSetup::default()
    };
    assert!(ok(sheet(m(4_000, 4_000))));
    assert!(ok(sheet(m(3_000, 5_000 - 1_000))));
    assert!(invalid(sheet(m(4_000, 4_001))));
    assert!(invalid(sheet(m(4_001, 4_000))));
    let mut s = sheet(PrintSetup {
        fit: Some(FitToPages::default()),
        ..PrintSetup::default()
    });
    s.landscape_fit_width = true;
    assert!(invalid(s));
}

// REQ: FOLIO-REQ-150
#[test]
fn print_setup_bounds() {
    let p = |f: &dyn Fn(&mut PrintSetup)| {
        let mut x = PrintSetup::default();
        f(&mut x);
        x
    };
    assert!(ok(sheet(PrintSetup::default())));
    assert!(ok(sheet(p(&|x| x.fit = Some(FitToPages::default())))));
    assert!(ok(sheet(p(
        &|x| x.orientation = Some(Orientation::Landscape)
    ))));
    assert!(ok(sheet(p(&|x| {
        x.area = Some(Range {
            row: 0,
            col: 0,
            rows: 4,
            cols: 2,
        });
        x.title_rows = Some(RowSpan { first: 0, count: 1 });
        x.margins = Some(PageMargins::default());
        x.paper = Some(Paper::A4);
    }))));
    // Hostile values.
    let area = |row, col, rows, cols| {
        p(&|x| {
            x.area = Some(Range {
                row,
                col,
                rows,
                cols,
            });
        })
    };
    for bad in [
        area(0, 0, 5, 2),
        area(0, 0, 4, 3),
        area(0, 0, 0, 1),
        area(0, 0, 1, 0),
        area(u32::MAX, 0, 2, 1),
        area(0, u32::MAX, 1, 2),
        p(&|x| x.title_rows = Some(RowSpan { first: 0, count: 0 })),
        p(&|x| x.title_rows = Some(RowSpan { first: 3, count: 2 })),
        p(&|x| {
            x.title_rows = Some(RowSpan {
                first: u32::MAX,
                count: 2,
            });
        }),
        p(&|x| {
            x.fit = Some(FitToPages {
                width: 0,
                height: 0,
            });
        }),
        p(&|x| {
            x.fit = Some(FitToPages {
                width: 32_768,
                height: 1,
            });
        }),
        p(&|x| {
            x.margins = Some(PageMargins {
                left: u32::MAX,
                ..PageMargins::default()
            });
        }),
        p(&|x| {
            x.margins = Some(PageMargins {
                left: 4_000,
                right: 2_001,
                ..PageMargins::default()
            });
        }),
        p(&|x| {
            x.margins = Some(PageMargins {
                top: 4_000,
                bottom: 4_001,
                ..PageMargins::default()
            });
        }),
        p(&|x| {
            x.margins = Some(PageMargins {
                footer: 4_001,
                ..PageMargins::default()
            });
        }),
    ] {
        assert!(invalid(sheet(bad.clone())), "{bad:?}");
    }
    // Edges that stay valid.
    assert!(ok(sheet(p(&|x| {
        x.margins = Some(PageMargins {
            left: 3_000,
            right: 3_000,
            top: 4_000,
            bottom: 4_000,
            header: 4_000,
            footer: 0,
        });
        x.fit = Some(FitToPages {
            width: 0,
            height: 32_767,
        });
    }))));
    // The old landscape flag and the typed orientation or fit are exclusive.
    let mut s = sheet(p(&|x| x.orientation = Some(Orientation::Portrait)));
    s.landscape_fit_width = true;
    assert!(invalid(s));
    let mut s = sheet(p(&|x| x.paper = Some(Paper::Letter)));
    s.landscape_fit_width = true;
    assert!(ok(s));
}

// REQ: FOLIO-REQ-151
#[test]
fn excel_serials_follow_the_1900_system() {
    for (d, n) in [
        ("1900-01-01", 1),
        ("1900-02-28", 59),
        ("1900-03-01", 61),
        ("1970-01-01", 25_569),
        ("2000-01-01", 36_526),
        ("2000-02-29", 36_585),
        ("2026-01-31", 46_053),
        ("9999-12-31", 2_958_465),
    ] {
        assert_eq!(excel_serial(d), Some(n), "{d}");
    }
    for bad in [
        "1900-02-29",
        "1899-12-31",
        "0001-01-01",
        "2026-02-29",
        "2026-13-01",
        "2026-00-10",
        "2026-04-31",
        "2026-1-01",
        "20260131",
        "2026-01-31 ",
        "",
        "+026-01-31",
        "２０２６-01-31",
    ] {
        assert_eq!(excel_serial(bad), None, "{bad:?}");
    }
    // Consecutive days are consecutive serials across the leap-year quirk and a century.
    let mut prev = excel_serial("1900-03-01").unwrap();
    for d in ["1900-03-02", "1900-03-03", "1900-03-31", "1900-04-01"] {
        let n = excel_serial(d).unwrap();
        assert!(n > prev);
        prev = n;
    }
    assert_eq!(
        excel_serial("2001-01-01").unwrap() - excel_serial("2000-01-01").unwrap(),
        366
    );
    assert_eq!(
        excel_serial("2101-01-01").unwrap() - excel_serial("2100-01-01").unwrap(),
        365
    );
}

// REQ: FOLIO-REQ-151
#[test]
fn date_cells_validate_dump_and_report_features() {
    let with = |d: &str| {
        let mut s = sheet(PrintSetup::default());
        s.rows[0].cells[0].value = CellValue::Date(d.into());
        s
    };
    assert!(ok(with("2026-01-31")));
    assert!(ok(with("1900-01-01")));
    assert!(ok(with("9999-12-31")));
    for bad in [
        "1899-12-31",
        "1900-02-29",
        "2026-02-30",
        "x",
        "2026/01/31",
        "",
    ] {
        assert!(invalid(with(bad)), "{bad:?}");
    }
    let d = book(with("2026-01-31"));
    assert!(dump(&d).contains("date 2026-01-31"));
    assert!(features(&d).contains(&Feature::DateCell));
    assert!(!features(&d).contains(&Feature::PrintSetup));
    assert!(check_target(&d, Target::Xlsx).unwrap().is_empty());
    assert!(matches!(
        support(Feature::DateCell, Target::Csv),
        Support::Degraded(_)
    ));
}

// REQ: FOLIO-REQ-150
#[test]
fn print_setup_is_a_feature_dumped_only_when_set() {
    let plain = book(sheet(PrintSetup::default()));
    assert!(!dump(&plain).contains("print"));
    assert!(!features(&plain).contains(&Feature::PrintSetup));
    let set = book(sheet(PrintSetup {
        centre_horizontally: true,
        ..PrintSetup::default()
    }));
    assert!(dump(&set).contains("print PrintSetup"));
    assert!(features(&set).contains(&Feature::PrintSetup));
    assert_eq!(support(Feature::PrintSetup, Target::Xlsx), Support::Native);
    assert!(matches!(
        support(Feature::PrintSetup, Target::Pdf),
        Support::Rejected(_)
    ));
    assert!(check_target(&set, Target::Csv).is_ok());
}

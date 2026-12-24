// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! First consumer feedback: the unit of `ColWidth::Percent` and the blank number cell.

#![allow(clippy::unwrap_used, clippy::panic)]

use tool_folio_core::{Emu, FolioError, Limits};
use tool_folio_ir::{
    validate, Block, Body, Cell, CellValue, ColWidth, ColumnSpec, Document, Meta, PageSetup, Row,
    RowRole, Section, Table,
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

fn doc(widths: &[ColWidth], first: CellValue) -> Document {
    let n = u32::try_from(widths.len()).unwrap();
    let mut cells = vec![cell(first)];
    cells.extend((1..n).map(|_| cell(CellValue::Text("x".into()))));
    let t = Table {
        columns: n,
        column_specs: widths
            .iter()
            .map(|&width| ColumnSpec { width, align: None })
            .collect(),
        repeat_header_rows: 0,
        rows: vec![Row {
            cells,
            can_split: true,
            role: RowRole::Body,
        }],
        rules_from_col: None,
    };
    Document {
        meta: Meta {
            title: "T".into(),
            author: "A".into(),
            date: "2026-11-21".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![Section::new(
            // 240 pt content width.
            PageSetup {
                width: Emu::from_points(300).unwrap(),
                height: Emu::from_points(400).unwrap(),
                margin: Emu::from_points(30).unwrap(),
            },
            vec![Block::Table(t)],
        )]),
    }
}

fn err(d: &Document) -> &'static str {
    match validate(d, &Limits::default()).unwrap_err() {
        FolioError::Invalid(m) => m,
        other => panic!("unexpected {other:?}"),
    }
}

// REQ: FOLIO-REQ-196
#[test]
fn a_percent_column_under_the_floor_names_the_unit() {
    let text = CellValue::Text("x".into());
    // Percent(25) is 0.25 %, the whole-percent mistake: the message names unit and example.
    let m = err(&doc(&[ColWidth::Percent(25), ColWidth::Auto], text.clone()));
    assert!(m.contains("ColWidth::Percent"), "{m}");
    assert!(m.contains("hundredths of a percent"), "{m}");
    assert!(m.contains("3 pt"), "{m}");
    assert!(m.contains("2500 = 25 %"), "{m}");
    // A narrow column that is not a Percent one keeps the old message.
    let fixed = ColWidth::Fixed(Emu::from_raw(100));
    assert_eq!(
        err(&doc(&[fixed, ColWidth::Auto], text.clone())),
        "table column is narrower than 3 pt"
    );
    // The automatic column left narrow by a Percent neighbour is not a Percent column.
    assert_eq!(
        err(&doc(
            &[ColWidth::Percent(9999), ColWidth::Auto],
            text.clone()
        )),
        "table column is narrower than 3 pt"
    );
    // Exactly 3 pt (1.25 %) passes: the new message is only for a refusal.
    validate(
        &doc(&[ColWidth::Percent(125), ColWidth::Auto], text),
        &Limits::default(),
    )
    .unwrap();
}

// REQ: FOLIO-REQ-197
#[test]
fn percent_takes_whole_percent_and_refuses_what_validation_refuses() {
    assert_eq!(ColWidth::percent(25.0), Ok(ColWidth::Percent(2500)));
    assert_eq!(ColWidth::percent(100.0), Ok(ColWidth::Percent(10_000)));
    assert_eq!(ColWidth::percent(33.33), Ok(ColWidth::Percent(3333)));
    assert_eq!(ColWidth::percent(0.01), Ok(ColWidth::Percent(1)));
    let positive = Err(FolioError::Invalid("column percentage must be positive"));
    for bad in [f64::NAN, f64::NEG_INFINITY, -1.0, -0.0, 0.0, 0.004] {
        assert_eq!(ColWidth::percent(bad), positive, "{bad}");
    }
    let over = Err(FolioError::Invalid("column percentages exceed 100 %"));
    for bad in [100.01, 1000.0] {
        assert_eq!(ColWidth::percent(bad), over, "{bad}");
    }
    assert_eq!(ColWidth::percent(f64::INFINITY), positive);
    // 25 % and 75 % as whole percent fill the table and validate.
    let w = [
        ColWidth::percent(25.0).unwrap(),
        ColWidth::percent(75.0).unwrap(),
    ];
    validate(&doc(&w, CellValue::Empty), &Limits::default()).unwrap();
}

// REQ: FOLIO-REQ-197
#[test]
fn percent_rounds_half_away_from_zero_to_the_hundredth() {
    // Round to nearest, ties away from zero (`f64::round`); a floor would give 0, 1, 2, 3 ...
    for (whole, bp) in [
        (0.005, 1),
        (0.015, 2),
        (0.025, 3),
        (0.035, 4),
        (0.0149, 1),
        (33.335, 3334),
        (99.995, 10_000),
        (100.0, 10_000),
    ] {
        assert_eq!(
            ColWidth::percent(whole),
            Ok(ColWidth::Percent(bp)),
            "{whole}"
        );
    }
    // Just under half a hundredth rounds to zero and is refused as non-positive.
    assert_eq!(
        ColWidth::percent(4.999_999_9e-3),
        Err(FolioError::Invalid("column percentage must be positive"))
    );
}

// REQ: FOLIO-REQ-198
#[test]
fn an_empty_number_points_at_empty_and_is_still_refused() {
    let w = [ColWidth::Auto];
    // Empty or whitespace-only (`str::trim`: spaces, a tab, a no-break space).
    for blank in ["", " ", "   ", "\t", " \u{a0} ", "\u{a0}"] {
        let m = err(&doc(&w, CellValue::Number(blank.into())));
        assert!(m.contains("CellValue::Empty"), "{blank:?}: {m}");
    }
    // Other bad numbers keep their message; the blank cell is valid.
    assert_eq!(
        err(&doc(&w, CellValue::Number("1e3".into()))),
        "number is not a plain decimal"
    );
    assert_eq!(
        err(&doc(&w, CellValue::Number("x ".into()))),
        "number is not a plain decimal"
    );
    validate(&doc(&w, CellValue::Empty), &Limits::default()).unwrap();
}

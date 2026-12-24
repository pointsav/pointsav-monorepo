// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Hidden sheets in the IR: validation and the dump (REQ-193).

#![allow(clippy::unwrap_used)]

use tool_folio_core::{FolioError, Limits};
use tool_folio_ir::{dump, validate, Body, Document, Meta, Sheet};

fn book(sheets: Vec<(&str, bool)>) -> Document {
    Document {
        meta: Meta {
            title: "T".into(),
            author: "A".into(),
            date: "2026-12-20".into(),
            lang: "en".into(),
        },
        body: Body::Workbook(
            sheets
                .into_iter()
                .map(|(n, h)| Sheet {
                    name: n.into(),
                    columns: 1,
                    hidden: h,
                    ..Sheet::default()
                })
                .collect(),
        ),
    }
}
fn err(d: &Document) -> FolioError {
    validate(d, &Limits::default()).unwrap_err()
}

// REQ: FOLIO-REQ-193
#[test]
fn at_least_one_visible_sheet_and_a_visible_first_sheet() {
    assert!(validate(&book(vec![("A", false), ("B", true)]), &Limits::default()).is_ok());
    assert!(validate(&book(vec![("A", false)]), &Limits::default()).is_ok());
    assert_eq!(
        err(&book(vec![("A", true)])),
        FolioError::Invalid("workbook has no visible sheet")
    );
    assert_eq!(
        err(&book(vec![("A", true), ("B", true)])),
        FolioError::Invalid("workbook has no visible sheet")
    );
    assert_eq!(
        err(&book(vec![("A", true), ("B", false)])),
        FolioError::Invalid("the first sheet must not be hidden")
    );
}

// REQ: FOLIO-REQ-193
#[test]
fn the_dump_names_hidden_only_when_set() {
    let plain = dump(&book(vec![("A", false), ("B", false)]));
    assert!(!plain.contains("hidden"));
    let d = dump(&book(vec![("A", false), ("B", true)]));
    assert_eq!(d.matches("hidden").count(), 1);
    let (a, b) = d.split_once("sheet name=\"B\"").unwrap();
    assert!(!a.contains("hidden") && b.contains("hidden"));
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Layout with the bundled Tinos serif (task F4.6): line breaking and widths use Tinos metrics.

#![allow(
    clippy::panic,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines
)]

mod common;

use common::{check_invariants, para, small, texts, words_of};
use tool_folio_core::{Emu, Limits};
use tool_folio_font::Font;
use tool_folio_fonts_tinos as tinos;
use tool_folio_layout::{layout, Fonts, ItemKind, Options, Theme};

fn fonts() -> Fonts<'static> {
    Fonts::tinos(&Limits::default()).unwrap()
}

// REQ: FOLIO-REQ-110
#[test]
fn a_known_string_is_as_wide_as_the_sum_of_tinos_advances() {
    // Units from fontTools (hmtx, 2048 per em) for "The quick brown fox": Regular 17233,
    // Bold 18265. At 11 pt (139700 EMU) each character is rounded to whole EMU on its own,
    // an independent computation of the same rule gives these sums.
    let d = small(vec![para("The quick brown fox")]);
    let t = layout(&d, &fonts(), &Theme::standard(), &Options::default()).unwrap();
    let widths: Vec<i64> = t
        .pages
        .iter()
        .flat_map(|p| &p.items)
        .filter_map(|i| match &i.kind {
            ItemKind::Text(x) if x.text == "The quick brown fox" => Some(x.width.raw()),
            _ => None,
        })
        .collect();
    assert_eq!(widths, [1_175_513]);
    // The same string in Helvetica is a different width: the metrics really are Tinos's.
    let std = layout(&d, &Fonts::std14(), &Theme::standard(), &Options::default()).unwrap();
    let std_w: Vec<i64> = std
        .pages
        .iter()
        .flat_map(|p| &p.items)
        .filter_map(|i| match &i.kind {
            ItemKind::Text(x) => Some(x.width.raw()),
            _ => None,
        })
        .collect();
    assert_ne!(std_w, widths);
}

// REQ: FOLIO-REQ-110
#[test]
fn every_line_is_measured_with_tinos_and_fits() {
    let f = Font::parse(tinos::bytes(tinos::Face::Regular), &Limits::default()).unwrap();
    let per_em = i64::from(f.units_per_em());
    let blocks: Vec<_> = (0..6).map(|k| para(&words_of(k, 40))).collect();
    let d = small(blocks);
    let t = layout(&d, &fonts(), &Theme::standard(), &Options::default()).unwrap();
    let mut lines = 0;
    for it in t.pages.iter().flat_map(|p| &p.items) {
        let ItemKind::Text(x) = &it.kind else {
            continue;
        };
        let want: i64 = x
            .text
            .chars()
            .map(|c| {
                let adv = i64::from(f.advance(f.glyph_for(c).unwrap()).unwrap());
                Emu::from_ratio(adv, x.size.raw(), per_em).unwrap().raw()
            })
            .sum();
        assert_eq!(x.width.raw(), want, "{:?}", x.text);
        // 200 pt page, 20 pt margins: 160 pt of text width.
        assert!(x.width.raw() <= 160 * 12700, "{:?}", x.text);
        lines += 1;
    }
    assert!(lines > 12, "the text wraps over many lines");
    // Tinos is narrower than Helvetica, so the same words break differently.
    let std = layout(&d, &Fonts::std14(), &Theme::standard(), &Options::default()).unwrap();
    assert_ne!(texts(&t), texts(&std));
    check_invariants(&t);
}

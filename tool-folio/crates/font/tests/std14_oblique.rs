// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The oblique standard-14 faces (F5.10): Helvetica-Oblique and Helvetica-BoldOblique have the
//! advance widths of Helvetica and Helvetica-Bold.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::unwrap_used,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;
use tool_folio_font::Std14;

/// `N <name>` to `WX <width>` of an AFM file, `None` when the file is absent.
fn afm(dir: &str, file: &str) -> Option<BTreeMap<String, u16>> {
    let bytes = std::fs::read(format!("{dir}/{file}")).ok()?;
    let text: String = bytes.iter().map(|b| char::from(*b)).collect();
    let mut m = BTreeMap::new();
    for l in text.lines() {
        let parts: Vec<&str> = l.split(';').map(str::trim).collect();
        if parts.len() >= 3 && parts[0].starts_with("C ") && parts[1].starts_with("WX ") {
            if let Some(name) = parts[2].strip_prefix("N ") {
                m.insert(name.to_string(), parts[1][3..].parse().unwrap());
            }
        }
    }
    Some(m)
}

// REQ: FOLIO-REQ-116
#[test]
fn the_oblique_faces_have_the_widths_of_the_upright_ones_in_the_adobe_files() {
    // Oracle: the Adobe core AFM files that ship with matplotlib. Skipped when absent.
    let dir = std::env::var("FOLIO_AFM_CORE_DIR").unwrap_or_else(|_| {
        let home = std::env::var("HOME").unwrap_or_default();
        format!("{home}/.local/lib/python3.12/site-packages/matplotlib/mpl-data/fonts/pdfcorefonts")
    });
    for (upright, oblique) in [
        ("Helvetica.afm", "Helvetica-Oblique.afm"),
        ("Helvetica-Bold.afm", "Helvetica-BoldOblique.afm"),
    ] {
        let (Some(a), Some(b)) = (afm(&dir, upright), afm(&dir, oblique)) else {
            continue;
        };
        assert!(a.len() > 200);
        assert_eq!(a, b, "{upright} and {oblique} list the same widths");
    }
}

// REQ: FOLIO-REQ-116
#[test]
fn the_oblique_faces_measure_like_the_upright_faces_and_have_their_own_names() {
    for (upright, oblique, name) in [
        (
            Std14::Helvetica,
            Std14::HelveticaOblique,
            "Helvetica-Oblique",
        ),
        (
            Std14::HelveticaBold,
            Std14::HelveticaBoldOblique,
            "Helvetica-BoldOblique",
        ),
    ] {
        assert_eq!(oblique.base_font(), name);
        assert_ne!(upright, oblique);
        for cp in 0..=0x2122_u32 {
            if let Some(c) = char::from_u32(cp) {
                assert_eq!(upright.width(c), oblique.width(c), "U+{cp:04X}");
                assert_eq!(upright.advance(c), oblique.advance(c), "U+{cp:04X}");
            }
        }
        assert_eq!(
            upright.text_units("Total assets"),
            oblique.text_units("Total assets")
        );
    }
}

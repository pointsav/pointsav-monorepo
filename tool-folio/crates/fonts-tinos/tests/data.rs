// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The vendored Tinos faces (task F4.6): bytes equal the pinned hashes, every face parses and
//! may be embedded and subset, the licence and substitution data are present.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use tool_folio_codec::sha256_hex;
use tool_folio_core::Limits;
use tool_folio_font::{check_embedding, Font};
use tool_folio_fonts_tinos as tinos;

// REQ: FOLIO-REQ-108
#[test]
fn embedded_bytes_equal_the_pinned_hashes() {
    let pinned = [
        (
            tinos::Face::Regular,
            "1061395ac6775f3cea27dc9ef3d7a3b9cc34c2b4a2d97aa649411294d5165990",
        ),
        (
            tinos::Face::Bold,
            "6a0afe87068ba5ddeb6a9bb7b9d0dc41666966c044767df69de3efb7e33f5af8",
        ),
        (
            tinos::Face::Italic,
            "751c979043c9641dad389ab9c680c2c9ffb0a0c7352153f48b9ebd958e8963d8",
        ),
        (
            tinos::Face::BoldItalic,
            "52c4d87a988eb1f1c25e1fcb97970d456a2fb252e0fa2116e2b4bb33e7824bda",
        ),
    ];
    assert_eq!(tinos::FACES.len(), pinned.len());
    for (face, hash) in pinned {
        assert_eq!(sha256_hex(tinos::bytes(face)), hash, "{face:?}");
        assert_eq!(tinos::sha256_hex(face), hash, "{face:?}");
    }
    assert_eq!(
        sha256_hex(tinos::LICENSE_TEXT.as_bytes()),
        "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30"
    );
    assert!(tinos::LICENSE_TEXT.contains("Apache License"));
}

// REQ: FOLIO-REQ-108
#[test]
fn every_face_parses_and_may_be_embedded_and_subset() {
    for face in tinos::FACES {
        let f = Font::parse(tinos::bytes(face), &Limits::default()).unwrap();
        assert_eq!(f.units_per_em(), 2048, "{face:?}");
        assert_eq!(f.num_glyphs(), 2573, "{face:?}");
        assert_eq!(f.fs_type(), Some(0), "{face:?}");
        check_embedding(&f, true).unwrap();
        assert_eq!(
            f.postscript_name().as_deref(),
            Some(tinos::postscript_name(face))
        );
        for c in ['A', 'z', '\u{e9}', '\u{20ac}', '\u{201c}', ' '] {
            assert!(f.glyph_for(c).is_some(), "{face:?} {c:?}");
        }
    }
}

// REQ: FOLIO-REQ-111
#[test]
fn the_substitution_rule_is_recorded_as_data() {
    assert_eq!(tinos::FAMILY_NAME, "Tinos");
    assert_eq!(tinos::SUBSTITUTE_FOR, "Times New Roman");
    assert_eq!(tinos::LICENSE_SPDX, "Apache-2.0");
    assert_eq!(tinos::VERSION, "1.23");
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! tool-folio-fonts-tinos (L2): the vendored Tinos faces (task F4.6).
//!
//! Tinos 1.23 (Steve Matteson, Apache-2.0) is the bundled serif face, a stand-in designed to
//! have the same advance widths as Times New Roman. The four TrueType files sit in `fonts/`
//! unmodified; `PROVENANCE.md` records their source, hashes and licence. This crate holds
//! bytes and constants only; parsing is `tool-folio-font`'s job and the choice of face for a
//! document is layout's.
//!
//! Substitution rule (data, so every writer reads one place): a PDF embeds [`FAMILY_NAME`]
//! for the serif role, while a DOCX document names [`SUBSTITUTE_FOR`] (the DOCX writer does so
//! in `render_docx_themed`; see requirements FOLIO-REQ-111 and FOLIO-REQ-120).

#![forbid(unsafe_code)]

/// Family name of the bundled face.
pub const FAMILY_NAME: &str = "Tinos";

/// The font Tinos stands in for: the name a DOCX writer gives to the serif role.
pub const SUBSTITUTE_FOR: &str = "Times New Roman";

/// Font file version of the vendored faces.
pub const VERSION: &str = "1.23";

/// Licence of the vendored faces (SPDX identifier).
pub const LICENSE_SPDX: &str = "Apache-2.0";

/// Copyright line from the font name table.
pub const COPYRIGHT: &str = "Digitized data copyright (c) 2010-2012 Google Corporation.";

/// Text of the licence, as shipped upstream.
pub const LICENSE_TEXT: &str = include_str!("../fonts/LICENSE-Apache-2.0.txt");

/// One of the four vendored faces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Face {
    /// Tinos Regular.
    Regular,
    /// Tinos Bold.
    Bold,
    /// Tinos Italic.
    Italic,
    /// Tinos Bold Italic.
    BoldItalic,
}

/// All faces, in a fixed order.
pub const FACES: [Face; 4] = [Face::Regular, Face::Bold, Face::Italic, Face::BoldItalic];

static REGULAR: &[u8] = include_bytes!("../fonts/Tinos-Regular.ttf");
static BOLD: &[u8] = include_bytes!("../fonts/Tinos-Bold.ttf");
static ITALIC: &[u8] = include_bytes!("../fonts/Tinos-Italic.ttf");
static BOLD_ITALIC: &[u8] = include_bytes!("../fonts/Tinos-BoldItalic.ttf");

/// SHA-256 of Tinos-Regular.ttf, lower-case hex.
pub const SHA256_REGULAR: &str = "1061395ac6775f3cea27dc9ef3d7a3b9cc34c2b4a2d97aa649411294d5165990";
/// SHA-256 of Tinos-Bold.ttf, lower-case hex.
pub const SHA256_BOLD: &str = "6a0afe87068ba5ddeb6a9bb7b9d0dc41666966c044767df69de3efb7e33f5af8";
/// SHA-256 of Tinos-Italic.ttf, lower-case hex.
pub const SHA256_ITALIC: &str = "751c979043c9641dad389ab9c680c2c9ffb0a0c7352153f48b9ebd958e8963d8";
/// SHA-256 of Tinos-BoldItalic.ttf, lower-case hex.
pub const SHA256_BOLD_ITALIC: &str =
    "52c4d87a988eb1f1c25e1fcb97970d456a2fb252e0fa2116e2b4bb33e7824bda";

/// The TrueType file of `face`.
#[must_use]
pub fn bytes(face: Face) -> &'static [u8] {
    match face {
        Face::Regular => REGULAR,
        Face::Bold => BOLD,
        Face::Italic => ITALIC,
        Face::BoldItalic => BOLD_ITALIC,
    }
}

/// The pinned SHA-256 (lower-case hex) of the file of `face`.
#[must_use]
pub fn sha256_hex(face: Face) -> &'static str {
    match face {
        Face::Regular => SHA256_REGULAR,
        Face::Bold => SHA256_BOLD,
        Face::Italic => SHA256_ITALIC,
        Face::BoldItalic => SHA256_BOLD_ITALIC,
    }
}

/// The PostScript name of `face`, as in the font's name table.
#[must_use]
pub fn postscript_name(face: Face) -> &'static str {
    match face {
        Face::Regular => "Tinos-Regular",
        Face::Bold => "Tinos-Bold",
        Face::Italic => "Tinos-Italic",
        Face::BoldItalic => "Tinos-BoldItalic",
    }
}

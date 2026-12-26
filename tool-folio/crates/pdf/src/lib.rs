// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! tool-folio-pdf (L4): a deterministic, low-level PDF writer (tasks F5.2 to F5.4).
//!
//! The crate writes PDF 1.7 with a classic cross-reference table and uncompressed streams (no
//! compression option is offered: the codec crate has no deflate encoder). It covers the
//! standard Helvetica fonts, embedded TrueType subsets (`Type0` / `Identity-H` /
//! `CIDFontType2` with a `ToUnicode` map), link annotations, named destinations and bookmarks.
//! Page layout is not its job: a caller positions every glyph and line through [`Content`], or
//! uses [`render_pdf`], which lays a document out with `tool-folio-layout` and writes it.
//!
//! Images (PNG and JPEG) are image `XObject`s: see the `image` module for what is passed through,
//! what is decoded and what is not supported.
//!
//! [`render_pdf`] writes tagged PDF by default (`RenderOptions::tagged`): marked content for every
//! text item, artifacts for everything else, and a structure tree (`structure` module for the
//! mapping) with the parent tree and the link annotations tied to it.
//!
//! `RenderOptions::pdfa` (or `PdfDoc::set_pdfa`) writes PDF/A-2b or PDF/A-3b structure (task F5.7;
//! the `pdfa`, `xmp` and `icc` modules): an XMP metadata stream, an sRGB output intent whose ICC
//! v2.1 profile is generated in code, a modify date, print-flagged link annotations. The writer
//! refuses what it cannot make conforming: a standard-14 font that a page draws with
//! (`Unsupported`: supply TrueType faces), `DeviceCMYK` colour (`Unsupported`: the only output
//! intent is RGB), a structure type that is not a standard one, text XML cannot carry, and any
//! string over 32767 or name over 127 bytes. `RenderOptions::pdfua` (opt-in) adds the checks the
//! writer can make for PDF/UA (title, language, heading levels, table header rows) and, with
//! PDF/A, the PDF/UA-1 identification. `A3b` differs from `A2b` only in the XMP part number, as
//! no files are embedded. The rules checked are listed in `assurance/REQUIREMENTS.md` (REQ-085 to
//! REQ-092); no PDF/A or PDF/UA validator was run, so no conformance is claimed. Without `pdfa`
//! the output is byte-for-byte what it was.
//!
//! Output is a pure function of the document: nothing reads a clock or the environment, and the
//! trailer `/ID` is a SHA-256 of the file body (a checksum against accidental damage, not authentication: the merge
//! relies on its structural checks, not on the `/ID`).
//!
//! ```text
//! let mut doc = PdfDoc::new(Limits::default());
//! let f = doc.add_std14(Std14::Helvetica);
//! let run = doc.encode_text(f, "Hello", TextPolicy::Reject)?;
//! let mut c = Content::new();
//! c.text(Emu::from_points(12)?, Emu::from_points(72)?, Emu::from_points(700)?, &run)?;
//! doc.add_page(Emu::from_points(612)?, Emu::from_points(792)?, &c, vec![])?;
//! let bytes = doc.build()?;
//! ```

#![forbid(unsafe_code)]

mod binder;
mod content;
mod doc;
mod embed;
mod icc;
mod image;
mod merge;
mod nav;
mod objects;
mod pdfa;
mod reader;
mod render;
mod scan;
mod serialize;
mod stamp;
mod structure;
mod syntax;
mod tags;
mod text;
mod trees;
mod xmp;

pub use binder::{
    assemble_binder, ActiveRow, Binder, BinderOptions, BinderSection, IndexPlacement, IndexStyle,
    IndexTarget, OutlineTarget, SlipEntry, SlipKind, SlipStyle, SlipTarget,
};
pub use content::{ArtifactKind, Content};
pub use doc::PdfDoc;
pub use image::ImageId;
pub use merge::{merge_pdfs, MergeOptions, MergePart};
pub use nav::{Bookmark, Dest, Info, Link, LinkTarget, Rect};
pub use pdfa::PdfA;
pub use render::{bad_links, render_pdf, render_tree, BadLink, RenderOptions};
pub use tags::{Attr, ListNumbering, StructElem, StructKid, TableAttrs, TableScope};
pub use text::{FontId, TextPolicy, TextRun};

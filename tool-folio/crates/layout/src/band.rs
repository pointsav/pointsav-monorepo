// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The coloured tab edge (REQ-175): each page of a section with an `edge_band` gets the band as a
//! filled rectangle against the edge its side and its position in the file choose.

use crate::tree::PageTree;
use tool_folio_core::{FolioError, Result};
use tool_folio_draw::{edge_strip, Edge};
use tool_folio_ir::{EdgeSide, Section};

/// The edge a band of `side` is on for the page at zero-based index `index` in the file: the outer
/// edge is the right one on an even index (the first, third, ... page: a recto) and the left one
/// on an odd index (a verso).
pub(crate) fn edge_for(side: EdgeSide, index: usize) -> Edge {
    let recto = index.is_multiple_of(2);
    match side {
        EdgeSide::Right => Edge::Right,
        EdgeSide::Outer if recto => Edge::Right,
        EdgeSide::Left | EdgeSide::Outer => Edge::Left,
    }
}

/// Set `Page::edge_band` on every page whose section has a band. Pages of other sections keep
/// `None`.
pub(crate) fn resolve(tree: &mut PageTree, sections: &[Section]) -> Result<()> {
    for (i, page) in tree.pages.iter_mut().enumerate() {
        let section = sections.get(page.section).ok_or(FolioError::Invalid(
            "page refers to a section the document does not hold",
        ))?;
        let Some(b) = section.edge_band else {
            continue;
        };
        page.edge_band = Some(edge_strip(
            (page.width, page.height),
            edge_for(b.side, i),
            (b.width, b.top, b.height),
            b.ink,
        )?);
    }
    Ok(())
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! tool-folio-layout (L3): IR to `PageTree` (task F5.1).
//!
//! [`layout`] turns a flow [`Document`](tool_folio_ir::Document) into pages of positioned
//! draw items that a PDF backend can feed straight into a content stream (see [`tree`
//! coordinates](PageTree)). Scope of v1: paragraphs, headings, bulleted and numbered lists,
//! tables (rows move whole between pages, leading header rows repeat, a row taller than a page
//! is cut by line), per-section page size and margins, headers and footers, page-number and
//! page-count fields, widow and orphan control, keep-with-next for headings, hyperlinks and
//! named destinations, and block-level images (see `Image` in the IR: scaled down to the content
//! width, never enlarged, never split, scaled to the page body when taller than it). Not
//! supported: inline images, captions, floats, footnotes, columns, a table of contents,
//! kerning and ligatures, bidirectional text, small capitals.
//!
//! Formatting (F5.10): a role's italic, underline and family choose the face (four faces per
//! family in [`Fonts`]); a paragraph is aligned left, right, centred or justified (every line but
//! the last, and any line ended by a forced break, ends exactly on the right margin: the slack
//! is shared in whole EMU over the gaps between words), indented, set at a fixed leading and
//! spaced as its role says; a `Spacer` block adds its height; a table row with a role gets its
//! rules (a single rule above a subtotal, a single above and a double below a total, over the
//! columns from `rules_from_col`) as `ItemKind::Line` items, and a cell its indent.
//!
//! Tabs (REQ-240 to 246): in the first line of a left or justified paragraph whose role hangs its
//! first line, a tab advances to the left indent, or once past it to the next 36 point stop from
//! the left margin (never past the right edge); only the text after the last such tab of a
//! justified line is stretched. Every other tab is a space.
//!
//! Paragraph boxes (F5.12): a paragraph with a boxed role is drawn inside a stroked rectangle (an artifact item,
//! never a fill) whose weight and colour are the theme's table rule (`Theme::para_box`); the text is inset by the
//! rule and four points of clear space, the padding is part of the height pagination fits, paragraphs of a boxed
//! role that follow one another share one box, and a box cut by a page break is one closed rectangle per page.
//! Margins can differ per side (`Section::margins`): the text area is the page less each side's margin.
//!
//! Tab edge (REQ-174, REQ-175): a section's `edge_band` becomes `Page::edge_band` on each of its pages, a filled
//! rectangle (`tool_folio_draw::FillRect`) against the right or left page edge, or the outer edge (right on the
//! first, third, ... page of the file, left on the others). It is not an item, so the item list, the structure and
//! a document without a band are as they were.
//!
//! Fields are resolved in passes: the first pass assumes one page, counts the pages, and a
//! further pass runs with that count until it matches (at most eight passes). A document that
//! has no page-count field needs one pass. A page-number field in the body reserves the width
//! of as many of the widest digit as the page count has digits, as one unbreakable unit, and is
//! then replaced by the real number with its real width, the rest of the line moving to follow.
//!
//! Parts and page references (F7.3): a part is the run of pages from the first section, or from a
//! section with `restart_page_numbers`, up to the next such section. A `PartPages` field shows the
//! page count of its own part and an `Inline::PageRef` the page label of the page its anchor is on,
//! both as the previous pass found them (1 and 0 before the first count), so a document that uses
//! either needs at least two passes; the passes go on until neither changes. A page reference to
//! an anchor that no pass places is `Invalid`. A found page reference also carries a link to its anchor (a `LinkAnnot` over the label, role `Link`, same text and width), which the PDF backend writes as an internal link. A document that uses neither lays out as before.
//!
//! Table of contents: `Block::Field(FieldKind::Toc)` in a section body lists every heading of the
//! document body (the IR field has no level range) with its page number, found by the same
//! repeated passes (the entries of one pass are laid out in the next, until they no longer
//! change). Each entry is an indented title, a dot leader and the page number at the right edge,
//! linked to a named destination `folio-toc-<section>-<block>` that the heading receives when
//! the document has a table of contents. Entries carry the node `[section, 0, block, entry]`:
//! title and number have role `Link`, the leader `Artifact`. A document without headings gets
//! no output from the field. A heading with no visible text (empty, only spaces or only anchors)
//! is neither listed, bookmarked nor given a destination; a heading made only of links is listed.
//! Anchors named `folio-toc-...` are reserved and rejected. Headings in headers and footers are
//! not listed, and a table of
//! contents inside a paragraph, header or footer is `Unsupported`. The page number shown is the
//! page label.
//!
//! Page breaks and sections: a page break takes effect only when content follows it in the same
//! section, so a trailing break never leaves a blank page. A section with no placed content
//! produces no page (its header and footer alone do not make one); if no section has content the
//! document still gets one blank page, that of the last section. Page numbering continues across
//! a dropped section.
//!
//! Keep-with-next: a chain of flagged blocks together with the first unit of the block after it
//! (its first line, or all of it when it cannot split) moves to a new page as a whole whenever
//! the rest of the chain would not fit the space left but would fit a page; when even the rest
//! of the chain is taller than a page, each block is only kept with the start of its successor.
//! Table header rows repeat on continuation pages (the items are marked `repeated`), except
//! where they would take over half the page or where the next row fits a page by itself but not
//! beside them. Table columns are equal unless the table has column specs: then each column has
//! the width `tool_folio_ir::column_edges` resolves (percent, fixed or automatic) and cell text
//! is aligned left, right or centred inside its cell (the cell's own alignment, else its column's,
//! else the content's). Anchors in headers and footers are not recorded (a link to one is an error).
//!
//! Every item carries the [`NodeId`] of the IR node it came from and a [`StructRole`], so tagged
//! PDF can be added without redesign. Output is a pure function of the document, fonts, theme
//! and options: all lengths are integer EMU with checked arithmetic and no float is used.

#![forbid(unsafe_code)]

mod band;
mod block;
mod boxes;
mod ctx;
mod dump;
mod features;
mod flow;
mod fonts;
mod headings;
mod inline;
mod table;
mod text;
mod theme;
mod toc;
mod tree;

pub use ctx::Options;
pub use dump::dump;
pub use features::{check_target_themed, theme_features};
pub use fonts::{Face, FaceSet, Fonts};
pub use headings::{headings, HeadingRef};
pub use theme::{
    ChromeRules, ParaBoxStyle, ParaStyle, RoleStyle, TableRules, Theme, BOX_PADDING_POINTS,
};
pub use tool_folio_draw::FillRect;
pub use tree::{
    Area, BlockInfo, BlockKind, BoxRect, Family, FontSlot, ImageItem, ImageSource, Item, ItemKind,
    LineItem, LinkAnnot, LinkTarget, NamedDest, NodeId, Page, PageTree, RectItem, StructRole,
    TableInfo, TextItem,
};

use block::{blocks_to_blks, BlockCx};
use ctx::{Ctx, Found, ImageInfos};
use flow::Flow;
use headings::toc_entries;
use tool_folio_core::{FolioError, Result};
use tool_folio_ir::{validate, Block, Body, Document, FieldKind, Section};

/// Most passes of the fixed point over page counts and table-of-contents entries.
const MAX_PASSES: u32 = 8;

/// Lay out a flow document.
///
/// # Errors
/// Whatever `validate` reports for the document; `Unsupported` for a workbook body, images in headers and footers, a
/// table of contents field inside a paragraph or in a header or footer, a character the font lacks (under `MissingGlyph::Reject`) or a
/// glyph or row that cannot fit the page; `Invalid` for a bad theme, an unknown anchor target,
/// a duplicate anchor, a page reference to an anchor that is never placed or a header and footer that leave no room; `Limit` for more pages than
/// `max_zip_entries`, more items than `max_cells`, or page-count fields that do not settle.
pub fn layout(
    doc: &Document,
    fonts: &Fonts<'_>,
    theme: &Theme,
    opts: &Options,
) -> Result<PageTree> {
    validate(doc, &opts.limits)?;
    theme.check()?;
    let Body::Flow(sections) = &doc.body else {
        return Err(FolioError::Unsupported("a workbook has no page layout"));
    };
    if opts.limits.max_zip_entries() == 0 {
        return Err(FolioError::Limit("pages"));
    }
    let toc_on = sections.iter().any(|s| {
        s.blocks
            .iter()
            .any(|b| matches!(b, Block::Field(FieldKind::Toc)))
    });
    let infos = ImageInfos::default();
    let parts = part_index(sections);
    let start = (1_u32, Vec::new(), Found::default());
    fixed_point(MAX_PASSES, start, |(assumed, toc, found)| {
        let ctx = Ctx::new(
            fonts,
            theme,
            opts,
            (*assumed, toc, toc_on),
            &infos,
            (&parts, found),
        );
        let tree = pass(&ctx, sections)?;
        let count = u32::try_from(tree.pages.len()).unwrap_or(u32::MAX);
        let digits = |n: u32| n.to_string().len();
        let count_ok = !ctx.used_num_pages() || count == *assumed;
        let width_ok = !ctx.used_page_field() || digits(count) <= digits(*assumed);
        let entries = if toc_on {
            toc_entries(&tree)
        } else {
            Vec::new()
        };
        let now = if ctx.used_found() {
            found_in(&tree, &parts)
        } else {
            Found::default()
        };
        let settled = count_ok && width_ok && entries == *toc && now == *found;
        if settled && ctx.missing_ref() {
            return Err(FolioError::Invalid("page reference to unknown anchor"));
        }
        Ok((tree, (count, entries, now), settled))
    })
}

/// The part of each section: part 0 from the first section, a new part at every later section
/// with `restart_page_numbers`. A section without blocks never starts a part: it lays out no
/// page of its own (and so does not restart the page labels either), so a part counted from it
/// would show "Page 3 of 2".
fn part_index(sections: &[Section]) -> Vec<usize> {
    let mut part = 0_usize;
    let mut out = Vec::with_capacity(sections.len());
    for (i, s) in sections.iter().enumerate() {
        if i > 0 && s.starts_part() {
            part = part.saturating_add(1);
        }
        out.push(part);
    }
    out
}

/// The page count of every part and the page label of every body anchor in a finished tree.
fn found_in(tree: &PageTree, parts: &[usize]) -> Found {
    let mut part_pages = vec![0_u32; parts.last().map_or(0, |p| p.saturating_add(1))];
    for page in &tree.pages {
        if let Some(n) = parts.get(page.section).and_then(|p| part_pages.get_mut(*p)) {
            *n = n.saturating_add(1);
        }
    }
    let anchors = tree
        .dests
        .iter()
        .filter_map(|d| Some((d.name.clone(), tree.pages.get(d.page)?.label)))
        .collect();
    Found {
        part_pages,
        anchors,
    }
}

/// Run `step` from `state` until it reports a settled result, at most `max` times. `step`
/// returns its result, the state for the next round and whether the result is consistent with
/// the state it was given.
///
/// # Errors
/// The first error of `step`, or `Limit` when no round settles.
fn fixed_point<S, T>(
    max: u32,
    mut state: S,
    mut step: impl FnMut(&S) -> Result<(T, S, bool)>,
) -> Result<T> {
    for _ in 0..max {
        let (out, next, settled) = step(&state)?;
        if settled {
            return Ok(out);
        }
        state = next;
    }
    Err(FolioError::Limit(
        "page count and contents fields did not settle",
    ))
}

/// One full layout of every section.
fn pass(ctx: &Ctx<'_>, sections: &[Section]) -> Result<PageTree> {
    let Some(first) = sections.first() else {
        return Err(FolioError::Invalid("flow body has no sections"));
    };
    let mut flow = Flow::new(ctx, 0, first)?;
    for (i, section) in sections.iter().enumerate() {
        if i > 0 {
            flow.begin_section(i, section)?;
        }
        let bc = BlockCx {
            ctx,
            area: Area::Body,
            label: None,
            width: flow.content_width(),
        };
        let mut blks = blocks_to_blks(&bc, i, &section.blocks)?;
        flow.place_all(&mut blks)?;
    }
    let mut tree = flow.finish()?;
    band::resolve(&mut tree, sections)?;
    Ok(tree)
}

#[cfg(test)]
mod tests {
    use super::{fixed_point, part_index};
    use tool_folio_core::{Emu, FolioError};
    use tool_folio_ir::{PageSetup, Section};

    // REQ: FOLIO-REQ-168
    #[test]
    fn a_part_starts_at_the_first_section_and_at_every_restart() {
        let page = PageSetup {
            width: Emu::from_raw(100),
            height: Emu::from_raw(100),
            margin: Emu::ZERO,
        };
        let restarts = [true, false, true, true, false];
        let sections: Vec<Section> = restarts
            .iter()
            .map(|r| Section {
                restart_page_numbers: *r,
                ..Section::new(
                    page,
                    vec![tool_folio_ir::Block::Break(tool_folio_ir::BreakKind::Page)],
                )
            })
            .collect();
        assert_eq!(part_index(&sections), [0, 0, 1, 2, 2]);
        // A section without blocks starts no part, whatever it asks for.
        let mut with_empty = sections.clone();
        with_empty[2].blocks.clear();
        assert_eq!(part_index(&with_empty), [0, 0, 0, 1, 1]);
        assert_eq!(part_index(&[]), Vec::<usize>::new());
    }

    // REQ: FOLIO-REQ-058
    #[test]
    fn the_fixed_point_stops_when_settled_and_fails_when_it_never_does() {
        let mut rounds = 0_u32;
        let r = fixed_point(8, 0_u32, |s| {
            rounds += 1;
            Ok((*s, s + 1, *s == 3))
        });
        assert_eq!((r, rounds), (Ok(3), 4));
        let mut rounds = 0_u32;
        let r: Result<u32, FolioError> = fixed_point(8, 0_u32, |s| {
            rounds += 1;
            Ok((*s, s + 1, false))
        });
        assert_eq!(
            r,
            Err(FolioError::Limit(
                "page count and contents fields did not settle"
            ))
        );
        assert_eq!(rounds, 8, "never more than the cap");
        let r = fixed_point(8, 0_u32, |s| {
            if *s == 2 {
                Err(FolioError::Invalid("boom"))
            } else {
                Ok(((), s + 1, false))
            }
        });
        assert_eq!(r, Err(FolioError::Invalid("boom")));
    }
}

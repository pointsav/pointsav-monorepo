// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Layout options, the per-pass context and the internal fragment types.

use crate::boxes::BoxSpec;
use crate::fonts::Fonts;
use crate::headings::TocEntry;
use crate::theme::Theme;
use crate::tree::{ImageSource, Item, LinkAnnot};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use tool_folio_core::{Emu, FolioError, Limits, Result};
use tool_folio_font::MissingGlyph;
use tool_folio_ir::{image_info, Image, ImageFormat, ImageInfo};

/// Caller options.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Resource limits. Pages are capped at `max_zip_entries` (the PDF writer's page cap), draw
    /// items and table cells at `max_cells`.
    pub limits: Limits,
    /// What to do with a character the font cannot draw.
    pub missing_glyph: MissingGlyph,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            limits: Limits::default(),
            missing_glyph: MissingGlyph::Reject,
        }
    }
}

/// Header facts of the images of one layout run, keyed by where the file's bytes sit in the
/// document (address and length: the document is borrowed for the whole run, so two images never
/// share a key). The key only selects a cache entry; it never reaches the output.
pub(crate) type ImageInfos = RefCell<BTreeMap<(usize, usize), ImageInfo>>;

/// What one pass found that fields of the next pass show: the page count of each part and the page
/// label of each named anchor. Empty until a pass has used a part-total field or a page reference.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Found {
    /// Pages of each part, by part index.
    pub(crate) part_pages: Vec<u32>,
    /// The page label of the page each body anchor is on.
    pub(crate) anchors: BTreeMap<String, u32>,
}

/// Everything one layout pass reads, plus the counters it updates.
pub(crate) struct Ctx<'a> {
    pub(crate) fonts: &'a Fonts<'a>,
    pub(crate) theme: &'a Theme,
    pub(crate) opts: &'a Options,
    /// The page count assumed for `NumPages` fields in this pass.
    pub(crate) num_pages: u32,
    /// Table-of-contents entries as the previous pass found them.
    pub(crate) toc: &'a [TocEntry],
    /// The document has a table of contents, so headings get named destinations.
    pub(crate) toc_on: bool,
    /// The part of each section (by section index): a part starts at the first section and at
    /// every section that restarts its page numbers.
    pub(crate) parts: &'a [usize],
    /// Part totals and anchor pages as the previous pass found them.
    pub(crate) found: &'a Found,
    used_num_pages: Cell<bool>,
    used_found: Cell<bool>,
    missing_ref: Cell<bool>,
    used_page_field: Cell<bool>,
    substituted: Cell<usize>,
    fallbacks: Cell<usize>,
    items: Cell<usize>,
    chars: Cell<usize>,
    lines: Cell<usize>,
    image_infos: &'a ImageInfos,
    images: RefCell<Vec<ImageSource>>,
    image_index: RefCell<BTreeMap<[u8; 32], usize>>,
    image_bytes: Cell<usize>,
}

/// Characters of text one unit of the `max_cells` limit stands for. Text and wrapped lines are
/// charged before they are built, so a huge paragraph fails fast under a small limit.
const CHARS_PER_NODE: usize = 256;

impl<'a> Ctx<'a> {
    pub(crate) fn new(
        fonts: &'a Fonts<'a>,
        theme: &'a Theme,
        opts: &'a Options,
        (num_pages, toc, toc_on): (u32, &'a [TocEntry], bool),
        image_infos: &'a ImageInfos,
        (parts, found): (&'a [usize], &'a Found),
    ) -> Self {
        Self {
            fonts,
            theme,
            opts,
            num_pages,
            toc,
            toc_on,
            parts,
            found,
            used_num_pages: Cell::new(false),
            used_found: Cell::new(false),
            missing_ref: Cell::new(false),
            used_page_field: Cell::new(false),
            substituted: Cell::new(0),
            fallbacks: Cell::new(0),
            items: Cell::new(0),
            chars: Cell::new(0),
            lines: Cell::new(0),
            image_infos,
            images: RefCell::new(Vec::new()),
            image_index: RefCell::new(BTreeMap::new()),
            image_bytes: Cell::new(0),
        }
    }

    pub(crate) fn mark_num_pages(&self) {
        self.used_num_pages.set(true);
    }

    pub(crate) fn used_num_pages(&self) -> bool {
        self.used_num_pages.get()
    }

    /// The page count of the part that section `section` belongs to, as the previous pass found it
    /// (1 before any pass has counted).
    pub(crate) fn part_pages(&self, section: usize) -> u32 {
        self.used_found.set(true);
        self.parts
            .get(section)
            .and_then(|p| self.found.part_pages.get(*p))
            .copied()
            .unwrap_or(1)
    }

    /// The page label of the anchor `name` as the previous pass found it; `None` (and noted) when
    /// that pass did not place it.
    pub(crate) fn anchor_page(&self, name: &str) -> Option<u32> {
        self.used_found.set(true);
        let label = self.found.anchors.get(name).copied();
        if label.is_none() {
            self.missing_ref.set(true);
        }
        label
    }

    /// A part-total field or a page reference was laid out in this pass.
    pub(crate) fn used_found(&self) -> bool {
        self.used_found.get()
    }

    /// A page reference named an anchor the previous pass did not place.
    pub(crate) fn missing_ref(&self) -> bool {
        self.missing_ref.get()
    }

    pub(crate) fn mark_page_field(&self) {
        self.used_page_field.set(true);
    }

    pub(crate) fn used_page_field(&self) -> bool {
        self.used_page_field.get()
    }

    /// Count `n` characters drawn with a substitute width (once per drawn occurrence).
    pub(crate) fn count_substitutes(&self, n: usize) {
        self.substituted
            .set(self.substituted.get().saturating_add(n));
    }

    /// Count `n` text items drawn with a fallback face.
    pub(crate) fn count_fallbacks(&self, n: usize) {
        self.fallbacks.set(self.fallbacks.get().saturating_add(n));
    }

    pub(crate) fn fallback_faces(&self) -> usize {
        self.fallbacks.get()
    }

    pub(crate) fn substituted(&self) -> usize {
        self.substituted.get()
    }

    /// Account for `n` new draw items.
    pub(crate) fn charge(&self, n: usize) -> Result<()> {
        let total = self.items.get().saturating_add(n);
        if total > self.opts.limits.max_cells() {
            return Err(FolioError::Limit("layout items"));
        }
        self.items.set(total);
        Ok(())
    }

    /// Account for `n` characters about to be measured.
    pub(crate) fn charge_chars(&self, n: usize) -> Result<()> {
        let total = self.chars.get().saturating_add(n);
        let cap = self.opts.limits.max_cells().saturating_mul(CHARS_PER_NODE);
        if total > cap {
            return Err(FolioError::Limit("text size"));
        }
        self.chars.set(total);
        Ok(())
    }

    /// Account for one wrapped line.
    pub(crate) fn charge_line(&self) -> Result<()> {
        let total = self.lines.get().saturating_add(1);
        if total > self.opts.limits.max_cells() {
            return Err(FolioError::Limit("layout lines"));
        }
        self.lines.set(total);
        Ok(())
    }

    /// The facts of an image's header, read (and the file hashed) once per layout run however
    /// many passes ask.
    pub(crate) fn image_info(&self, img: &Image) -> Result<ImageInfo> {
        let key = (img.data.as_ptr().addr(), img.data.len());
        if let Some(info) = self.image_infos.borrow().get(&key) {
            return Ok(*info);
        }
        let info = image_info(img, &self.opts.limits)?;
        self.image_infos.borrow_mut().insert(key, info);
        Ok(info)
    }

    /// Register an image file and return its index; equal files (by hash) share one entry.
    pub(crate) fn image_source(
        &self,
        hash: [u8; 32],
        format: ImageFormat,
        data: &[u8],
    ) -> Result<usize> {
        if let Some(i) = self.image_index.borrow().get(&hash) {
            return Ok(*i);
        }
        let n = self.images.borrow().len();
        if n >= self.opts.limits.max_zip_entries() {
            return Err(FolioError::Limit("images"));
        }
        let total = self.image_bytes.get().saturating_add(data.len());
        if total > self.opts.limits.max_total_bytes() {
            return Err(FolioError::Limit("image bytes"));
        }
        self.image_bytes.set(total);
        self.images.borrow_mut().push(ImageSource {
            hash,
            format,
            data: data.to_vec(),
        });
        self.image_index.borrow_mut().insert(hash, n);
        Ok(n)
    }

    /// The registered images, in order of first use.
    pub(crate) fn take_images(&self) -> Vec<ImageSource> {
        self.images.take()
    }

    /// Most pages a tree may hold.
    pub(crate) fn max_pages(&self) -> usize {
        self.opts.limits.max_zip_entries()
    }
}

/// A named anchor inside a fragment: `x` from the content-box left, `y` from the fragment top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RelDest {
    pub(crate) name: String,
    pub(crate) x: Emu,
    pub(crate) y: Emu,
}

/// The unit pagination moves: a line, or a table row (or a slice of one). Items use fragment
/// coordinates: x from the content-box left, y downwards from the fragment top, rectangles and
/// link rectangles anchored at their top edge, text at its baseline.
#[derive(Clone, Debug, Default)]
pub(crate) struct Frag {
    pub(crate) height: Emu,
    /// Baseline of the first line, from the fragment top (for list markers).
    pub(crate) baseline: Emu,
    pub(crate) items: Vec<Item>,
    pub(crate) links: Vec<LinkAnnot>,
    pub(crate) dests: Vec<RelDest>,
    /// Indices into `items` of text to replace by the page number when placed.
    pub(crate) fields: Vec<usize>,
    /// Characters in `items` laid out with a substitute width.
    pub(crate) subst: usize,
    /// A table row that has not been turned into items yet (or the rest of one that was cut):
    /// the items are built from it when the fragment is placed.
    pub(crate) row: Option<crate::table::RowSrc>,
}

/// A block's worth of fragments plus its pagination rules.
#[derive(Clone, Debug, Default)]
pub(crate) struct Blk {
    pub(crate) before: Emu,
    pub(crate) after: Emu,
    pub(crate) frags: Vec<Frag>,
    pub(crate) keep_next: bool,
    pub(crate) keep_together: bool,
    pub(crate) page_break_before: bool,
    /// Fewest fragments that may stay at the end of a page.
    pub(crate) min_head: usize,
    /// Fewest fragments that may start the next page.
    pub(crate) min_tail: usize,
    /// Leading fragments repeated on each continuation page.
    pub(crate) repeat: usize,
    /// Set on the first `Blk` of a body block: what the block is (recorded when it is placed).
    pub(crate) block: Option<crate::tree::BlockInfo>,
    /// What the blocks merged into this one were (recorded after `block`, in order).
    pub(crate) also: Vec<crate::tree::BlockInfo>,
    /// The box drawn round the block (paragraphs of a boxed role, merged into one block per box).
    pub(crate) boxed: Option<BoxSpec>,
    /// The paragraphs merged into a box, each with its own widow and orphan minimums (empty for a block
    /// that is one paragraph, which uses `min_head` and `min_tail`).
    pub(crate) spans: Vec<ParaSpan>,
}

/// One paragraph of a merged box: its first fragment, how many fragments it has and its own widow and
/// orphan minimums.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ParaSpan {
    pub(crate) start: usize,
    pub(crate) len: usize,
    pub(crate) min_head: usize,
    pub(crate) min_tail: usize,
}

impl Blk {
    /// Height the box adds above and below the lines (nothing without a box).
    pub(crate) fn vpad(&self) -> Result<Emu> {
        self.boxed.map_or(Ok(Emu::ZERO), |b| b.inset.checked_mul(2))
    }

    /// The height of the whole block, the box's padding included.
    pub(crate) fn height(&self) -> Result<Emu> {
        sum_heights(self.frags.iter())?.checked_add(self.vpad()?)
    }

    /// True when the block may not be split across pages: it is kept together, or it has too
    /// few fragments to leave `min_head` on one page and `min_tail` on the next.
    pub(crate) fn unsplittable(&self) -> bool {
        let need = self.min_head.saturating_add(self.min_tail);
        self.keep_together || (need > 0 && self.frags.len() < need)
    }

    /// True when the block may be cut so that the first `at` fragments end a page: a cut inside a
    /// merged paragraph must leave at least that paragraph's `min_head` fragments before it and its
    /// `min_tail` after it (a cut between two paragraphs is always allowed).
    pub(crate) fn split_ok(&self, at: usize) -> bool {
        self.spans.iter().all(|p| {
            let end = p.start.saturating_add(p.len);
            at <= p.start
                || at >= end
                || (at.saturating_sub(p.start) >= p.min_head
                    && end.saturating_sub(at) >= p.min_tail)
        })
    }

    /// Height of the smallest part of the block that may end a page: all of it when it cannot
    /// be split, otherwise its first `min_head` (at least one) fragments, or for a merged box up to
    /// the first cut its paragraphs allow.
    pub(crate) fn first_unit(&self) -> Result<Emu> {
        let n = if self.unsplittable() {
            self.frags.len()
        } else if self.spans.is_empty() {
            self.min_head.max(1)
        } else {
            (1..=self.frags.len())
                .find(|at| self.split_ok(*at))
                .unwrap_or(self.frags.len())
        };
        sum_heights(self.frags.iter().take(n))?.checked_add(self.vpad()?)
    }
}

fn sum_heights<'a>(it: impl Iterator<Item = &'a Frag>) -> Result<Emu> {
    let mut h = Emu::ZERO;
    for f in it {
        h = h.checked_add(f.height)?;
    }
    Ok(h)
}

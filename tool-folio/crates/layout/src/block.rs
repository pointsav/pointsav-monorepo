// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! IR blocks to pagination blocks.

use crate::boxes::{merge_boxes, BoxSpec};
use crate::ctx::{Blk, Ctx, Frag, RelDest};
use crate::headings::toc_dest_name;
use crate::inline::{field_seg, segs_of, InlineCx};
use crate::table::{column_info, table_blk};
use crate::text::{layout_lines, Align, Geom};
use crate::theme::Style;
use crate::toc::toc_blks;
use crate::tree::{
    Area, BlockInfo, BlockKind, FontSlot, ImageItem, Item, ItemKind, LineItem, NodeId, StructRole,
    TableInfo, TextItem,
};
use tool_folio_core::{Emu, FolioError, Result};
use tool_folio_ir::{
    display_size, Align as IrAlign, Block, BreakKind, FieldKind, Heading, Image, List, Pagination,
    Para, RuleWeight, Slots,
};

/// What block conversion needs besides the block.
pub(crate) struct BlockCx<'a> {
    pub(crate) ctx: &'a Ctx<'a>,
    pub(crate) area: Area,
    /// The page number when known (headers and footers).
    pub(crate) label: Option<u32>,
    /// Width available to blocks.
    pub(crate) width: Emu,
}

impl BlockCx<'_> {
    fn role(&self, natural: StructRole) -> StructRole {
        match self.area {
            Area::Body => natural,
            Area::Header => StructRole::Header,
            Area::Footer => StructRole::Footer,
        }
    }

    pub(crate) fn base(&self) -> Style {
        let t = self.ctx.theme;
        Style {
            slot: t.body_slot(),
            size: if self.area == Area::Body {
                t.body_size
            } else {
                t.chrome_size
            },
            ink: t.text_ink,
            underline: false,
        }
    }

    fn inlines(&self, role: StructRole) -> InlineCx<'_> {
        InlineCx {
            ctx: self.ctx,
            role: self.role(role),
            label: self.label,
        }
    }
}

pub(crate) fn left(x0: Emu, width: Emu) -> Geom {
    Geom::new(x0, width, Align::Left)
}

fn text_align(a: IrAlign) -> Align {
    match a {
        IrAlign::Left => Align::Left,
        IrAlign::Right => Align::Right,
        IrAlign::Center => Align::Center,
        IrAlign::Justify => Align::Justify,
    }
}

/// Convert the blocks of one area of section `section`.
///
/// # Errors
/// `Unsupported` for images, a table of contents and page breaks in a header or footer; the
/// errors of text layout.
pub(crate) fn blocks_to_blks(
    bc: &BlockCx<'_>,
    section: usize,
    blocks: &[Block],
) -> Result<Vec<Blk>> {
    let mut out = Vec::new();
    for (bi, b) in blocks.iter().enumerate() {
        let node = NodeId::block(section, bc.area, bi);
        match b {
            Block::Para(p) => out.push(para_blk(bc, p, node)?),
            Block::Heading(h) => out.push(heading_blk(bc, h, node)?),
            Block::List(l) => list_blks(bc, l, node, &mut out)?,
            Block::Table(t) => {
                let blk = table_blk(
                    bc.ctx,
                    t,
                    node,
                    bc.width,
                    (bc.role(StructRole::TableCell), bc.base()),
                )?;
                if !blk.frags.is_empty() {
                    let (widths, aligns) = column_info(t, bc.width)?;
                    let kind = BlockKind::Table(TableInfo {
                        widths,
                        aligns,
                        header_rows: t.repeat_header_rows,
                        spans: t
                            .rows
                            .iter()
                            .map(|r| r.cells.iter().map(|c| c.span).collect())
                            .collect(),
                    });
                    out.push(Blk {
                        block: info(bc, node, kind),
                        ..blk
                    });
                }
            }
            Block::Field(FieldKind::Toc) if bc.area == Area::Body => {
                let mut blks = toc_blks(bc, node)?;
                if let Some(first) = blks.first_mut() {
                    first.block = info(bc, node, BlockKind::Toc);
                }
                out.extend(blks);
            }
            Block::Field(FieldKind::Toc) => {
                return Err(FolioError::Unsupported(
                    "table of contents in a header or footer",
                ));
            }
            Block::Field(k) => out.push(field_blk(bc, *k, node)?),
            Block::Break(k) => out.push(break_blk(bc, *k)?),
            Block::Spacer(h) => out.push(Blk {
                frags: vec![Frag {
                    height: *h,
                    ..Frag::default()
                }],
                ..Blk::default()
            }),
            Block::Image(img) => out.push(image_blk(bc, img, node)?),
            Block::Rule(w) => out.push(rule_blk(bc, *w, node)),
            Block::Slots(sl) => out.push(slots_blk(bc, sl, node)?),
        }
    }
    merge_boxes(out)
}

/// The block record for a body block (headers and footers are not recorded).
pub(crate) fn info(bc: &BlockCx<'_>, node: NodeId, kind: BlockKind) -> Option<BlockInfo> {
    (bc.area == Area::Body).then_some(BlockInfo { node, kind })
}

/// The smallest side an image may be drawn at: a thousandth of a point rounded up (13 EMU). A
/// smaller side would be written as zero and make the placement matrix singular.
pub(crate) const MIN_IMAGE_SIDE: i64 = 13;

/// An image block: one fragment holding the image at its display size, scaled down (aspect kept)
/// to the width of the content box. Taller than the page body: scaled to fit when placed.
fn image_blk(bc: &BlockCx<'_>, img: &Image, node: NodeId) -> Result<Blk> {
    if bc.area != Area::Body {
        return Err(FolioError::Unsupported("images in headers and footers"));
    }
    let meta = bc.ctx.image_info(img)?;
    let (mut w, mut h) = display_size(img, &meta)?;
    if w > bc.width {
        h = Emu::from_ratio(h.raw(), bc.width.raw(), w.raw())?;
        w = bc.width;
    }
    if w <= Emu::ZERO || h <= Emu::ZERO {
        return Err(FolioError::Invalid("image has no size on the page"));
    }
    if w.raw() < MIN_IMAGE_SIDE || h.raw() < MIN_IMAGE_SIDE {
        return Err(FolioError::Invalid("image is too small to draw"));
    }
    let source = bc.ctx.image_source(meta.hash, img.format, &img.data)?;
    let (role, alt) = if img.decorative {
        (StructRole::Artifact, String::new())
    } else {
        (StructRole::Figure, img.alt_text.clone())
    };
    let item = Item {
        node,
        role,
        x: Emu::ZERO,
        y: Emu::ZERO,
        kind: ItemKind::Image(ImageItem { source, w, h, alt }),
        repeated: false,
    };
    Ok(Blk {
        after: bc.ctx.theme.para_after,
        frags: vec![Frag {
            height: h,
            items: vec![item],
            ..Frag::default()
        }],
        block: info(bc, node, BlockKind::Image),
        ..Blk::default()
    })
}

/// A rule block: one fragment as high as the stroke, holding a line across the width, followed by the
/// theme's paragraph space.
fn rule_blk(bc: &BlockCx<'_>, weight: RuleWeight, node: NodeId) -> Blk {
    let rules = bc.ctx.theme.chrome_rules;
    let w = rules.weight(weight);
    let half = Emu::from_raw(w.raw().checked_div(2).unwrap_or(0));
    let item = Item {
        node,
        role: StructRole::Artifact,
        x: Emu::ZERO,
        y: half,
        kind: ItemKind::Line(LineItem {
            w: bc.width,
            weight: w,
            ink: rules.ink,
        }),
        repeated: false,
    };
    Blk {
        after: bc.ctx.theme.para_after,
        frags: vec![Frag {
            height: w,
            items: vec![item],
            ..Frag::default()
        }],
        keep_together: true,
        ..Blk::default()
    }
}

/// A line of three slots: each slot is laid out as one line over the whole width (left, centred or
/// right), and the three lines are merged onto one baseline.
fn slots_blk(bc: &BlockCx<'_>, sl: &Slots, node: NodeId) -> Result<Blk> {
    let theme = bc.ctx.theme;
    let base = theme.apply(&sl.role, bc.base());
    let ps = theme.para_style(&sl.role);
    let ic = bc.inlines(StructRole::Paragraph);
    let mut lines: Vec<Frag> = Vec::new();
    for (k, (inl, align)) in [
        (&sl.left, Align::Left),
        (&sl.centre, Align::Center),
        (&sl.right, Align::Right),
    ]
    .into_iter()
    .enumerate()
    {
        if inl.is_empty() {
            continue;
        }
        let segs = segs_of(&ic, inl, base, node.child(k))?;
        let geom = Geom {
            leading: ps.leading,
            ..Geom::new(Emu::ZERO, bc.width, align)
        };
        let mut frags = layout_lines(bc.ctx, &segs, geom, base)?;
        let (Some(only), None) = (frags.pop(), frags.first()) else {
            return Err(FolioError::Unsupported("a slot wraps onto a second line"));
        };
        if !only.fields.is_empty() {
            return Err(FolioError::Unsupported(
                "a page-number field in a slot of a body block",
            ));
        }
        lines.push(only);
    }
    if lines.is_empty() {
        // No slot has content: one empty line, as an empty paragraph has.
        lines = layout_lines(bc.ctx, &[], left(Emu::ZERO, bc.width), base)?;
    }
    let merged = merge_slots(lines)?;
    let mut blk = Blk {
        before: ps.space_before.unwrap_or(Emu::ZERO),
        after: ps.space_after.unwrap_or(theme.para_after),
        frags: vec![merged],
        block: info(bc, node, BlockKind::Paragraph),
        ..Blk::default()
    };
    blk.keep_next = ps.keep_with_next;
    Ok(blk)
}

/// The horizontal extent of what a fragment draws, if it draws anything.
fn extent(f: &Frag) -> Result<Option<(Emu, Emu)>> {
    let mut span: Option<(Emu, Emu)> = None;
    for it in &f.items {
        let w = match &it.kind {
            ItemKind::Text(t) => t.width,
            ItemKind::Line(l) => l.w,
            ItemKind::Rect(r) => r.w,
            ItemKind::Image(i) => i.w,
        };
        let end = it.x.checked_add(w)?;
        span = Some(span.map_or((it.x, end), |(a, b)| (a.min(it.x), b.max(end))));
    }
    Ok(span)
}

/// Put the fragments of the slots (in order left, centre, right) on one baseline, in one fragment.
/// Slots that overlap are `Unsupported`.
fn merge_slots(lines: Vec<Frag>) -> Result<Frag> {
    let (mut above, mut below) = (Emu::ZERO, Emu::ZERO);
    for f in &lines {
        above = above.max(f.baseline);
        below = below.max(f.height.checked_sub(f.baseline)?);
    }
    let mut out = Frag {
        height: above.checked_add(below)?,
        baseline: above,
        ..Frag::default()
    };
    let mut reach: Option<Emu> = None;
    for f in lines {
        let dy = above.checked_sub(f.baseline)?;
        if let Some((from, to)) = extent(&f)? {
            if reach.is_some_and(|r| from < r) {
                return Err(FolioError::Unsupported("slots overlap on their line"));
            }
            reach = Some(to);
        }
        out.subst = out.subst.saturating_add(f.subst);
        for mut it in f.items {
            it.y = it.y.checked_add(dy)?;
            out.items.push(it);
        }
        for mut l in f.links {
            l.rect.y = l.rect.y.checked_add(dy)?;
            out.links.push(l);
        }
        out.dests.extend(f.dests);
    }
    Ok(out)
}

fn flags(blk: &mut Blk, p: Pagination, area: Area) {
    blk.keep_next = p.keep_with_next;
    blk.page_break_before = p.page_break_before && area == Area::Body;
    if p.widow_orphan {
        blk.min_head = 2;
        blk.min_tail = 2;
    }
}

fn para_blk(bc: &BlockCx<'_>, p: &Para, node: NodeId) -> Result<Blk> {
    let theme = bc.ctx.theme;
    let base = theme.apply(&p.role, bc.base());
    let ps = theme.para_style(&p.role);
    let segs = segs_of(&bc.inlines(StructRole::Paragraph), &p.inlines, base, node)?;
    let boxed = BoxSpec::of(&ps, theme, bc.width, node)?;
    // The text of a boxed paragraph is inset from the box edges on both sides.
    let inset = boxed.map_or(Emu::ZERO, |b| b.inset);
    let x0 = ps.indent_left.checked_add(inset)?;
    let width = bc.width.checked_sub(x0)?.checked_sub(inset)?;
    if width <= Emu::ZERO || width.checked_sub(ps.first_line)? <= Emu::ZERO {
        return Err(FolioError::Invalid(
            "paragraph indent leaves no room for text",
        ));
    }
    let align = p.align.or(ps.align).map_or(Align::Left, text_align);
    // A tab in the first line of a hanging paragraph set left or justified advances to the
    // left indent, then to Word's default stops from the left margin (REQ-240, 241).
    let hang = ps.first_line < Emu::ZERO && matches!(align, Align::Left | Align::Justify);
    let geom = Geom {
        x0,
        width,
        align,
        first: ps.first_line,
        leading: ps.leading,
        hang_tab: hang.then_some(inset),
    };
    let frags = layout_lines(bc.ctx, &segs, geom, base)?;
    let mut blk = Blk {
        before: ps.space_before.unwrap_or(Emu::ZERO),
        after: ps.space_after.unwrap_or(theme.para_after),
        frags,
        keep_together: ps.keep_lines,
        block: info(bc, node, BlockKind::Paragraph),
        boxed,
        ..Blk::default()
    };
    flags(&mut blk, p.pagination, bc.area);
    blk.keep_next |= ps.keep_with_next;
    Ok(blk)
}

fn heading_blk(bc: &BlockCx<'_>, h: &Heading, node: NodeId) -> Result<Blk> {
    let t = bc.ctx.theme;
    let level = usize::from(h.level.clamp(1, 6));
    let size = t
        .heading_sizes
        .get(level.saturating_sub(1))
        .copied()
        .unwrap_or(t.body_size);
    let base = Style {
        slot: FontSlot {
            bold: true,
            ..t.body_slot()
        },
        size,
        ink: t.text_ink,
        underline: false,
    };
    let ic = bc.inlines(StructRole::Heading(h.level.clamp(1, 6)));
    let segs = segs_of(&ic, &h.inlines, base, node)?;
    let frags = layout_lines(bc.ctx, &segs, left(Emu::ZERO, bc.width), base)?;
    let mut frags = frags;
    // A heading with no visible text (empty, or only anchors) is neither listed in a table of
    // contents nor bookmarked, and gets no destination.
    let has_text = frags
        .iter()
        .flat_map(|f| &f.items)
        .any(|i| matches!(&i.kind, ItemKind::Text(t) if !t.text.trim().is_empty()));
    if bc.ctx.toc_on && bc.area == Area::Body && has_text {
        if let Some(first) = frags.first_mut() {
            first.dests.push(RelDest {
                name: toc_dest_name(&node),
                x: Emu::ZERO,
                y: Emu::ZERO,
            });
        }
    }
    let mut blk = Blk {
        before: t.heading_before,
        after: t.heading_after,
        frags,
        keep_together: true,
        block: info(bc, node, BlockKind::Heading(h.level.clamp(1, 6))),
        ..Blk::default()
    };
    flags(&mut blk, h.pagination, bc.area);
    blk.keep_next = true;
    Ok(blk)
}

fn field_blk(bc: &BlockCx<'_>, kind: FieldKind, node: NodeId) -> Result<Blk> {
    let base = bc.base();
    let seg = field_seg(&bc.inlines(StructRole::Paragraph), kind, base, node)?;
    let frags = layout_lines(bc.ctx, &[seg], left(Emu::ZERO, bc.width), base)?;
    Ok(Blk {
        after: bc.ctx.theme.para_after,
        frags,
        block: info(bc, node, BlockKind::Paragraph),
        ..Blk::default()
    })
}

fn break_blk(bc: &BlockCx<'_>, kind: BreakKind) -> Result<Blk> {
    match kind {
        BreakKind::Page if bc.area == Area::Body => Ok(Blk {
            page_break_before: true,
            ..Blk::default()
        }),
        BreakKind::Page => Err(FolioError::Unsupported("page break in header or footer")),
        BreakKind::Line => Ok(Blk {
            frags: layout_lines(bc.ctx, &[], left(Emu::ZERO, bc.width), bc.base())?,
            ..Blk::default()
        }),
    }
}

fn marker_text(bc: &BlockCx<'_>, ordered: bool, n: usize) -> String {
    let slot = bc.ctx.theme.body_slot();
    if ordered {
        format!("{n}.")
    } else if bc.ctx.fonts.has(slot, '\u{2022}') {
        "\u{2022}".to_string()
    } else {
        "-".to_string()
    }
}

/// Width of `text` in the regular face, and how many characters use a substitute width.
fn text_width(bc: &BlockCx<'_>, text: &str, size: Emu) -> Result<(Emu, usize)> {
    let (mut w, mut subst) = (Emu::ZERO, 0_usize);
    for c in text.chars() {
        let (cw, sub) =
            bc.ctx
                .fonts
                .width(bc.ctx.theme.body_slot(), c, size, bc.ctx.opts.missing_glyph)?;
        subst = subst.saturating_add(usize::from(sub));
        w = w.checked_add(cw)?;
    }
    Ok((w, subst))
}

fn list_blks(bc: &BlockCx<'_>, l: &List, node: NodeId, out: &mut Vec<Blk>) -> Result<()> {
    let t = bc.ctx.theme;
    let base = bc.base();
    let markers: Vec<String> = (1..=l.items.len())
        .map(|n| marker_text(bc, l.ordered, n))
        .collect();
    let mut widest = Emu::ZERO;
    for m in &markers {
        widest = widest.max(text_width(bc, m, base.size)?.0);
    }
    let indent = t.list_indent.max(widest.checked_add(t.marker_gap)?);
    let width = bc.width.checked_sub(indent)?;
    if width <= Emu::ZERO {
        return Err(FolioError::Invalid("list indent leaves no room for text"));
    }
    let last = l.items.len().saturating_sub(1);
    for (i, (inl, marker)) in l.items.iter().zip(&markers).enumerate() {
        let n = node.child(i);
        let ic = bc.inlines(StructRole::ListItem);
        let segs = segs_of(&ic, inl, base, n)?;
        let mut frags = layout_lines(bc.ctx, &segs, left(indent, width), base)?;
        let (mw, subst) = text_width(bc, marker, base.size)?;
        let x = indent.checked_sub(t.marker_gap)?.checked_sub(mw)?;
        add_marker(bc, frags.first_mut(), marker, (x, mw, subst), n, base)?;
        out.push(Blk {
            after: if i == last {
                t.para_after
            } else {
                t.list_item_after
            },
            frags,
            min_head: 2,
            min_tail: 2,
            block: (i == 0)
                .then(|| info(bc, node, BlockKind::List { ordered: l.ordered }))
                .flatten(),
            ..Blk::default()
        });
    }
    Ok(())
}

/// Put the marker text first in the first line of a list item.
fn add_marker(
    bc: &BlockCx<'_>,
    first: Option<&mut Frag>,
    text: &str,
    (x, w, subst): (Emu, Emu, usize),
    node: NodeId,
    base: Style,
) -> Result<()> {
    let Some(f) = first else { return Ok(()) };
    let (asc, desc) = bc.ctx.fonts.extents(base.slot, base.size)?;
    let item = Item {
        node,
        role: bc.role(StructRole::ListItem),
        x,
        y: f.baseline,
        kind: ItemKind::Text(TextItem {
            font: base.slot,
            size: base.size,
            ink: base.ink,
            width: w,
            ascent: asc,
            descent: desc,
            text: text.to_string(),
            space_after: false,
        }),
        repeated: false,
    };
    f.items.insert(0, item);
    f.subst = f.subst.saturating_add(subst);
    for i in &mut f.fields {
        *i = i.saturating_add(1);
    }
    Ok(())
}

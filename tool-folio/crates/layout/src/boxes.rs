// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Paragraph boxes: a rule round paragraphs whose role is `boxed`.
//!
//! Paragraphs that follow one another with a boxed role and the same box edges form one box (as Word
//! draws one border round a run of paragraphs with equal borders): their fragments become one block, the
//! space between them stays inside the box. The rule is a stroked rectangle item (an artifact, never a
//! fill) inset by half its weight so that its outer edge lies on the box edge; the text is inset by the
//! rule weight plus the clear space, so the box never overlaps the text. The box edges are the paragraph's
//! left edge (its indent, or its hanging first line) and the right edge of the text area, so every item
//! stays inside the margin box.
//!
//! A box that is cut by a page break is drawn as one closed rectangle per page: each page's piece has its
//! own padding above and below, and its height is part of what pagination fits, so no line touches the
//! rule at the cut.

use crate::ctx::{Blk, Frag, ParaSpan};
use crate::theme::ParaStyle;
use crate::tree::{Item, ItemKind, NodeId, RectItem, StructRole};
use tool_folio_core::{Emu, Ink, Result};

/// The box round a block: where its edges are and how it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BoxSpec {
    /// Left edge of the box, from the left edge of the text area.
    pub(crate) x: Emu,
    /// Width of the box, to the right edge of the text area.
    pub(crate) w: Emu,
    /// Stroke width.
    pub(crate) weight: Emu,
    /// Stroke colour.
    pub(crate) ink: Ink,
    /// Distance from a box edge to the text: the stroke width plus the clear space.
    pub(crate) inset: Emu,
    /// The node of the first paragraph of the box (the item's owner).
    pub(crate) node: NodeId,
}

impl BoxSpec {
    /// The box of a paragraph with style `ps` in an area `width` wide, if its role is boxed.
    pub(crate) fn of(
        ps: &ParaStyle,
        theme: &crate::theme::Theme,
        width: Emu,
        node: NodeId,
    ) -> Result<Option<Self>> {
        if !ps.boxed {
            return Ok(None);
        }
        let style = theme.para_box();
        let x = ps.indent_left.checked_add(ps.first_line.min(Emu::ZERO))?;
        Ok(Some(Self {
            x,
            w: width.checked_sub(x)?,
            weight: style.weight,
            ink: style.ink,
            inset: style.inset()?,
            node,
        }))
    }

    /// A fragment holding the rectangle of a box piece `height` high, whose top is the fragment's top.
    pub(crate) fn frag(&self, height: Emu) -> Result<Frag> {
        let half = Emu::from_raw(self.weight.raw().checked_div(2).unwrap_or(0));
        let twice = half.checked_mul(2)?;
        let item = Item {
            node: self.node,
            role: StructRole::Artifact,
            x: self.x.checked_add(half)?,
            y: half,
            kind: ItemKind::Rect(RectItem {
                w: self.w.checked_sub(twice)?,
                h: height.checked_sub(twice)?,
                fill: None,
                stroke: Some((self.ink, self.weight)),
            }),
            repeated: false,
        };
        Ok(Frag {
            height,
            items: vec![item],
            ..Frag::default()
        })
    }
}

/// True when `next` continues the box `prev` is in: both are boxed with the same edges, and `next` does
/// not ask for a page of its own.
fn joins(prev: &Blk, next: &Blk) -> bool {
    match (&prev.boxed, &next.boxed) {
        (Some(a), Some(b)) => {
            a.x == b.x
                && a.w == b.w
                && !next.page_break_before
                && !prev.frags.is_empty()
                && !next.frags.is_empty()
        }
        _ => false,
    }
}

/// Add `next` to the box of `prev`. The space between the two paragraphs (the first's space after and
/// the second's space before) becomes height at the end of the first's last line, inside the box. The
/// merged block is kept together when either paragraph keeps its lines together or the first keeps with
/// the next; it keeps with the next block as the last paragraph does. Each paragraph keeps its own widow and
/// orphan rule (`Blk::spans`): a cut inside a paragraph leaves at least that paragraph's minimum on each side.
fn join(prev: &mut Blk, next: Blk) -> Result<()> {
    if prev.spans.is_empty() {
        prev.spans.push(ParaSpan {
            start: 0,
            len: prev.frags.len(),
            min_head: prev.min_head,
            min_tail: prev.min_tail,
        });
        // The block as a whole has no minimum of its own: the spans carry them.
        prev.min_head = 0;
        prev.min_tail = 0;
    }
    prev.spans.push(ParaSpan {
        start: prev.frags.len(),
        len: next.frags.len(),
        min_head: next.min_head,
        min_tail: next.min_tail,
    });
    let gap = prev.after.checked_add(next.before)?;
    if let Some(last) = prev.frags.last_mut() {
        last.height = last.height.checked_add(gap)?;
    }
    prev.keep_together = prev.keep_together || next.keep_together || prev.keep_next;
    prev.keep_next = next.keep_next;
    prev.after = next.after;
    prev.frags.extend(next.frags);
    prev.also.extend(next.block);
    prev.also.extend(next.also);
    Ok(())
}

/// Merge each run of boxed blocks that share a box into one block.
///
/// # Errors
/// `Limit` on length overflow.
pub(crate) fn merge_boxes(blks: Vec<Blk>) -> Result<Vec<Blk>> {
    let mut out: Vec<Blk> = Vec::with_capacity(blks.len());
    for b in blks {
        match out.last_mut() {
            Some(prev) if joins(prev, &b) => join(prev, b)?,
            _ => out.push(b),
        }
    }
    Ok(out)
}

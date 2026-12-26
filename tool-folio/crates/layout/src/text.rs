// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Inline content to lines: measure, break (UAX#14 greedy wrap), place on baselines.

use crate::ctx::{Ctx, Frag, RelDest};
use crate::theme::Style;
use crate::tree::{
    BoxRect, Item, ItemKind, LineItem, LinkAnnot, LinkTarget, NodeId, RectItem, StructRole,
    TextItem,
};
use tool_folio_core::{Emu, FolioError, Result};
use tool_folio_text::{line_breaks, wrap, Break};

/// Horizontal alignment inside the line box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Align {
    Left,
    Right,
    Center,
    /// Every line but the last, and any line ended by a forced break, fills the width exactly.
    Justify,
}

/// A piece of inline text with one style.
#[derive(Clone, Debug)]
pub(crate) struct Seg {
    pub(crate) text: String,
    pub(crate) style: Style,
    pub(crate) link: Option<String>,
    pub(crate) highlight: bool,
    pub(crate) node: NodeId,
    pub(crate) role: StructRole,
    pub(crate) anchor: Option<String>,
    /// Digits reserved for a page-number placeholder (0 for ordinary text). The placeholder is
    /// one character as wide as that many of the widest digit, so wrapping can neither split it
    /// nor let any label of at most that many digits overflow; the real number and its real
    /// width replace it when the line is placed.
    pub(crate) field_digits: usize,
    /// A fill-in blank of this width: one character as wide as the blank, drawn as a rule under the
    /// baseline and no text, so it wraps as a word and cannot be split.
    pub(crate) blank: Option<Emu>,
}

impl Seg {
    pub(crate) fn plain(text: String, style: Style, node: NodeId, role: StructRole) -> Self {
        Self {
            text,
            style,
            link: None,
            highlight: false,
            node,
            role,
            anchor: None,
            field_digits: 0,
            blank: None,
        }
    }

    /// A blank `width` wide.
    pub(crate) fn blank(width: Emu, style: Style, node: NodeId, role: StructRole) -> Self {
        Self {
            blank: Some(width),
            ..Self::plain("_".to_string(), style, node, role)
        }
    }
}

/// Where lines go: left edge, width, alignment, the first line's offset and a fixed line height.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Geom {
    pub(crate) x0: Emu,
    pub(crate) width: Emu,
    pub(crate) align: Align,
    /// How far right of `x0` the first line starts (negative: it hangs left); its width is
    /// `width` less this.
    pub(crate) first: Emu,
    /// Exact line height; `None` takes the theme's percentage of the font size.
    pub(crate) leading: Option<Emu>,
    /// The hanging-indent tab rule (REQ-240): `Some(origin)` when a tab in the first line
    /// advances to the next tab stop (the left indent `x0`, then every [`DEFAULT_TAB_STOP`] from
    /// `origin`, the left margin in the same coordinates); `None` keeps a tab a space.
    pub(crate) hang_tab: Option<Emu>,
}

impl Geom {
    /// Plain geometry: every line from `x0`, `width` wide, no fixed leading.
    pub(crate) fn new(x0: Emu, width: Emu, align: Align) -> Self {
        Self {
            x0,
            width,
            align,
            first: Emu::ZERO,
            leading: None,
            hang_tab: None,
        }
    }
}

/// Word's default tab stop interval (720 twips, half an inch): a tab past the hanging indent
/// advances to the next multiple of it from the left margin (REQ-241).
pub(crate) const DEFAULT_TAB_STOP: i64 = 36 * tool_folio_core::EMU_PER_POINT;

/// The tab stops of the first line of a hanging paragraph, in EMU from the first line's left edge.
#[derive(Clone, Copy, Debug)]
struct TabRule {
    /// The left indent (the implicit stop of the hanging indent): positive.
    indent: i64,
    /// The left margin, from which default stops are counted: zero or negative.
    origin: i64,
    /// The right edge of the first line: no tab advances past it.
    right: i64,
}

impl TabRule {
    /// The rule for `g`, when it has one: a hanging first line (`first` negative).
    fn of(g: &Geom) -> Option<Self> {
        let origin = g.hang_tab?;
        if g.first >= Emu::ZERO {
            return None;
        }
        let start = g.x0.raw().saturating_add(g.first.raw());
        Some(Self {
            indent: g.first.raw().saturating_neg(),
            origin: origin.raw().saturating_sub(start),
            right: g.width.raw().saturating_sub(g.first.raw()),
        })
    }

    /// The advance of a tab whose pen is at `pen`: to the left indent while the pen is short of
    /// it, else to the next default stop strictly past the pen; never past the right edge, never
    /// negative. No minimum: a pen just short of a stop gets a narrow tab, as in Word.
    fn advance(self, pen: i64) -> i64 {
        let target = if pen < self.indent {
            self.indent
        } else {
            let k = pen
                .saturating_sub(self.origin)
                .checked_div(DEFAULT_TAB_STOP)
                .unwrap_or(0)
                .saturating_add(1);
            self.origin
                .saturating_add(k.saturating_mul(DEFAULT_TAB_STOP))
        };
        target.min(self.right).saturating_sub(pen).max(0)
    }
}

/// Per-character data of a measured paragraph.
struct Measured {
    full: String,
    chars: Vec<(usize, char)>,
    seg_of: Vec<usize>,
    widths: Vec<i64>,
    /// Per character: drawn with a substitute width.
    subst: Vec<bool>,
    /// Per character: for a tab under the hanging-indent rule, the advance of the space it is
    /// drawn as (its entry in `widths` is the advance to its tab stop); `None` for the rest.
    tab: Vec<Option<i64>>,
    anchors: Vec<(usize, usize)>,
}

/// Map line terminators to `\n` and tabs to spaces.
fn normalise(c: char, prev_cr: bool) -> Option<char> {
    match c {
        '\n' if prev_cr => None,
        '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}' => Some('\n'),
        '\t' => Some(' '),
        other => Some(other),
    }
}

/// The widest advance of a decimal digit in the style: the width a page-number placeholder
/// reserves for each digit, so any label of at most as many digits fits.
fn widest_digit(ctx: &Ctx<'_>, st: Style) -> Result<i64> {
    let mut w = 0_i64;
    for d in '0'..='9' {
        let (dw, _) = ctx
            .fonts
            .width(st.slot, d, st.size, ctx.opts.missing_glyph)?;
        w = w.max(dw.raw());
    }
    Ok(w)
}

impl Measured {
    /// Append character `c` of segment `si` with its advance, substitution flag and tab mark.
    fn push(&mut self, c: char, si: usize, (w, sub): (i64, bool), tab: Option<i64>) {
        self.chars.push((self.full.len(), c));
        self.full.push(c);
        self.seg_of.push(si);
        self.widths.push(w);
        self.subst.push(sub);
        self.tab.push(tab);
    }
}

fn measure(ctx: &Ctx<'_>, segs: &[Seg], rule: Option<TabRule>) -> Result<Measured> {
    let bytes = segs
        .iter()
        .fold(0_usize, |a, s| a.saturating_add(s.text.len()));
    ctx.charge_chars(bytes)?;
    let mut m = Measured {
        full: String::new(),
        chars: Vec::new(),
        seg_of: Vec::new(),
        widths: Vec::new(),
        subst: Vec::new(),
        tab: Vec::new(),
        anchors: Vec::new(),
    };
    // The pen of the first line, while no line terminator has been seen: the tab rule applies
    // to it only.
    let mut pen = rule.map(|r| (r, 0_i64));
    for (si, seg) in segs.iter().enumerate() {
        if seg.anchor.is_some() {
            m.anchors.push((m.full.len(), si));
        }
        let mut prev_cr = false;
        let digit = if seg.field_digits > 0 {
            let n = i64::try_from(seg.field_digits).unwrap_or(i64::MAX);
            Some(widest_digit(ctx, seg.style)?.saturating_mul(n))
        } else {
            None
        };
        for raw in seg.text.chars() {
            let cr = raw == '\r';
            let step = normalise(raw, prev_cr);
            prev_cr = cr;
            let Some(c) = step else { continue };
            let (w, sub) = match (c, digit, seg.blank) {
                ('\n', _, _) => (0, false),
                (_, Some(d), _) => (d, false),
                (_, _, Some(b)) => (b.raw(), false),
                _ => {
                    let (w, sub) = ctx.fonts.width(
                        seg.style.slot,
                        c,
                        seg.style.size,
                        ctx.opts.missing_glyph,
                    )?;
                    (w.raw(), sub)
                }
            };
            let plain = digit.is_none() && seg.blank.is_none();
            let (w, tab) = match pen {
                Some((r, at)) if raw == '\t' && plain => (r.advance(at), Some(w)),
                _ => (w, None),
            };
            pen = match pen {
                _ if c == '\n' => None,
                Some((r, at)) => Some((r, at.saturating_add(w))),
                None => None,
            };
            m.push(c, si, (w, sub), tab);
        }
    }
    Ok(m)
}

/// One run of characters of one segment on one line.
struct Group {
    seg: usize,
    text: String,
    /// The advance of each character of `text`.
    advances: Vec<i64>,
    /// Per character: `Some(space advance)` for a tab under the hanging-indent rule.
    tabs: Vec<Option<i64>>,
    /// Per character: a space a justified line may widen (every space after the line's last tab).
    stretch: Vec<bool>,
    width: i64,
    subst: usize,
}

/// Split the characters of a line into per-segment groups, dropping trailing spaces and
/// terminators (they hang outside the line box).
fn groups(m: &Measured, range: core::ops::Range<usize>) -> (Vec<Group>, bool) {
    let mut end = range.end;
    while end > range.start
        && m.chars
            .get(end.saturating_sub(1))
            .is_some_and(|(_, c)| *c == ' ' || *c == '\n')
    {
        end = end.saturating_sub(1);
    }
    let dropped = end < range.end;
    // Spaces up to the line's last tab keep their width when it is justified (Word justifies
    // only the text after the last tab), so the tab stops hold.
    let last_tab = (range.start..end)
        .rev()
        .find(|&i| m.tab.get(i).is_some_and(Option::is_some));
    let mut out: Vec<Group> = Vec::new();
    for i in range.start..end {
        let (Some(&(_, c)), Some(&si), Some(&w), Some(&sub), Some(&tab)) = (
            m.chars.get(i),
            m.seg_of.get(i),
            m.widths.get(i),
            m.subst.get(i),
            m.tab.get(i),
        ) else {
            continue;
        };
        let sub = usize::from(sub);
        let stretch = c == ' ' && tab.is_none() && last_tab.is_none_or(|t| i > t);
        match out.last_mut() {
            Some(g) if g.seg == si => {
                g.text.push(c);
                g.advances.push(w);
                g.tabs.push(tab);
                g.stretch.push(stretch);
                g.width = g.width.saturating_add(w);
                g.subst = g.subst.saturating_add(sub);
            }
            _ => out.push(Group {
                seg: si,
                text: c.to_string(),
                advances: vec![w],
                tabs: vec![tab],
                stretch: vec![stretch],
                width: w,
                subst: sub,
            }),
        }
    }
    (out, dropped)
}

/// Line box metrics: height and baseline offset from the top. With a fixed `leading` the height
/// is exactly that; the text is centred in it, or when the leading is smaller than the fonts' ascent
/// plus descent the top of the em box sits at the top of the line and the descent overhangs.
fn line_metrics(ctx: &Ctx<'_>, styles: &[Style], leading: Option<Emu>) -> Result<(Emu, Emu)> {
    let (mut asc, mut desc, mut lead) = (Emu::ZERO, Emu::ZERO, Emu::ZERO);
    for s in styles {
        let (a, d) = ctx.fonts.extents(s.slot, s.size)?;
        asc = asc.max(a);
        desc = desc.max(d);
        let l = Emu::from_ratio(s.size.raw(), ctx.theme.leading_percent, 100)?;
        lead = lead.max(l);
    }
    let used = asc.checked_add(desc)?;
    let height = match leading {
        Some(l) => l,
        None => lead.max(used),
    };
    let slack = height.checked_sub(used)?.max(Emu::ZERO);
    let half = Emu::from_raw(slack.raw().checked_div(2).unwrap_or(0));
    Ok((height, half.checked_add(asc)?))
}

/// Everything needed to build the lines of one paragraph.
struct Build<'a, 'b> {
    ctx: &'a Ctx<'b>,
    segs: &'a [Seg],
    m: &'a Measured,
    g: Geom,
    base: Style,
}

/// Where a line is in its paragraph, which decides its left edge and whether it is stretched.
#[derive(Clone, Copy)]
struct Place {
    first: bool,
    last: bool,
}

/// The extra width of each inter-word gap of a justified line: `each` for every gap and one
/// more for the first `rem` of them, so the shares add up to the slack exactly.
struct Gaps {
    each: i64,
    rem: i64,
}

impl Gaps {
    fn none() -> Self {
        Self { each: 0, rem: 0 }
    }

    fn split(slack: i64, gaps: i64) -> Self {
        Self {
            each: slack.checked_div(gaps).unwrap_or(0),
            rem: slack.checked_rem(gaps).unwrap_or(0),
        }
    }

    fn stretches(&self) -> bool {
        self.each > 0 || self.rem > 0
    }

    /// The extra width of the next gap.
    fn next(&mut self) -> i64 {
        let extra = if self.rem > 0 {
            self.rem = self.rem.saturating_sub(1);
            1
        } else {
            0
        };
        self.each.saturating_add(extra)
    }
}

impl Build<'_, '_> {
    /// The left edge and width of a line.
    fn span(&self, place: Place) -> Result<(Emu, Emu)> {
        if place.first {
            Ok((
                self.g.x0.checked_add(self.g.first)?,
                self.g.width.checked_sub(self.g.first)?,
            ))
        } else {
            Ok((self.g.x0, self.g.width))
        }
    }

    fn line(&self, range: core::ops::Range<usize>, place: Place) -> Result<Frag> {
        self.ctx.charge_line()?;
        let forced = range.end > range.start
            && self
                .m
                .chars
                .get(range.end.saturating_sub(1))
                .is_some_and(|(_, c)| *c == '\n');
        let (gs, dropped) = groups(self.m, range);
        let total = gs.iter().fold(0_i64, |a, g| a.saturating_add(g.width));
        let (left, width) = self.span(place)?;
        if total > width.raw() {
            return Err(FolioError::Unsupported("glyph wider than its line"));
        }
        let styles: Vec<Style> = if gs.is_empty() {
            vec![self.base]
        } else {
            gs.iter()
                .filter_map(|g| self.segs.get(g.seg).map(|s| s.style))
                .collect()
        };
        let (height, baseline) = line_metrics(self.ctx, &styles, self.g.leading)?;
        let slack = width.checked_sub(Emu::from_raw(total))?;
        let mut gaps = Gaps::none();
        let shift = match self.g.align {
            Align::Left => Emu::ZERO,
            Align::Right => slack,
            Align::Center => Emu::from_raw(slack.raw().checked_div(2).unwrap_or(0)),
            Align::Justify => {
                let spaces = gs
                    .iter()
                    .map(|g| g.stretch.iter().filter(|s| **s).count())
                    .fold(0_usize, usize::saturating_add);
                if !place.last && !forced && spaces > 0 {
                    gaps = Gaps::split(slack.raw(), i64::try_from(spaces).unwrap_or(i64::MAX));
                }
                Emu::ZERO
            }
        };
        let mut f = Frag {
            height,
            baseline,
            ..Frag::default()
        };
        let mut x = left.checked_add(shift)?;
        for g in &gs {
            x = self.group(&mut f, g, x, baseline, &mut gaps)?;
            f.subst = f.subst.saturating_add(g.subst);
        }
        if let Some(ItemKind::Text(t)) = f
            .items
            .iter_mut()
            .rev()
            .map(|i| &mut i.kind)
            .find(|k| matches!(k, ItemKind::Text(_)))
        {
            t.space_after = dropped;
        }
        Ok(f)
    }

    /// Emit the items of one group at `x`; returns the x after it. A justified line is cut into
    /// one item per word (each keeps its trailing space) so every gap can be widened.
    fn group(
        &self,
        f: &mut Frag,
        g: &Group,
        x: Emu,
        baseline: Emu,
        gaps: &mut Gaps,
    ) -> Result<Emu> {
        let Some(seg) = self.segs.get(g.seg) else {
            return Ok(x);
        };
        if seg.blank.is_some() {
            let end = x.checked_add(Emu::from_raw(g.width))?;
            f.items
                .push(underline(seg, (x, baseline), end.checked_sub(x)?)?);
            return Ok(end);
        }
        let st = seg.style;
        let (asc, desc) = self.ctx.fonts.extents(st.slot, st.size)?;
        let top = baseline.checked_sub(asc)?;
        let boxh = asc.checked_add(desc)?;
        let pieces = pieces_of(g, gaps);
        let end = pieces.iter().try_fold(x, |at, (_, w, extra)| {
            at.checked_add(Emu::from_raw(w.saturating_add(*extra)))
        })?;
        let span = end.checked_sub(x)?;
        if seg.highlight && self.ctx.theme.draw_highlight {
            f.items.push(Item {
                node: seg.node,
                role: StructRole::Artifact,
                x,
                y: top,
                kind: ItemKind::Rect(RectItem {
                    w: span,
                    h: boxh,
                    fill: Some(self.ctx.theme.highlight_ink),
                    stroke: None,
                }),
                repeated: false,
            });
        }
        if seg.field_digits > 0 {
            f.fields.push(f.items.len());
        }
        if self.ctx.fonts.is_fallback(st.slot) {
            self.ctx.count_fallbacks(1);
        }
        push_pieces(f, seg, pieces, (x, baseline), (asc, desc))?;
        if st.underline && span > Emu::ZERO {
            f.items.push(underline(seg, (x, baseline), span)?);
        }
        if let Some(target) = &seg.link {
            f.links.push(LinkAnnot {
                node: seg.node,
                rect: BoxRect {
                    x,
                    y: top,
                    w: span,
                    h: boxh,
                },
                target: link_target(target)?,
            });
        }
        Ok(end)
    }
}

/// Text items for the pieces of a group, left to right from `x`.
fn push_pieces(
    f: &mut Frag,
    seg: &Seg,
    pieces: Vec<(String, i64, i64)>,
    (x, baseline): (Emu, Emu),
    (asc, desc): (Emu, Emu),
) -> Result<()> {
    let st = seg.style;
    let mut at = x;
    for (text, w, extra) in pieces {
        let w = Emu::from_raw(w);
        if text.is_empty() {
            // Defensive: an empty piece draws nothing, only its advance.
            at = at.checked_add(w)?.checked_add(Emu::from_raw(extra))?;
            continue;
        }
        f.items.push(Item {
            node: seg.node,
            role: seg.role,
            x: at,
            y: baseline,
            kind: ItemKind::Text(TextItem {
                font: st.slot,
                size: st.size,
                ink: st.ink,
                width: w,
                ascent: asc,
                descent: desc,
                text,
                space_after: false,
            }),
            repeated: false,
        });
        at = at.checked_add(w)?.checked_add(Emu::from_raw(extra))?;
    }
    Ok(())
}

/// The items of a group: the whole text, or when the line is stretched one piece per word (each
/// with its trailing space) and the extra width that follows it. A tab under the hanging-indent
/// rule also ends a piece: it is drawn as a space glyph and the rest of its advance follows as
/// extra width. A tab narrower than a space is still drawn as a space glyph (so text extraction
/// keeps the word break), its piece only as wide as the tab's advance: the next piece is placed
/// at the tab stop, over the end of the glyph's own advance. A tab right after a piece that ends
/// in a tab's glyph (tabs in a row, or past the right edge) adds only its advance, so a run of
/// zero-width tabs draws one glyph, not one each.
fn pieces_of(g: &Group, gaps: &mut Gaps) -> Vec<(String, i64, i64)> {
    let tabbed = g.tabs.iter().any(Option::is_some);
    if !gaps.stretches() && !tabbed {
        return vec![(g.text.clone(), g.width, 0)];
    }
    let mut pieces: Vec<(String, i64, i64)> = Vec::new();
    let (mut text, mut w) = (String::new(), 0_i64);
    // The last piece ended in a tab's glyph and nothing has been added since.
    let mut after_tab = false;
    let marks = g.advances.iter().zip(g.tabs.iter().zip(&g.stretch));
    for (c, (adv, (tab, stretch))) in g.text.chars().zip(marks) {
        if let Some(space) = *tab {
            if *adv < space && after_tab && text.is_empty() {
                if let Some(last) = pieces.last_mut() {
                    last.2 = last.2.saturating_add(*adv);
                    continue;
                }
            }
            text.push(c);
            let glyph = (*adv).min(space);
            w = w.saturating_add(glyph);
            pieces.push((core::mem::take(&mut text), w, adv.saturating_sub(glyph)));
            w = 0;
            after_tab = true;
            continue;
        }
        after_tab = false;
        text.push(c);
        w = w.saturating_add(*adv);
        if *stretch && gaps.stretches() {
            pieces.push((core::mem::take(&mut text), w, gaps.next()));
            w = 0;
        }
    }
    if !text.is_empty() {
        pieces.push((text, w, 0));
    }
    pieces
}

/// The line under a styled run: a twentieth of the font size thick, a tenth of it below the
/// baseline, in the text colour, an artifact of tagged output.
fn underline(seg: &Seg, (x, baseline): (Emu, Emu), span: Emu) -> Result<Item> {
    let size = seg.style.size;
    Ok(Item {
        node: seg.node,
        role: StructRole::Artifact,
        x,
        y: baseline.checked_add(Emu::from_ratio(size.raw(), 1, 10)?)?,
        kind: ItemKind::Line(LineItem {
            w: span,
            weight: Emu::from_ratio(size.raw(), 1, 20)?,
            ink: seg.style.ink,
        }),
        repeated: false,
    })
}

/// `#name` is a named destination, anything else an external address.
pub(crate) fn link_target(t: &str) -> Result<LinkTarget> {
    match t.strip_prefix('#') {
        _ if t.is_empty() => Err(FolioError::Invalid("link target is empty")),
        Some("") => Err(FolioError::Invalid("link to an empty anchor name")),
        Some(name) => Ok(LinkTarget::Named(name.to_string())),
        None => Ok(LinkTarget::Uri(t.to_string())),
    }
}

/// Wrap the measured text: the first line `first` wide, the others `width` wide. The wrapper
/// takes one width, so the text after the first line is wrapped again as a text of its own.
fn wrap_ends(m: &mut Measured, (first, width): (i64, i64)) -> Vec<usize> {
    let breaks = line_breaks(&m.full);
    let ends = wrap(&m.full, &m.widths, first, &breaks);
    let Some(&e1) = ends.first() else {
        return ends;
    };
    let from = m.chars.partition_point(|(o, _)| *o < e1);
    // A tab the first line did not take is an ordinary space again (REQ-240).
    let reset = untab_from(m, from);
    if (first == width && !reset) || ends.len() < 2 {
        return ends;
    }
    let tail = m.full.get(e1..).unwrap_or("");
    let widths = m.widths.get(from..).unwrap_or(&[]);
    let shifted: Vec<Break> = breaks
        .iter()
        .filter(|b| b.offset > e1)
        .map(|b| Break {
            offset: b.offset.saturating_sub(e1),
            kind: b.kind,
        })
        .collect();
    let mut out = vec![e1];
    out.extend(
        wrap(tail, widths, width, &shifted)
            .into_iter()
            .map(|e| e.saturating_add(e1)),
    );
    out
}

/// Turn every tab at or after character `from` back into a plain space; true when there was one.
fn untab_from(m: &mut Measured, from: usize) -> bool {
    let mut any = false;
    let tabs = m.tab.iter_mut().skip(from);
    for (tab, w) in tabs.zip(m.widths.iter_mut().skip(from)) {
        if let Some(space) = tab.take() {
            *w = space;
            any = true;
        }
    }
    any
}

/// Lay out `segs` as lines no wider than `g.width` (the first line `g.width` less `g.first`).
///
/// # Errors
/// `Unsupported` for a character the font lacks (under `Reject`) or a glyph wider than the line,
/// `Limit` when the item budget is spent.
pub(crate) fn layout_lines(ctx: &Ctx<'_>, segs: &[Seg], g: Geom, base: Style) -> Result<Vec<Frag>> {
    let mut m = measure(ctx, segs, TabRule::of(&g))?;
    let first_w = g.width.checked_sub(g.first)?.raw();
    let ends = wrap_ends(&mut m, (first_w, g.width.raw()));
    let b = Build {
        ctx,
        segs,
        m: &m,
        g,
        base,
    };
    let mut out = Vec::new();
    if ends.is_empty() {
        let only = Place {
            first: true,
            last: true,
        };
        let mut f = b.line(0..0, only)?;
        attach_anchors(&b, &mut f, 0, 0, true);
        out.push(f);
        return Ok(out);
    }
    let (mut ci, mut ai) = (0_usize, 0_usize);
    let last = ends.len().saturating_sub(1);
    for (k, end) in ends.iter().enumerate() {
        let mut cj = ci;
        while m.chars.get(cj).is_some_and(|(o, _)| *o < *end) {
            cj = cj.saturating_add(1);
        }
        let place = Place {
            first: k == 0,
            last: k == last,
        };
        let mut frag = b.line(ci..cj, place)?;
        ai = attach_anchors(&b, &mut frag, ai, *end, k == last);
        out.push(frag);
        ci = cj;
    }
    Ok(out)
}

/// Give `frag` the anchors that start before byte `end` (all the rest on the last line).
fn attach_anchors(
    b: &Build<'_, '_>,
    frag: &mut Frag,
    from: usize,
    end: usize,
    last: bool,
) -> usize {
    let mut ai = from;
    while let Some(&(off, si)) = b.m.anchors.get(ai) {
        if !(last || off < end) {
            break;
        }
        if let Some(name) = b.segs.get(si).and_then(|s| s.anchor.clone()) {
            frag.dests.push(RelDest {
                name,
                x: b.g.x0,
                y: Emu::ZERO,
            });
        }
        ai = ai.saturating_add(1);
    }
    ai
}

#[cfg(test)]
mod tests {
    use super::{pieces_of, Align, Emu, Gaps, Geom, Group, TabRule, DEFAULT_TAB_STOP};

    const PT: i64 = tool_folio_core::EMU_PER_POINT;

    fn rule(x0: i64, first: i64, width: i64, origin: i64) -> Option<TabRule> {
        TabRule::of(&Geom {
            first: Emu::from_raw(first),
            hang_tab: Some(Emu::from_raw(origin)),
            ..Geom::new(Emu::from_raw(x0), Emu::from_raw(width), Align::Left)
        })
    }

    // REQ: FOLIO-REQ-241
    #[test]
    fn the_tab_advance_follows_the_hanging_stop_then_the_default_stops() {
        assert_eq!(DEFAULT_TAB_STOP, 36 * PT);
        // Indent 36, hanging 36, 160 wide: the first line starts at the margin.
        let r = rule(36 * PT, -36 * PT, 124 * PT, 0).unwrap();
        assert_eq!(r.advance(0), 36 * PT);
        assert_eq!(r.advance(15 * PT), 21 * PT);
        assert_eq!(r.advance(36 * PT - 1), 1, "no minimum width");
        assert_eq!(
            r.advance(36 * PT),
            36 * PT,
            "a pen on a stop goes to the next one"
        );
        assert_eq!(r.advance(40 * PT), 32 * PT);
        assert_eq!(r.advance(72 * PT), 36 * PT);
        assert_eq!(
            r.advance(150 * PT),
            10 * PT,
            "clamped at the right edge (160)"
        );
        assert_eq!(r.advance(160 * PT), 0);
        assert_eq!(r.advance(200 * PT), 0, "never negative");
        // Indent 48, hanging 36: the first line starts 12 in, so stops are 24, 60, ... from it.
        let r = rule(48 * PT, -36 * PT, 112 * PT, 0).unwrap();
        assert_eq!(r.advance(0), 36 * PT);
        assert_eq!(r.advance(40 * PT), 20 * PT);
        assert_eq!(r.advance(60 * PT), 36 * PT);
        // A box inset moves the margin with the text (origin = inset).
        let r = rule(41 * PT, -36 * PT, 114 * PT, 5 * PT).unwrap();
        assert_eq!(r.advance(40 * PT), 32 * PT);
        // No hanging first line, or no rule: none.
        assert!(rule(36 * PT, 0, 124 * PT, 0).is_none());
        assert!(rule(36 * PT, 12 * PT, 124 * PT, 0).is_none());
        assert!(TabRule::of(&Geom::new(Emu::ZERO, Emu::from_raw(PT), Align::Left)).is_none());
        // Extreme values saturate.
        let r = rule(i64::MAX, -i64::MAX, i64::MAX, i64::MIN).unwrap();
        assert!(r.advance(i64::MAX) >= 0);
        assert!(r.advance(0) >= 0);
    }

    fn group(text: &str, advances: Vec<i64>, tabs: Vec<Option<i64>>) -> Group {
        let n = advances.len();
        Group {
            seg: 0,
            text: text.to_string(),
            width: advances.iter().sum(),
            advances,
            tabs,
            stretch: vec![false; n],
            subst: 0,
        }
    }

    // REQ: FOLIO-REQ-241
    // REQ: FOLIO-REQ-262
    #[test]
    fn a_tab_is_a_space_glyph_and_its_piece_is_at_most_as_wide_as_its_advance() {
        let p = |g: &Group| pieces_of(g, &mut Gaps::none());
        // Exactly one space wide: drawn as the space, no extra.
        let g = group("a b", vec![5, 3, 4], vec![None, Some(3), None]);
        assert_eq!(
            p(&g),
            vec![("a ".to_string(), 8, 0), ("b".to_string(), 4, 0)]
        );
        // Wider: the space and the rest as extra.
        let g = group("a b", vec![5, 10, 4], vec![None, Some(3), None]);
        assert_eq!(
            p(&g),
            vec![("a ".to_string(), 8, 7), ("b".to_string(), 4, 0)]
        );
        // Narrower: still the space glyph (text extraction keeps the break), its piece only as
        // wide as the tab, no extra; also at the start of a group.
        let g = group(" b", vec![2, 4], vec![Some(3), None]);
        assert_eq!(
            p(&g),
            vec![(" ".to_string(), 2, 0), ("b".to_string(), 4, 0)]
        );
        let g = group("a b", vec![5, 1, 4], vec![None, Some(3), None]);
        assert_eq!(
            p(&g),
            vec![("a ".to_string(), 6, 0), ("b".to_string(), 4, 0)]
        );
        // Tabs in a row: a narrow or zero-width tab after a tab's glyph adds its advance to that
        // piece and draws nothing more; a wide one draws its own glyph.
        let g = group(
            "a   b",
            vec![5, 3, 1, 0, 4],
            vec![None, Some(3), Some(3), Some(3), None],
        );
        assert_eq!(
            p(&g),
            vec![("a ".to_string(), 8, 1), ("b".to_string(), 4, 0)]
        );
        let g = group("a  b", vec![5, 3, 7, 4], vec![None, Some(3), Some(3), None]);
        assert_eq!(
            p(&g),
            vec![
                ("a ".to_string(), 8, 0),
                (" ".to_string(), 3, 4),
                ("b".to_string(), 4, 0)
            ]
        );
        // No tab and no stretch: the group whole.
        let g = group("a b", vec![5, 3, 4], vec![None; 3]);
        assert_eq!(p(&g), vec![("a b".to_string(), 12, 0)]);
    }
}

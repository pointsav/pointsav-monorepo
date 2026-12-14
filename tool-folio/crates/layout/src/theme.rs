// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Typographic settings for layout. This stands in for the design-token snapshot (crate
//! `tokens` is still a skeleton): every value is an explicit length or ratio, nothing is read
//! from the environment.

use crate::tree::{Family, FontSlot};
use std::collections::BTreeMap;
use tool_folio_core::{Emu, FolioError, Ink, Result, EMU_PER_POINT};
use tool_folio_ir::{
    Align, RowRole, RuleWeight, COVER_DATE_ROLE, COVER_PARTY_ROLE, COVER_SUBTITLE_ROLE,
    COVER_TITLE_ROLE,
};

/// How a role name changes the base text style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoleStyle {
    /// Use the bold face.
    pub bold: bool,
    /// Replace the font size.
    pub size: Option<Emu>,
    /// Replace the colour.
    pub ink: Option<Ink>,
    /// Use the italic (oblique) face.
    pub italic: bool,
    /// Draw a line under the text (in the text colour, one twentieth of the size thick).
    pub underline: bool,
    /// Replace the font family; `None` keeps the one of the text around it.
    pub family: Option<Family>,
    /// How a paragraph with this role is set (ignored for a run or a cell).
    pub para: ParaStyle,
}

/// Paragraph formatting a role carries. Lengths are signed or non-negative as noted; a paragraph's
/// own [`align`](tool_folio_ir::Para) overrides `align`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ParaStyle {
    /// Alignment of the lines; `None` is left. `Justify` stretches every line but the last.
    pub align: Option<Align>,
    /// Indent of every line from the left margin, at least zero.
    pub indent_left: Emu,
    /// Extra indent of the first line (positive) or hanging indent (negative: the first line
    /// starts that far left of `indent_left`; `indent_left` plus this is at least zero).
    pub first_line: Emu,
    /// Space before the paragraph; `None` takes none (the previous block's space after stays).
    pub space_before: Option<Emu>,
    /// Space after the paragraph; `None` takes the theme's paragraph spacing.
    pub space_after: Option<Emu>,
    /// Fixed line height; `None` takes the theme's percentage of the font size.
    pub leading: Option<Emu>,
    /// Keep the paragraph with the next block.
    pub keep_with_next: bool,
    /// Keep all lines of the paragraph on one page.
    pub keep_lines: bool,
    /// Draw a rule round the paragraph: paragraphs that follow one another with this set (and the same
    /// left edge) share one box. The rule is the theme's [`Theme::para_box`] (PDF, DOCX and HTML).
    pub boxed: bool,
}

/// Rules and borders of tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableRules {
    /// Draw a stroked rectangle round every cell (the table style of earlier versions).
    pub grid: bool,
    /// Fill repeated header rows with the theme's header fill.
    pub header_shade: bool,
    /// Stroke width of a single rule (above a subtotal or total).
    pub single: Emu,
    /// Stroke width of each of the two lines of a double rule (below a total).
    pub double: Emu,
    /// Clear space between the two lines of a double rule.
    pub double_gap: Emu,
    /// Colour of these rules.
    pub ink: Ink,
}

/// Clear space between the rule of a paragraph box and its text, in points (the `w:space` the DOCX writer
/// uses).
pub const BOX_PADDING_POINTS: i64 = 4;

/// How a paragraph box (a role with [`ParaStyle::boxed`]) is drawn: a stroked rectangle, no fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParaBoxStyle {
    /// Stroke width: the table rule weight `TableRules::single`, at least a quarter of a point.
    pub weight: Emu,
    /// Stroke colour: `TableRules::ink`.
    pub ink: Ink,
    /// Clear space between the rule and the text ([`BOX_PADDING_POINTS`]).
    pub padding: Emu,
}

impl ParaBoxStyle {
    /// Distance from a box edge to the text: the stroke width plus the clear space.
    ///
    /// # Errors
    /// `Limit` on length overflow.
    pub fn inset(&self) -> Result<Emu> {
        self.weight.checked_add(self.padding)
    }
}

/// The weights and colour of the rule blocks ([`Block::Rule`](tool_folio_ir::Block::Rule)), which
/// close a header or open a footer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChromeRules {
    /// Stroke width of a light rule.
    pub light: Emu,
    /// Stroke width of a medium rule.
    pub medium: Emu,
    /// Stroke width of a heavy rule.
    pub heavy: Emu,
    /// Colour of every chrome rule.
    pub ink: Ink,
}

impl ChromeRules {
    /// The stroke width of `w`.
    #[must_use]
    pub fn weight(&self, w: RuleWeight) -> Emu {
        match w {
            RuleWeight::Light => self.light,
            RuleWeight::Medium => self.medium,
            RuleWeight::Heavy => self.heavy,
        }
    }
}

/// Sizes, spacing and colours.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    /// Body text size.
    pub body_size: Emu,
    /// Heading sizes for levels 1 to 6.
    pub heading_sizes: [Emu; 6],
    /// Line height as a percentage of the font size (50 to 1000).
    pub leading_percent: i64,
    /// Space after a paragraph.
    pub para_after: Emu,
    /// Space before a heading.
    pub heading_before: Emu,
    /// Space after a heading.
    pub heading_after: Emu,
    /// Hanging indent of list items (widened when a marker needs more).
    pub list_indent: Emu,
    /// Space between a list marker and its text.
    pub marker_gap: Emu,
    /// Space after a list item other than the last.
    pub list_item_after: Emu,
    /// Padding inside a table cell.
    pub cell_padding: Emu,
    /// Width of table rules.
    pub rule_width: Emu,
    /// Colour of table rules.
    pub rule_ink: Ink,
    /// Fill of repeated header rows.
    pub header_fill: Ink,
    /// Text colour.
    pub text_ink: Ink,
    /// Hyperlink colour.
    pub link_ink: Ink,
    /// Highlight fill.
    pub highlight_ink: Ink,
    /// Size of text in headers and footers.
    pub chrome_size: Emu,
    /// Space between a header or footer and the body.
    pub chrome_gap: Emu,
    /// Indent of table-of-contents entries per heading level below 1.
    pub toc_indent: Emu,
    /// Space after a table-of-contents entry.
    pub toc_entry_after: Emu,
    /// Role names to styles; an unknown role is plain text.
    pub roles: BTreeMap<String, RoleStyle>,
    /// Family of body text and of everything else a role does not change.
    pub body_family: Family,
    /// The font a DOCX document names for [`Family::Sans`] (Arial when `None`). A sans body with a name set
    /// names it as the document default too. PDF and HTML use their own sans faces.
    pub sans_font: Option<String>,
    /// Left indent of one cell indent level.
    pub cell_indent_step: Emu,
    /// Table grid, shading and the rules of row roles.
    pub table: TableRules,
    /// Text style of the cells of a row with the given role (before the cell's own role).
    pub row_styles: BTreeMap<RowRole, RoleStyle>,
    /// Weights and colour of rule blocks.
    pub chrome_rules: ChromeRules,
    /// Draw a fill behind highlighted text; when false the text is set plain.
    pub draw_highlight: bool,
}

/// Largest table rule width, in points.
const MAX_RULE_PT: i64 = 72;
/// Largest list indent, text size and space (paragraph, heading, list, cell padding, chrome gap and
/// contents entry), in points: ten inches.
const MAX_INDENT_PT: i64 = 720;

fn pt(n: i64) -> Emu {
    Emu::from_raw(n.saturating_mul(EMU_PER_POINT))
}

impl Theme {
    /// A plain document style: 11 point body, 120 percent leading.
    #[must_use]
    pub fn standard() -> Self {
        let bold = RoleStyle {
            bold: true,
            ..RoleStyle::default()
        };
        let mut roles = BTreeMap::new();
        roles.insert("bold".to_string(), bold);
        roles.insert("strong".to_string(), bold);
        let mut row_styles = BTreeMap::new();
        row_styles.insert(RowRole::Total, bold);
        row_styles.insert(RowRole::Banner, bold);
        for (name, style) in cover_roles() {
            roles.insert(name.to_string(), style);
        }
        Self {
            body_size: pt(11),
            heading_sizes: [pt(24), pt(20), pt(16), pt(14), pt(12), pt(11)],
            leading_percent: 120,
            para_after: pt(6),
            heading_before: pt(12),
            heading_after: pt(6),
            list_indent: pt(18),
            marker_gap: pt(4),
            list_item_after: pt(2),
            cell_padding: pt(3),
            rule_width: Emu::from_raw(EMU_PER_POINT / 2),
            rule_ink: Ink::Gray(128),
            header_fill: Ink::Gray(230),
            text_ink: Ink::Gray(0),
            link_ink: Ink::Rgb(5, 99, 193),
            highlight_ink: Ink::Rgb(255, 255, 0),
            chrome_size: pt(9),
            chrome_gap: pt(6),
            toc_indent: pt(12),
            toc_entry_after: pt(2),
            roles,
            body_family: Family::Sans,
            sans_font: None,
            cell_indent_step: pt(9),
            table: TableRules {
                grid: true,
                header_shade: true,
                single: Emu::from_raw(EMU_PER_POINT / 2),
                double: Emu::from_raw(EMU_PER_POINT / 2),
                double_gap: pt(1),
                ink: Ink::Gray(0),
            },
            row_styles,
            chrome_rules: ChromeRules {
                light: Emu::from_raw(EMU_PER_POINT / 4),
                medium: Emu::from_raw(EMU_PER_POINT / 2),
                heavy: pt(1),
                ink: Ink::Gray(128),
            },
            draw_highlight: true,
        }
    }

    /// The statement style: the standard sizes with pure black text and rules, no fill of any
    /// kind (no header shading, no highlight, links in the text colour), no cell grid, so that
    /// only subtotal and total rows carry rules. Single rules are half a point, a double rule is
    /// two half-point lines a point apart. The body family stays sans; set `body_family` to
    /// `Family::Serif` for a serif document.
    #[must_use]
    pub fn formal() -> Self {
        let mut t = Self::standard();
        t.rule_ink = Ink::Gray(0);
        t.link_ink = Ink::Gray(0);
        t.header_fill = Ink::Gray(255);
        t.highlight_ink = Ink::Gray(255);
        t.draw_highlight = false;
        t.table.grid = false;
        t.table.header_shade = false;
        t.chrome_rules.ink = Ink::Gray(0);
        t
    }

    /// Check the values layout relies on.
    ///
    /// # Errors
    /// `Invalid` for a size that is not positive, a negative length or leading outside range.
    pub fn check(&self) -> Result<()> {
        let sizes_ok = self
            .heading_sizes
            .iter()
            .chain([&self.body_size, &self.chrome_size])
            .all(|s| *s > Emu::ZERO && *s <= pt(MAX_INDENT_PT))
            && self
                .roles
                .values()
                .chain(self.row_styles.values())
                .all(|r| {
                    r.size
                        .is_none_or(|s| s > Emu::ZERO && s <= pt(MAX_INDENT_PT))
                });
        let gaps_ok = [
            self.para_after,
            self.heading_before,
            self.heading_after,
            self.list_indent,
            self.marker_gap,
            self.list_item_after,
            self.cell_padding,
            self.rule_width,
            self.chrome_gap,
            self.toc_indent,
            self.toc_entry_after,
        ]
        .iter()
        .all(|g| *g >= Emu::ZERO && *g <= pt(MAX_INDENT_PT));
        let rules = &self.table;
        let rules_ok = [rules.single, rules.double, rules.double_gap]
            .iter()
            .all(|r| *r >= Emu::ZERO && *r <= pt(MAX_RULE_PT))
            && self.cell_indent_step >= Emu::ZERO
            && self.cell_indent_step <= pt(MAX_INDENT_PT)
            && self
                .roles
                .values()
                .chain(self.row_styles.values())
                .all(|r| r.para.check());
        let chrome = &self.chrome_rules;
        let chrome_ok = [chrome.light, chrome.medium, chrome.heavy]
            .iter()
            .all(|r| *r > Emu::ZERO && *r <= pt(MAX_RULE_PT));
        let bounds_ok = rules_ok
            && chrome_ok
            && self.rule_width <= pt(MAX_RULE_PT)
            && self.list_indent <= pt(MAX_INDENT_PT)
            && self.toc_indent <= pt(MAX_INDENT_PT);
        if sizes_ok && gaps_ok && bounds_ok && (50..=1000).contains(&self.leading_percent) {
            Ok(())
        } else {
            Err(FolioError::Invalid("theme value out of range"))
        }
    }

    /// The rules of subtotal and total rows are drawn inside the cell padding, so the widest of them (a
    /// single rule, or a double rule: two strokes and the gap) must not be thicker than it. `ruled` is
    /// whether the document has such a row.
    ///
    /// # Errors
    /// `Invalid` when `ruled` and the rules are thicker than the cell padding.
    pub(crate) fn check_rule_room(&self, ruled: bool) -> Result<()> {
        let tbl = self.table;
        let widest = tbl
            .single
            .max(tbl.double.checked_mul(2)?.checked_add(tbl.double_gap)?);
        if ruled && widest > self.cell_padding {
            return Err(FolioError::Invalid(
                "the table rules are thicker than the cell padding",
            ));
        }
        Ok(())
    }

    /// The rule of a paragraph box: the table rule weight and colour, with [`BOX_PADDING_POINTS`] of clear
    /// space inside it. Every writer that draws a box reads it from here.
    #[must_use]
    pub fn para_box(&self) -> ParaBoxStyle {
        ParaBoxStyle {
            weight: self.table.single.max(Emu::from_raw(EMU_PER_POINT / 4)),
            ink: self.table.ink,
            padding: pt(BOX_PADDING_POINTS),
        }
    }

    /// The regular face of the body family.
    pub(crate) fn body_slot(&self) -> FontSlot {
        FontSlot {
            family: self.body_family,
            ..FontSlot::REGULAR
        }
    }

    /// The style of text with role `role` on top of `base`.
    pub(crate) fn apply(&self, role: &str, base: Style) -> Style {
        self.roles.get(role).map_or(base, |r| apply_role(r, base))
    }

    /// The style of a cell of a row with role `row` on top of `base`.
    pub(crate) fn apply_row(&self, row: RowRole, base: Style) -> Style {
        self.row_styles
            .get(&row)
            .map_or(base, |r| apply_role(r, base))
    }

    /// The paragraph style of role `role` (plain for an unknown role).
    pub(crate) fn para_style(&self, role: &str) -> ParaStyle {
        self.roles.get(role).map(|r| r.para).unwrap_or_default()
    }
}

/// The cover-page roles of the standard theme: a bold 28 point title, a 16 point subtitle, a 12 point
/// date and 12 point party lines, each centred.
fn cover_roles() -> [(&'static str, RoleStyle); 4] {
    let line = |bold: bool, size: i64, after: i64| RoleStyle {
        bold,
        size: Some(pt(size)),
        para: ParaStyle {
            align: Some(Align::Center),
            space_after: Some(pt(after)),
            ..ParaStyle::default()
        },
        ..RoleStyle::default()
    };
    [
        (COVER_TITLE_ROLE, line(true, 28, 12)),
        (COVER_SUBTITLE_ROLE, line(false, 16, 12)),
        (COVER_DATE_ROLE, line(false, 12, 24)),
        (COVER_PARTY_ROLE, line(false, 12, 6)),
    ]
}

fn apply_role(r: &RoleStyle, base: Style) -> Style {
    let mut slot = base.slot;
    slot.bold |= r.bold;
    slot.italic |= r.italic;
    if let Some(f) = r.family {
        slot.family = f;
    }
    Style {
        slot,
        size: r.size.unwrap_or(base.size),
        ink: r.ink.unwrap_or(base.ink),
        underline: base.underline || r.underline,
    }
}

impl ParaStyle {
    /// The values layout relies on: indents and spaces within range, a positive leading.
    fn check(&self) -> bool {
        let max = pt(MAX_INDENT_PT);
        let first_ok = self
            .indent_left
            .checked_add(self.first_line)
            .is_ok_and(|x| x >= Emu::ZERO && x <= max);
        let space = |s: Option<Emu>| s.is_none_or(|v| v >= Emu::ZERO && v <= max);
        self.indent_left >= Emu::ZERO
            && self.indent_left <= max
            && self.first_line.raw().abs() <= max.raw()
            && first_ok
            && space(self.space_before)
            && space(self.space_after)
            && self.leading.is_none_or(|l| l > Emu::ZERO && l <= max)
    }
}

/// Resolved text style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Style {
    pub(crate) slot: FontSlot,
    pub(crate) size: Emu,
    pub(crate) ink: Ink,
    pub(crate) underline: bool,
}

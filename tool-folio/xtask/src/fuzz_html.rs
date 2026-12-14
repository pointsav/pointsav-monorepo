// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The `html` fuzz kind: the bytes of a mutant are a program for a document generator (block
//! kinds, hostile text, link targets, table shapes), so every mutant is a different small IR
//! document. Rendering must not panic, must be byte-identical when repeated, and every output
//! must be balanced, script-free and carry the policy `<meta>`.

use tool_folio_core::{Emu, Limits};
use tool_folio_html::{render_html, RenderOptions};
use tool_folio_ir::{
    Align, Block, Body, BreakKind, Cell, CellValue, ColWidth, ColumnSpec, Document, FieldKind,
    Heading, Image, ImageFormat, Inline, List, Margins, Meta, PageSetup, Pagination, Para, Row,
    RowRole, Section, Table,
};
use tool_folio_layout::{Family, ParaStyle, RoleStyle, Theme};

const JPEG: &[u8] = include_bytes!("../../crates/pdf/tests/data/rgb-baseline.jpg");
const PNG: &[u8] = include_bytes!("../../crates/pdf/tests/data/gray16-trns.png");

/// Text pieces that stress escaping and markup injection.
const NASTY: [&str; 10] = [
    "plain",
    "<script>alert(1)</script>",
    "\"><img src=x onerror=alert(1)>",
    "a & b < c > d ' e",
    "javascript:alert(1)",
    "\u{0}\u{1}\u{FFFF}\u{E9}\u{20AC}",
    "</style><b>",
    "x~2 y",
    "h-1",
    "",
];

/// Link targets: allowed, refused and hostile.
const LINKS: [&str; 12] = [
    "https://a.example/x?y=1&z=2",
    "#frag",
    "page.html",
    "javascript:alert(1)",
    "data:text/html,<b>",
    "//evil.example",
    "JaVaScRiPt:alert(1)",
    "https://a.example/\"onmouseover=\"x",
    "#h-1",
    "#a \"b\"",
    "mailto:a@b.example",
    "",
];

/// A reader over the program bytes; past the end it yields zeros.
struct Prog<'a> {
    data: &'a [u8],
    at: usize,
}

impl Prog<'_> {
    fn next(&mut self) -> usize {
        let v = self.data.get(self.at).copied().unwrap_or(0);
        self.at = self.at.saturating_add(1);
        usize::from(v)
    }

    fn below(&mut self, n: usize) -> usize {
        self.next().checked_rem(n).unwrap_or(0)
    }

    fn text(&mut self) -> String {
        let i = self.below(NASTY.len());
        NASTY.get(i).copied().unwrap_or("").to_string()
    }

    fn inlines(&mut self) -> Vec<Inline> {
        let mut v = Vec::new();
        for _ in 0..self.below(4) {
            let kind = self.below(6);
            let t = self.text();
            v.push(match kind {
                0 => Inline::Text(t),
                1 => Inline::Run {
                    role: if self.below(2) == 0 {
                        "bold".into()
                    } else {
                        t.clone()
                    },
                    text: t,
                },
                2 => Inline::Link {
                    target: LINKS
                        .get(self.below(LINKS.len()))
                        .copied()
                        .unwrap_or("")
                        .into(),
                    text: t,
                },
                3 => Inline::Anchor(t),
                4 => Inline::Highlight(t),
                _ => Inline::FieldRef(FieldKind::Page),
            });
        }
        v
    }

    fn table(&mut self) -> Table {
        let columns = u32::try_from(self.below(4).saturating_add(1)).unwrap_or(1);
        let mut rows = Vec::new();
        for _ in 0..self.below(4) {
            rows.push(self.row(columns));
        }
        let specs = if self.below(2) == 0 {
            Vec::new()
        } else {
            (0..columns).map(|_| self.spec()).collect()
        };
        let rules_from_col = match self.below(3) {
            0 => {
                Some(u32::try_from(self.below(usize::try_from(columns).unwrap_or(1))).unwrap_or(0))
            }
            _ => None,
        };
        Table {
            columns,
            column_specs: specs,
            repeat_header_rows: u32::try_from(self.below(3)).unwrap_or(0),
            rows,
            rules_from_col,
        }
    }

    fn spec(&mut self) -> ColumnSpec {
        let width = match self.below(3) {
            0 => ColWidth::Auto,
            1 => ColWidth::Percent(
                u32::try_from(self.below(5000))
                    .unwrap_or(1)
                    .saturating_add(1),
            ),
            _ => ColWidth::Fixed(
                Emu::from_points(i64::try_from(self.below(200)).unwrap_or(1)).unwrap_or(Emu::ZERO),
            ),
        };
        let align = [
            None,
            Some(Align::Left),
            Some(Align::Right),
            Some(Align::Center),
        ]
        .get(self.below(4))
        .copied()
        .flatten();
        ColumnSpec { width, align }
    }

    fn row(&mut self, columns: u32) -> Row {
        let mut cells = Vec::new();
        let mut left = columns;
        while left > 0 {
            let span = u32::try_from(
                self.below(usize::try_from(left).unwrap_or(1))
                    .saturating_add(1),
            )
            .unwrap_or(1)
            .min(left);
            left = left.saturating_sub(span);
            let value = match self.below(5) {
                0 => CellValue::Text(self.text()),
                1 => CellValue::Number("-12.50".into()),
                2 => CellValue::Bool(true),
                3 => CellValue::Date("2026-01-31".into()),
                _ => CellValue::Empty,
            };
            cells.push(Cell {
                value,
                span,
                role: self.text(),
                align: None,
                indent: u8::try_from(self.below(10)).unwrap_or(0),
            });
        }
        let role = [
            RowRole::Body,
            RowRole::Opening,
            RowRole::Subtotal,
            RowRole::Total,
            RowRole::Banner,
        ]
        .get(self.below(5))
        .copied()
        .unwrap_or(RowRole::Body);
        Row {
            cells,
            can_split: self.below(2) == 0,
            role,
        }
    }

    fn image(&mut self) -> Block {
        let png = self.below(2) == 0;
        Block::Image(Image {
            alt_text: self.text(),
            decorative: self.below(2) == 0,
            format: if png {
                ImageFormat::Png
            } else {
                ImageFormat::Jpeg
            },
            data: if png { PNG.to_vec() } else { JPEG.to_vec() },
            width: None,
            height: None,
        })
    }

    fn block(&mut self) -> Block {
        match self.below(9) {
            0 => Block::Para(Para {
                role: self.text(),
                inlines: self.inlines(),
                pagination: Pagination {
                    keep_with_next: self.below(2) == 0,
                    widow_orphan: false,
                    page_break_before: self.below(2) == 0,
                },
                align: [
                    None,
                    Some(Align::Left),
                    Some(Align::Right),
                    Some(Align::Center),
                    Some(Align::Justify),
                ]
                .get(self.below(5))
                .copied()
                .flatten(),
            }),
            8 => Block::Spacer(Emu::from_raw(
                i64::try_from(self.below(800))
                    .unwrap_or(0)
                    .saturating_mul(tool_folio_core::EMU_PER_POINT)
                    .saturating_add(i64::try_from(self.below(12700)).unwrap_or(0)),
            )),
            1 => Block::Heading(Heading {
                level: u8::try_from(self.below(7)).unwrap_or(1),
                inlines: self.inlines(),
                pagination: Pagination::default(),
            }),
            2 => Block::List(List {
                numbering: 1,
                ordered: self.below(2) == 0,
                items: (0..self.below(3)).map(|_| self.inlines()).collect(),
            }),
            3 => Block::Table(self.table()),
            4 => Block::Break(if self.below(2) == 0 {
                BreakKind::Page
            } else {
                BreakKind::Line
            }),
            5 => Block::Field(FieldKind::Toc),
            6 => self.image(),
            _ => Block::Field(FieldKind::Page),
        }
    }
}

/// Build one document from program bytes.
fn build(data: &[u8]) -> Document {
    let mut p = Prog { data, at: 0 };
    let page = PageSetup {
        width: Emu::from_inches(8).unwrap_or(Emu::ZERO),
        height: Emu::from_inches(11).unwrap_or(Emu::ZERO),
        margin: Emu::from_inches(1).unwrap_or(Emu::ZERO),
    };
    let mut sections = Vec::new();
    // A program whose first byte has bit 2 set gives every second section its own margin on each side.
    let sided = data.first().is_some_and(|b| b & 4 != 0);
    for i in 0..p.below(3).saturating_add(1) {
        let blocks = (0..p.below(7)).map(|_| p.block()).collect();
        let mut s = Section::new(page, blocks);
        if sided && i % 2 == 1 {
            let pt = |n: i64| Emu::from_raw(n.saturating_mul(tool_folio_core::EMU_PER_POINT));
            s.margins = Some(Margins {
                top: pt(20),
                right: pt(30),
                bottom: pt(40),
                left: pt(50),
            });
        }
        if p.below(3) == 0 {
            s.header = vec![p.block()];
            s.footer = vec![p.block()];
        }
        sections.push(s);
    }
    Document {
        meta: Meta {
            title: p.text(),
            author: p.text(),
            date: "2026-01-02".into(),
            lang: "en".into(),
        },
        body: Body::Flow(sections),
    }
}

/// A role style from one byte: bold always, the rest by bits.
fn role_style(b: u8) -> RoleStyle {
    let pt = |n: i64| Emu::from_raw(n.saturating_mul(tool_folio_core::EMU_PER_POINT));
    RoleStyle {
        bold: true,
        italic: b & 1 != 0,
        underline: b & 2 != 0,
        family: match b >> 2 & 3 {
            1 => Some(Family::Sans),
            2 => Some(Family::Serif),
            _ => None,
        },
        para: if b & 16 == 0 {
            ParaStyle::default()
        } else {
            ParaStyle {
                align: Some(Align::Justify),
                indent_left: pt(i64::from(b >> 5)),
                first_line: pt(i64::from(b >> 6).saturating_neg()),
                space_before: Some(pt(1)),
                space_after: Some(pt(2)),
                leading: Some(pt(14)),
                keep_with_next: b & 32 != 0,
                keep_lines: b & 64 != 0,
                boxed: b & 128 != 0,
            }
        },
        ..RoleStyle::default()
    }
}

/// Render the document the mutant describes and check the invariants; a failed check panics.
pub(crate) fn exercise(data: &[u8]) {
    let doc = build(data);
    let opts = RenderOptions {
        limits: Limits::default().with_max_file_bytes(1 << 22),
    };
    let mut theme = if data.first().is_some_and(|b| b % 2 == 0) {
        Theme::formal()
    } else {
        Theme::standard()
    };
    if data.get(1).is_some_and(|b| b % 3 == 0) {
        theme.body_family = Family::Serif;
    }
    // Every hostile text is also a defined role, so role names reach classes and the stylesheet;
    // the program bytes also choose each role's italic, underline, family and paragraph settings.
    for (i, name) in NASTY.iter().enumerate() {
        let b = data.get(i.saturating_add(2)).copied().unwrap_or(0);
        theme.roles.insert((*name).to_string(), role_style(b));
    }
    if let Ok(first) = render_html(&doc, &theme, &opts) {
        let verdict = crate::fuzz_html_check::check(&first);
        assert!(verdict.is_ok(), "output check failed: {verdict:?}");
        assert_eq!(
            render_html(&doc, &theme, &opts).ok().as_deref(),
            Some(first.as_str())
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{build, exercise};
    use tool_folio_core::Limits;
    use tool_folio_html::{render_html, RenderOptions};
    use tool_folio_layout::Theme;

    /// A generator whose documents all fail validation would fuzz nothing: a fair share of
    /// program bytes must give a document that renders.
    // REQ: FOLIO-REQ-107
    #[test]
    fn a_fair_share_of_generated_documents_render() {
        let mut state = 12345_u64;
        let mut ok = 0_usize;
        for _ in 0..400 {
            let bytes: Vec<u8> = (0..64)
                .map(|_| {
                    state = state
                        .wrapping_mul(0x5851_F42D_4C95_7F2D)
                        .wrapping_add(0x1405_7B7E_F767_814F);
                    state.to_be_bytes().first().copied().unwrap_or(0)
                })
                .collect();
            exercise(&bytes);
            let opts = RenderOptions {
                limits: Limits::default(),
            };
            if render_html(&build(&bytes), &Theme::standard(), &opts).is_ok() {
                ok = ok.saturating_add(1);
            }
        }
        assert!(ok >= 40, "only {ok} of 400 rendered");
    }
}

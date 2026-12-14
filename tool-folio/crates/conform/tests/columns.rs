// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Cross-consumer check for table column specs (task F5.9): for random specs on pages of any size
//! (including ones that are not a whole number of twips), the widths layout resolves and the
//! `w:gridCol` widths the DOCX writer emits are the same columns, the DOCX edges being the layout
//! edges rounded half up to twips.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::too_many_lines
)]

use tool_folio_codec::ZipArchive;
use tool_folio_core::{Emu, Limits};
use tool_folio_docx::render_docx;
use tool_folio_ir::{
    Align, Block, Body, Cell, CellValue, ColWidth, ColumnSpec, Document, Meta, PageSetup, Row,
    Section, Table,
};
use tool_folio_layout::{layout, BlockKind, Fonts, Options, Theme};

/// xorshift64*.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) % n.max(1) as u64) as usize
    }
}

fn random_table(r: &mut Rng, content: i64) -> Table {
    let cols = 1 + r.below(5);
    let mut specs = Vec::new();
    let mut left = 10_000_u32;
    for c in 0..cols {
        let rest = (cols - c) as u32;
        let width = match r.below(3) {
            0 => ColWidth::Auto,
            1 => {
                let share = (left / rest).max(2);
                let p = (share / 2 + r.below(share as usize / 2 + 1) as u32).max(1);
                left = left.saturating_sub(p);
                ColWidth::Percent(p)
            }
            _ => ColWidth::Fixed(Emu::from_raw(
                content / 8 + r.below((content / 6) as usize) as i64,
            )),
        };
        let align = [
            None,
            Some(Align::Left),
            Some(Align::Right),
            Some(Align::Center),
        ][r.below(4)];
        specs.push(ColumnSpec { width, align });
    }
    let t = |specs: Vec<ColumnSpec>| Table {
        columns: cols as u32,
        column_specs: specs,
        repeat_header_rows: 0,
        rows: vec![Row {
            cells: (0..cols)
                .map(|i| Cell {
                    value: CellValue::Text(format!("c{i}")),
                    span: 1,
                    role: String::new(),
                    align: None,
                    indent: 0,
                })
                .collect(),
            can_split: true,
            role: tool_folio_ir::RowRole::Body,
        }],
        rules_from_col: None,
    };
    let good = {
        let table = t(specs.clone());
        tool_folio_ir::column_edges(&table, Emu::from_raw(content))
            .is_ok_and(|e| e.windows(2).all(|w| w[1].raw() - w[0].raw() >= 40 * 12700))
    };
    if good {
        t(specs)
    } else {
        t(vec![
            ColumnSpec {
                width: ColWidth::Auto,
                align: None
            };
            cols
        ])
    }
}

fn grids(docx: &[u8]) -> Vec<Vec<i64>> {
    let z = ZipArchive::parse(docx, &Limits::default()).unwrap();
    let xml = String::from_utf8(z.read(z.find("word/document.xml").unwrap()).unwrap()).unwrap();
    xml.split("<w:tblGrid>")
        .skip(1)
        .map(|g| {
            g[..g.find("</w:tblGrid>").unwrap()]
                .split("w:w=\"")
                .skip(1)
                .map(|p| p.split('"').next().unwrap().parse().unwrap())
                .collect()
        })
        .collect()
}

// REQ: FOLIO-REQ-096
#[test]
fn layout_and_docx_resolve_random_column_specs_to_the_same_columns() {
    let mut compared = 0;
    for seed in 1..=300_u64 {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        // Page sides and margins in raw EMU, so most are not whole twips.
        let width = 635 * (7000 + r.below(8000) as i64) + r.below(635) as i64;
        let margin = 635 * (400 + r.below(1500) as i64) + r.below(635) as i64;
        let content = width - 2 * margin;
        let tables: Vec<Table> = (0..=r.below(2))
            .map(|_| random_table(&mut r, content))
            .collect();
        let d = Document {
            meta: Meta {
                title: "T".into(),
                author: "A".into(),
                date: "2026-11-29".into(),
                lang: "en".into(),
            },
            body: Body::Flow(vec![Section::new(
                PageSetup {
                    width: Emu::from_raw(width),
                    height: Emu::from_raw(635 * 15840),
                    margin: Emu::from_raw(margin),
                },
                tables.iter().cloned().map(Block::Table).collect(),
            )]),
        };
        let tree = layout(&d, &Fonts::std14(), &Theme::standard(), &Options::default()).unwrap();
        let docx = grids(&render_docx(&d, &Limits::default()).unwrap());
        let laid: Vec<Vec<Emu>> = tree
            .blocks
            .iter()
            .filter_map(|b| match &b.kind {
                BlockKind::Table(i) => Some(i.widths.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(laid.len(), docx.len(), "seed {seed}");
        for (widths, grid) in laid.iter().zip(&docx) {
            // Layout edges rounded half up to twips; each grid column is the difference.
            let mut edge = 0_i64;
            let mut prev = 0_i64;
            let mut want = Vec::new();
            for w in widths {
                edge += w.raw();
                let tw = (edge + 317) / 635;
                want.push(tw - prev);
                prev = tw;
            }
            assert_eq!(&want, grid, "seed {seed}");
            compared += 1;
        }
    }
    assert!(compared > 300, "{compared} tables compared");
}

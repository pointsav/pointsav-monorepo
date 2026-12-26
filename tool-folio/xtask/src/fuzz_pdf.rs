// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The `pdf` fuzz kind: the mutant is a PDF part. Merging it (twice, as two parts) with
//! `merge_pdfs` must not panic and must give the same answer twice. It is also offered as the only
//! section of a binder (`assemble_binder`, with a section title made of the printable bytes of the
//! mutant, so parentheses, backslashes and quotes reach the string writers), with the same two
//! requirements, once with the standard 14 faces and once with the embedded Tinos faces (so the
//! embedded button label path is run too), and once more as the cover and two sections of a binder
//! that uses the option paths (front matter, a slip list with a group, columns, an indent, a note
//! and a page-linked line, a masthead and footer, a boxed active row with a lead, a 54 by 14
//! button on the left and at a fixed x leading to the first slip sheet, outline entries at the
//! row page); the group label, the note, the page column and the lead are each taken from a
//! different window of the mutant (where its mutations land) with parentheses and backslashes
//! around them, so the string writers of those paths see varied hostile text. Half
//! the mutants have their trailer `/ID` recomputed first, so a change that keeps the file length
//! reaches the structure checks behind the strict reader's checksum.

use tool_folio_codec::sha256;
use tool_folio_core::{Emu, Limits, EMU_PER_POINT};
use tool_folio_layout::{Fonts, Theme};
use tool_folio_pdf::{
    assemble_binder, merge_pdfs, ActiveRow, Binder, BinderOptions, BinderSection, IndexPlacement,
    IndexStyle, IndexTarget, MergeOptions, MergePart, OutlineTarget, SlipEntry, SlipStyle,
    SlipTarget,
};

/// Recompute the trailer `/ID` (the first 16 bytes of the SHA-256 of everything before the
/// cross-reference table) of a mutant, where the layout still allows it.
pub(crate) fn repair_id(v: &mut [u8]) {
    let Some(x) = v.windows(6).rposition(|w| w == b"\nxref\n") else {
        return;
    };
    let Some(at) = v.windows(6).rposition(|w| w == b"/ID [<") else {
        return;
    };
    let body_end = x.saturating_add(1);
    let mut hex = Vec::with_capacity(32);
    for b in sha256(v.get(..body_end).unwrap_or(&[])).iter().take(16) {
        hex.extend_from_slice(format!("{b:02X}").as_bytes());
    }
    let first = at.saturating_add(6);
    let second = first.saturating_add(35);
    for start in [first, second] {
        if let Some(slot) = v.get_mut(start..start.saturating_add(32)) {
            slot.copy_from_slice(&hex);
        }
    }
}

/// Run one mutant; a panic here is the gate's failure.
pub(crate) fn exercise(data: &[u8]) {
    let opts = MergeOptions {
        limits: crate::fuzz::tight(),
        ..MergeOptions::default()
    };
    let parts = [
        MergePart {
            title: "One",
            bytes: data,
        },
        MergePart {
            title: "Two",
            bytes: data,
        },
    ];
    let first = merge_pdfs(&parts, &opts);
    let second = merge_pdfs(&parts, &opts);
    assert_eq!(first, second, "merge is not deterministic");
    binder(data);
}

/// The mutant as the one section of a binder, with the standard 14 faces and with Tinos, and as
/// the parts of a binder that uses the option paths.
fn binder(data: &[u8]) {
    binder_with(data, &Fonts::std14());
    binder_options(data, &Fonts::std14());
    let tinos = Fonts::tinos(&Limits::default());
    assert!(tinos.is_ok(), "the embedded Tinos faces do not load");
    if let Ok(fonts) = tinos {
        binder_with(data, &fonts);
    }
}

/// A section title made of the printable bytes of the mutant.
fn title_of(data: &[u8]) -> String {
    let title: String = data
        .iter()
        .filter(|b| b.is_ascii_graphic())
        .take(24)
        .map(|b| char::from(*b))
        .collect();
    format!("T{title}")
}

fn binder_with(data: &[u8], fonts: &Fonts<'_>) {
    let title = title_of(data);
    let sections = [BinderSection::new(&title, data).with_subtitle("Fuzz")];
    let b = Binder::new(&title, &sections)
        .with_options(BinderOptions::default().with_limits(crate::fuzz::tight()));
    let theme = Theme::standard();
    let first = assemble_binder(&b, fonts, &theme);
    let second = assemble_binder(&b, fonts, &theme);
    assert_eq!(first, second, "binder is not deterministic");
}

/// Printable bytes of the mutant from a window starting `at` sixths of the way in (so the windows
/// fall in the body, where mutations land, not on the fixed file header), wrapped in `open` and
/// `close` (parentheses and backslashes, which the string writers must escape).
fn window(data: &[u8], at: usize, (open, close): (&str, &str)) -> String {
    let start = data.len().saturating_mul(at) / 6;
    let text: String = data
        .get(start..)
        .unwrap_or(&[])
        .iter()
        .filter(|b| b.is_ascii_graphic())
        .take(16)
        .map(|b| char::from(*b))
        .collect();
    format!("{open}{text}{close}")
}

fn pt(p: i64) -> Emu {
    Emu::from_raw(p.saturating_mul(EMU_PER_POINT))
}

/// The mutant as the cover (front matter, with an outline entry) and as two listed sections of a
/// binder that uses the option paths; the title carries the mutant's printable bytes into the
/// section titles, the masthead and the footer, and four other windows of the mutant give the
/// group label, the note, the page column and the lead.
fn binder_options(data: &[u8], fonts: &Fonts<'_>) {
    let title = title_of(data);
    let group = window(data, 1, ("G(", ")\\"));
    let note = window(data, 2, ("\\(", ")"));
    let page = window(data, 3, ("p\\", "("));
    let lead = window(data, 4, (")", "\\ "));
    let sections = [
        BinderSection::front_matter("Cover", data).with_outline_entry(true),
        BinderSection::new(&title, data)
            .with_subtitle("Fuzz")
            .with_index(IndexPlacement::Left),
        BinderSection::new("Two", data)
            .with_label(&title)
            .with_index(IndexPlacement::FixedX(pt(10))),
    ];
    let rows = [
        SlipEntry::group(&group).with_rule(),
        SlipEntry::section(1).with_label("1").with_page(&page),
        SlipEntry::section(2).with_indent().with_note(&note),
        SlipEntry::rule(),
        SlipEntry::line(&title).with_target(SlipTarget::Page {
            section: 0,
            page: 0,
        }),
    ];
    let style = SlipStyle::default()
        .with_sub_line(&title)
        .with_rule(true)
        .with_footer(&title)
        .with_active(
            ActiveRow::default()
                .with_box(true)
                .with_bold(true)
                .with_lead(Some(&lead)),
        );
    let o = BinderOptions::default()
        .with_limits(crate::fuzz::tight())
        .with_slip_style(style)
        .with_index_style(
            IndexStyle::default()
                .with_size(pt(54), pt(14))
                .with_inset_bottom(pt(14)),
        )
        .with_index_target(IndexTarget::FirstSlipSheet)
        .with_outline_target(OutlineTarget::RowPage);
    let b = Binder::new(&title, &sections)
        .with_slip_list(&rows)
        .with_options(o);
    let theme = Theme::standard();
    let first = assemble_binder(&b, fonts, &theme);
    let second = assemble_binder(&b, fonts, &theme);
    assert_eq!(first, second, "binder with options is not deterministic");
}

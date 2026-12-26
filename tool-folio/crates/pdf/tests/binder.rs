// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Binder assembly (task F7.2): sections rendered by `render_pdf`, joined with `assemble_binder`,
//! and the result read back with the test reader of `common` (an independent reader: it shares no
//! code with the crate's strict reader). Links are checked by parsing the output bytes; no PDF
//! viewer or validator was available.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::panic,
    clippy::expect_used,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::items_after_statements,
    clippy::format_collect,
    clippy::similar_names
)]

mod common;

use common::{forge_objects, swap, Pdf, V};
use std::collections::BTreeMap;
use tool_folio_codec::sha256;
use tool_folio_core::{Emu, FolioError, Limits};
use tool_folio_ir::{
    Block, Body, BreakKind, Document, Heading, Inline, Meta, PageSetup, Pagination, Para, Section,
};
use tool_folio_layout::{Fonts, Theme};
use tool_folio_pdf::{
    assemble_binder, merge_pdfs, render_pdf, Binder, BinderOptions, BinderSection, Info,
    MergeOptions, MergePart, PdfA, RenderOptions,
};

fn pts(n: i64) -> Emu {
    Emu::from_points(n).unwrap()
}

fn t(s: &str) -> Inline {
    Inline::Text(s.into())
}

fn para(i: Vec<Inline>) -> Block {
    Block::Para(Para {
        role: String::new(),
        inlines: i,
        pagination: Pagination::default(),
        align: None,
    })
}

fn heading(level: u8, i: Vec<Inline>) -> Block {
    Block::Heading(Heading {
        level,
        inlines: i,
        pagination: Pagination::default(),
    })
}

/// A synthetic section of `extra` filler paragraphs on a 400 by 500 point page with 60 point
/// margins (a bottom margin deeper than the button band).
fn section_doc(name: &str, extra: usize) -> Document {
    let mut blocks = vec![
        heading(1, vec![t(&format!("Section {name}"))]),
        para(vec![
            t("See the "),
            Inline::Link {
                target: "#note".into(),
                text: "note".into(),
            },
            t("."),
        ]),
    ];
    for k in 0..extra {
        blocks.push(para(vec![t(&format!(
            "Filler paragraph {k} of section {name}: alpha bravo charlie delta echo foxtrot golf."
        ))]));
    }
    blocks.push(heading(
        2,
        vec![Inline::Anchor("note".into()), t(&format!("Note {name}"))],
    ));
    Document {
        meta: Meta {
            title: format!("Synthetic section {name}"),
            author: "Synthetic Author".into(),
            date: "2026-01-02".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: pts(400),
                height: pts(500),
                margin: pts(60),
            },
            blocks,
        )]),
    }
}

fn render(d: &Document, fonts: &Fonts<'_>, opts: &RenderOptions) -> Vec<u8> {
    render_pdf(d, fonts, &Theme::standard(), opts).unwrap()
}

/// Three sections of one, many and a few pages.
fn three(fonts: &Fonts<'_>, opts: &RenderOptions) -> Vec<Vec<u8>> {
    vec![
        render(&section_doc("A", 0), fonts, opts),
        render(&section_doc("B", 26), fonts, opts),
        render(&section_doc("C", 9), fonts, opts),
    ]
}

fn info() -> Info {
    Info {
        title: Some("Synthetic binder".into()),
        author: Some("Synthetic Author".into()),
        creation_date: Some("2026-02-03".into()),
        lang: Some("en".into()),
        ..Info::default()
    }
}

fn options() -> BinderOptions {
    BinderOptions::default().with_info(info())
}

const NAMES: [&str; 3] = ["Alpha entity", "Beta entity", "Gamma entity"];

fn sections(bytes: &[Vec<u8>]) -> Vec<BinderSection<'_>> {
    vec![
        BinderSection::new(NAMES[0], &bytes[0]).with_subtitle("Opening schedule"),
        BinderSection::new(NAMES[1], &bytes[1])
            .with_label("and Beta partners")
            .with_subtitle("Main schedules"),
        BinderSection::new(NAMES[2], &bytes[2]),
    ]
}

fn build(bytes: &[Vec<u8>], opts: BinderOptions, fonts: &Fonts<'_>) -> Vec<u8> {
    let secs = sections(bytes);
    let binder = Binder::new("Synthetic package", &secs).with_options(opts);
    assemble_binder(&binder, fonts, &Theme::standard()).unwrap()
}

fn binder_std14() -> (Vec<Vec<u8>>, Vec<u8>) {
    let f = Fonts::std14();
    let bytes = three(&f, &RenderOptions::default());
    let out = build(&bytes, options(), &f);
    (bytes, out)
}

fn text_of(v: &V) -> String {
    match v {
        V::Str(s) if s.starts_with(&[0xFE, 0xFF]) => {
            let u: Vec<u16> = s[2..]
                .chunks(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16(&u).unwrap()
        }
        V::Str(s) => String::from_utf8(s.clone()).unwrap(),
        other => panic!("not a string: {other:?}"),
    }
}

/// `(title, page index of its destination, children)` of an outline level.
#[derive(Debug, PartialEq)]
struct Mark(String, usize, Vec<Mark>);

fn outline_level(pdf: &Pdf, first: Option<&V>, pages: &[usize]) -> Vec<Mark> {
    let mut out = Vec::new();
    let mut cur = first.map(V::rf);
    while let Some(id) = cur {
        let d = pdf.obj(id);
        let dest = d.get("Dest").unwrap().arr()[0].rf();
        let page = pages.iter().position(|p| *p == dest).unwrap();
        let kids = outline_level(pdf, d.get("First"), pages);
        if !kids.is_empty() {
            assert_eq!(d.get("Count").unwrap().int(), count(&kids) as i64);
        }
        out.push(Mark(text_of(d.get("Title").unwrap()), page, kids));
        cur = d.get("Next").map(V::rf);
    }
    out
}

fn count(m: &[Mark]) -> usize {
    m.iter().map(|k| 1 + count(&k.2)).sum()
}

fn outline(pdf: &Pdf) -> Vec<Mark> {
    let cat = pdf.catalog();
    let Some(root) = cat.get("Outlines") else {
        return Vec::new();
    };
    let r = pdf.obj(root.rf());
    let pages = pdf.pages();
    let marks = outline_level(pdf, r.get("First"), &pages);
    assert_eq!(r.get("Count").unwrap().int(), count(&marks) as i64);
    marks
}

fn names_tree(pdf: &Pdf) -> BTreeMap<Vec<u8>, usize> {
    let cat = pdf.catalog();
    let mut out = BTreeMap::new();
    let Some(names) = cat.get("Names") else {
        return out;
    };
    let pages = pdf.pages();
    let tree = pdf.obj(names.get("Dests").unwrap().rf());
    for pair in tree.get("Names").unwrap().arr().chunks(2) {
        let V::Str(k) = &pair[0] else { panic!() };
        let page = pages
            .iter()
            .position(|p| *p == pair[1].arr()[0].rf())
            .unwrap();
        out.insert(k.clone(), page);
    }
    out
}

/// Every content stream of a page, in order (`/Contents` is one stream or an array of them).
fn streams(pdf: &Pdf, page: usize) -> Vec<Vec<u8>> {
    let d = pdf.obj(page);
    match d.get("Contents").unwrap() {
        V::Ref(r) => vec![pdf.stream(*r).to_vec()],
        V::Arr(a) => a.iter().map(|r| pdf.stream(r.rf()).to_vec()).collect(),
        other => panic!("{other:?}"),
    }
}

fn annots(pdf: &Pdf, page: usize) -> Vec<V> {
    pdf.obj(page)
        .get("Annots")
        .map(|a| a.arr().iter().map(|r| pdf.obj(r.rf())).collect())
        .unwrap_or_default()
}

/// The INDEX links of a page: those whose `GoTo` has an explicit destination array (the part's own
/// internal links go to named destinations).
fn index_links(pdf: &Pdf, page: usize) -> Vec<V> {
    annots(pdf, page)
        .into_iter()
        .filter(|a| matches!(a.get("A").and_then(|x| x.get("D")), Some(V::Arr(_))))
        .collect()
}

fn num(v: &V) -> f64 {
    match v {
        V::Int(i) => *i as f64,
        V::Real(r) => *r,
        other => panic!("{other:?}"),
    }
}

fn rect(a: &V) -> Vec<f64> {
    a.get("Rect").unwrap().arr().iter().map(num).collect()
}

/// The page indices of the slip sheets and of each section's first page, from the layout of the
/// three synthetic parts: a slip sheet, then the section's pages.
fn layout(parts: &[Vec<u8>]) -> (Vec<usize>, Vec<usize>) {
    let (mut slips, mut firsts, mut at) = (Vec::new(), Vec::new(), 0);
    for p in parts {
        slips.push(at);
        firsts.push(at + 1);
        at += 1 + Pdf::parse(p.clone()).pages().len();
    }
    (slips, firsts)
}

// REQ: FOLIO-REQ-200
#[test]
fn a_slip_sheet_comes_before_each_section_and_the_section_pages_keep_their_content() {
    let (parts, out) = binder_std14();
    let pdf = Pdf::parse(out);
    let pages = pdf.pages();
    let counts: Vec<usize> = parts
        .iter()
        .map(|p| Pdf::parse(p.clone()).pages().len())
        .collect();
    assert!(
        counts[0] == 1 && counts[1] > 2 && counts[2] > 1,
        "{counts:?}"
    );
    assert_eq!(pages.len(), counts.iter().sum::<usize>() + 3);
    let (slips, firsts) = layout(&parts);
    let names = names_tree(&pdf);
    for (k, at) in slips.iter().enumerate() {
        // The slip sheet is the page the destination `part1:slip-k` names, Letter portrait.
        assert_eq!(names[format!("part1:slip-{k}").as_bytes()], *at, "slip {k}");
        let b = pdf.obj(pages[*at]).get("MediaBox").unwrap().arr().to_vec();
        assert_eq!((num(&b[2]), num(&b[3])), (612.0, 792.0));
        // The section's pages follow, with the content stream the part wrote first.
        let src = Pdf::parse(parts[k].clone());
        for (i, sp) in src.pages().iter().enumerate() {
            let own = src
                .stream(src.obj(*sp).get("Contents").unwrap().rf())
                .to_vec();
            let merged = streams(&pdf, pages[firsts[k] + i]);
            assert_eq!(merged.len(), 2, "section {k} page {i}");
            assert_eq!(merged[0], own, "section {k} page {i}");
        }
    }
    // No other page is a slip sheet.
    assert_eq!(names.keys().filter(|k| k.starts_with(b"part1:")).count(), 3);
}

// REQ: FOLIO-REQ-201
#[test]
fn the_active_section_is_marked_and_the_others_are_links_to_their_slip_sheets() {
    let (parts, out) = binder_std14();
    let pdf = Pdf::parse(out);
    let pages = pdf.pages();
    let (slips, _) = layout(&parts);
    let names = names_tree(&pdf);
    // Lines per section entry on a slip sheet: title, label, subtitle.
    let lines = [2_usize, 3, 1];
    for (k, at) in slips.iter().enumerate() {
        let mut targets = Vec::new();
        for a in annots(&pdf, pages[*at]) {
            let act = a.get("A").unwrap();
            assert_eq!(act.get("S").unwrap().name(), "GoTo");
            let V::Str(name) = act.get("D").unwrap() else {
                panic!()
            };
            // Each link goes to a slip sheet, through the name under the slip part's prefix.
            let page = names[name];
            let j = slips.iter().position(|s| *s == page).unwrap();
            assert!(name.starts_with(b"part1:slip-"), "{name:?}");
            targets.push(j);
        }
        // One link per line of every entry except the active one.
        let mut want: Vec<usize> = Vec::new();
        for (j, n) in lines.iter().enumerate() {
            if j != k {
                want.extend(std::iter::repeat_n(j, *n));
            }
        }
        targets.sort_unstable();
        assert_eq!(targets, want, "slip {k}");
        // The active entry is highlighted (the standard theme's yellow) and led by `> `; the page
        // carries the binder title; the other slip sheets do not highlight this entry.
        let content = String::from_utf8_lossy(&streams(&pdf, pages[*at])[0]).to_string();
        assert!(content.contains("1 1 0 rg"), "slip {k} has no highlight");
        assert!(content.contains("(> )"), "slip {k}");
        assert!(content.contains("Synthetic package"), "slip {k}");
        for (j, name) in NAMES.iter().enumerate() {
            assert!(content.contains(name), "slip {k} lists {j}");
        }
    }
}

/// The INDEX link and drawing on every section page; none on a slip sheet.
// REQ: FOLIO-REQ-203
#[test]
fn every_section_page_has_an_index_button_that_goes_to_the_first_page_and_slip_sheets_have_none() {
    let (parts, out) = binder_std14();
    let pdf = Pdf::parse(out);
    let pages = pdf.pages();
    let (slips, firsts) = layout(&parts);
    let mut buttons = 0;
    for (at, page) in pages.iter().enumerate() {
        let is_slip = slips.contains(&at);
        let s = streams(&pdf, *page);
        let drawn = s
            .iter()
            .any(|b| String::from_utf8_lossy(b).contains("/IdxBtn Do"));
        let res = pdf.obj(*page).get("Resources").unwrap().clone();
        let has_form = res
            .get("XObject")
            .is_some_and(|x| x.get("IdxBtn").is_some());
        assert_eq!((drawn, has_form), (!is_slip, !is_slip), "page {at}");
        let found = index_links(&pdf, *page);
        if is_slip {
            assert!(found.is_empty(), "page {at}");
            continue;
        }
        assert_eq!(found.len(), 1, "page {at}");
        let a = &found[0];
        assert_eq!(text_of(a.get("Contents").unwrap()), "Go to the first page");
        let act = a.get("A").unwrap();
        assert_eq!(act.get("S").unwrap().name(), "GoTo");
        let d = act.get("D").unwrap().arr();
        assert_eq!(d[0].rf(), pages[0], "page {at}");
        assert_eq!(d[1].name(), "XYZ");
        assert_eq!(a.get("Subtype").unwrap().name(), "Link");
        assert_eq!(a.get("F").unwrap().int(), 4);
        // 400 by 500 page, upright: 64 by 20 points, 24 from the right and bottom edges.
        assert_eq!(rect(a), vec![312.0, 24.0, 376.0, 44.0], "page {at}");
        // The second stream is the drawing: an artifact (tagged output), one form call.
        let stamp = String::from_utf8_lossy(&s[1]).to_string();
        assert_eq!(
            stamp,
            "/Artifact BMC\nq\n1 0 0 1 312 24 cm\n/IdxBtn Do\nQ\nEMC\n"
        );
        buttons += 1;
    }
    assert_eq!(buttons, pages.len() - 3);
    assert!(firsts.iter().all(|f| !slips.contains(f)));
    // The form is one shared object: white label on a navy rounded rectangle, an embedded-free
    // Helvetica-Bold at 8 points.
    let form_ids: std::collections::BTreeSet<usize> = pages
        .iter()
        .filter_map(|p| {
            pdf.obj(*p)
                .get("Resources")
                .unwrap()
                .get("XObject")
                .map(|x| x.get("IdxBtn").unwrap().rf())
        })
        .collect();
    assert_eq!(form_ids.len(), 1);
    let form_id = *form_ids.first().unwrap();
    let form = pdf.obj(form_id);
    assert_eq!(form.get("Subtype").unwrap().name(), "Form");
    let content = String::from_utf8_lossy(pdf.stream(form_id)).to_string();
    assert!(content.starts_with("0 0.18 0.39 rg\n"), "{content}");
    assert!(
        content.contains("/F1 8 Tf") && content.contains("(INDEX) Tj"),
        "{content}"
    );
    let font = form
        .get("Resources")
        .unwrap()
        .get("Font")
        .unwrap()
        .get("F1")
        .unwrap()
        .rf();
    assert_eq!(
        pdf.obj(font).get("BaseFont").unwrap().name(),
        "Helvetica-Bold"
    );
}

/// Rewrite every page dictionary of `bytes` with `/Rotate`, recomputing the offsets and the `/ID`
/// so that the file passes the strict reader's checks.
fn with_rotate(bytes: &[u8], rotate: i64) -> Vec<u8> {
    let pdf = Pdf::parse(bytes.to_vec());
    let tail = String::from_utf8_lossy(
        &bytes[bytes.windows(8).rposition(|w| w == b"trailer\n").unwrap()..],
    )
    .to_string();
    let trailer: String = tail.lines().nth(1).unwrap().to_string();
    let roots = trailer
        .split("/Root ")
        .nth(1)
        .unwrap()
        .split(" 0 R")
        .next()
        .unwrap()
        .to_string();
    let info = trailer
        .split("/Info ")
        .nth(1)
        .unwrap()
        .split(" 0 R")
        .next()
        .unwrap()
        .to_string();
    let mut out = bytes[..15].to_vec();
    assert_eq!(&out[..8], b"%PDF-1.7");
    let mut offsets = Vec::new();
    for id in 1..pdf.count_objects() {
        let mut body = pdf.body(id).to_vec();
        let is_page = pdf.obj(id).dict().get("Type") == Some(&V::Name("Page".into()));
        if is_page {
            assert!(body.ends_with(b" >>"));
            body.truncate(body.len() - 3);
            body.extend_from_slice(format!(" /Rotate {rotate} >>").as_bytes());
        }
        offsets.push(out.len());
        out.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        out.extend_from_slice(&body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let id: String = sha256(&out)[..16]
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect();
    let xref_at = out.len();
    let n = offsets.len() + 1;
    out.extend_from_slice(format!("xref\n0 {n}\n0000000000 65535 f \n").as_bytes());
    for off in offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {n} /Root {roots} 0 R /Info {info} 0 R /ID [<{id}> <{id}>] >>\nstartxref\n{xref_at}\n%%EOF\n"
        )
        .as_bytes(),
    );
    out
}

// REQ: FOLIO-REQ-202
#[test]
fn the_button_lands_at_the_visual_lower_right_corner_on_pages_rotated_a_quarter_turn() {
    let f = Fonts::std14();
    let base = render(&section_doc("A", 0), &f, &RenderOptions::default());
    // 400 by 500 stored; rotation 0 and 180 are upright, 90 and 270 swap the visual sides and use
    // the 4 point larger inset.
    let want: [(i64, [f64; 4], &str); 4] = [
        (0, [312.0, 24.0, 376.0, 44.0], "1 0 0 1 312 24 cm"),
        (90, [352.0, 408.0, 372.0, 472.0], "0 1 -1 0 372 408 cm"),
        (180, [24.0, 456.0, 88.0, 476.0], "-1 0 0 -1 88 476 cm"),
        (270, [28.0, 28.0, 48.0, 92.0], "0 -1 1 0 28 92 cm"),
    ];
    for (rotate, expected, cm) in want {
        let part = with_rotate(&base, rotate);
        let secs = [BinderSection::new("Rotated", &part)];
        let binder = Binder::new("Rotation", &secs).with_options(options());
        let out = assemble_binder(&binder, &f, &Theme::standard()).unwrap();
        let pdf = Pdf::parse(out);
        let pages = pdf.pages();
        assert_eq!(
            pdf.obj(pages[1]).get("Rotate").map(V::int),
            Some(rotate),
            "{rotate}"
        );
        let a = index_links(&pdf, pages[1]).remove(0);
        assert_eq!(rect(&a), expected.to_vec(), "rotate {rotate}");
        let stamp = String::from_utf8_lossy(&streams(&pdf, pages[1])[1]).to_string();
        assert!(stamp.contains(cm), "rotate {rotate}: {stamp}");
    }
}

// REQ: FOLIO-REQ-208
#[test]
fn a_rotation_other_than_a_quarter_turn_is_refused_and_a_small_page_is_refused() {
    let f = Fonts::std14();
    let base = render(&section_doc("A", 0), &f, &RenderOptions::default());
    let odd = with_rotate(&base, 45);
    let secs = [BinderSection::new("Odd", &odd)];
    let binder = Binder::new("Rotation", &secs).with_options(options());
    assert_eq!(
        assemble_binder(&binder, &f, &Theme::standard()),
        Err(FolioError::Malformed("page rotation is not as written"))
    );
    // A page the button cannot fit on, with the 24 point inset, is refused.
    let tiny = Document {
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: pts(80),
                height: pts(200),
                margin: pts(10),
            },
            vec![para(vec![t("x")])],
        )]),
        ..section_doc("T", 0)
    };
    let part = render(&tiny, &f, &RenderOptions::default());
    let secs = [BinderSection::new("Tiny", &part)];
    let binder = Binder::new("Tiny", &secs).with_options(options());
    assert_eq!(
        assemble_binder(&binder, &f, &Theme::standard()),
        Err(FolioError::Invalid("page too small for the INDEX button"))
    );
    // A smaller inset lets the same page take it.
    let binder = Binder::new("Tiny", &secs).with_options(options().with_index_inset(pts(4)));
    assert!(assemble_binder(&binder, &f, &Theme::standard()).is_ok());
}

// REQ: FOLIO-REQ-204
#[test]
fn the_outline_has_a_parent_one_entry_per_section_at_its_slip_sheet_and_the_section_outline_under_it(
) {
    let (parts, out) = binder_std14();
    let pdf = Pdf::parse(out);
    let marks = outline(&pdf);
    let (slips, firsts) = layout(&parts);
    assert_eq!(marks.len(), 1);
    let top = &marks[0];
    assert_eq!((top.0.as_str(), top.1), ("Synthetic package", 0));
    assert_eq!(top.2.len(), 3);
    let titles = [
        "Alpha entity",
        "Beta entity and Beta partners",
        "Gamma entity",
    ];
    for (k, entry) in top.2.iter().enumerate() {
        assert_eq!(entry.0, titles[k]);
        assert_eq!(entry.1, slips[k], "entry {k} leads to its slip sheet");
        // The section's own outline: its level-1 heading with the level-2 heading under it.
        assert_eq!(entry.2.len(), 1, "{entry:?}");
        assert_eq!(entry.2[0].0, format!("Section {}", ["A", "B", "C"][k]));
        assert!(entry.2[0].1 >= firsts[k]);
        assert_eq!(entry.2[0].2.len(), 1);
        assert!(entry.2[0].2[0].1 >= firsts[k]);
    }
}

// REQ: FOLIO-REQ-205
#[test]
fn the_viewer_opens_on_the_first_page_with_the_outline_and_one_page_at_a_time() {
    let (parts, out) = binder_std14();
    let pdf = Pdf::parse(out);
    let cat = pdf.catalog();
    let pages = pdf.pages();
    let action = cat.get("OpenAction").unwrap().arr().to_vec();
    assert_eq!((action[0].rf(), action[1].name()), (pages[0], "Fit"));
    assert_eq!(cat.get("PageMode").unwrap().name(), "UseOutlines");
    assert_eq!(cat.get("PageLayout").unwrap().name(), "SinglePage");
    assert_eq!(
        cat.get("ViewerPreferences").unwrap().get("DisplayDocTitle"),
        Some(&V::Word("true".into()))
    );
    // Only a binder sets them: a plain merge of the same parts does not.
    let merged = merge_pdfs(
        &parts
            .iter()
            .map(|b| MergePart {
                title: "Part",
                bytes: b,
            })
            .collect::<Vec<_>>(),
        &MergeOptions {
            info: info(),
            ..MergeOptions::default()
        },
    )
    .unwrap();
    let plain = Pdf::parse(merged).catalog();
    assert!(plain.get("OpenAction").is_none() && plain.get("PageLayout").is_none());
    // An untagged binder has the display setting too (a plain untagged merge does not).
    let f = Fonts::std14();
    let untagged = three(
        &f,
        &RenderOptions {
            tagged: false,
            ..RenderOptions::default()
        },
    );
    let out = build(&untagged, options(), &f);
    let cat = Pdf::parse(out).catalog();
    assert!(cat.get("ViewerPreferences").is_some() && cat.get("StructTreeRoot").is_none());
}

// REQ: FOLIO-REQ-207
#[test]
fn the_same_inputs_give_the_same_bytes_and_a_binder_can_be_merged_again() {
    let f = Fonts::std14();
    let bytes = three(&f, &RenderOptions::default());
    let a = build(&bytes, options(), &f);
    let b = build(&bytes, options(), &f);
    assert_eq!(a, b);
    // Another title changes the bytes (the binder is not constant).
    let secs = sections(&bytes);
    let other = Binder::new("Another package", &secs).with_options(options());
    assert_ne!(a, assemble_binder(&other, &f, &Theme::standard()).unwrap());
    // The binder is itself a part a merge accepts, and its outline nests one level deeper.
    let again = merge_pdfs(
        &[MergePart {
            title: "Whole",
            bytes: &a,
        }],
        &MergeOptions {
            info: info(),
            ..MergeOptions::default()
        },
    )
    .unwrap();
    let pdf = Pdf::parse(again);
    let marks = outline(&pdf);
    assert_eq!(marks[0].0, "Whole");
    assert_eq!(marks[0].2[0].0, "Synthetic package");
    assert_eq!(pdf.pages().len(), Pdf::parse(a).pages().len());
}

/// The tagged structure of a binder: a `Document` holding, in page order, each slip sheet's `Sect`
/// and each section's `Part`, with one `Link` per button inside its `Part`.
fn check_structure(pdf: &Pdf, parts: &[Vec<u8>]) {
    let cat = pdf.catalog();
    let root = pdf.obj(cat.get("StructTreeRoot").unwrap().rf());
    let doc = pdf.obj(root.get("K").unwrap().rf());
    assert_eq!(doc.get("S").unwrap().name(), "Document");
    let kids = doc.get("K").unwrap().arr();
    assert_eq!(kids.len(), 6);
    let pages = pdf.pages();
    let (slips, firsts) = layout(parts);
    let doc_id = root.get("K").unwrap().rf();
    for (k, pair) in kids.chunks(2).enumerate() {
        let sect = pdf.obj(pair[0].rf());
        assert_eq!(sect.get("S").unwrap().name(), "Sect", "slip {k}");
        assert_eq!(sect.get("P").unwrap().rf(), doc_id);
        let part = pdf.obj(pair[1].rf());
        assert_eq!(part.get("S").unwrap().name(), "Part", "section {k}");
        assert_eq!(part.get("P").unwrap().rf(), doc_id);
        // The slip sheet's content is on its slip page: find an MCR under the Sect.
        let mut stack = vec![sect];
        let mut seen_page = None;
        while let Some(e) = stack.pop() {
            for c in e.get("K").map(|k| k.arr().to_vec()).unwrap_or_default() {
                match &c {
                    V::Ref(r) => stack.push(pdf.obj(*r)),
                    V::Dict(d) if d.get("Type") == Some(&V::Name("MCR".into())) => {
                        seen_page = Some(d["Pg"].rf());
                    }
                    _ => {}
                }
            }
        }
        assert_eq!(seen_page, Some(pages[slips[k]]), "slip {k}");
        // The Links at the end of the Part: one per page, each an OBJR on a page of the section.
        let own = Pdf::parse(parts[k].clone()).pages().len();
        let part_kids = part.get("K").unwrap().arr();
        let links: Vec<&V> = part_kids
            .iter()
            .filter(|c| pdf.obj(c.rf()).get("S").is_some_and(|s| s.name() == "Link"))
            .collect();
        assert_eq!(links.len(), own, "section {k}");
        // The Part's own pages are the section's pages after the slip.
        for (i, l) in links.iter().enumerate() {
            let link = pdf.obj(l.rf());
            assert_eq!(link.get("P").unwrap().rf(), pair[1].rf());
            let objr = link.get("K").unwrap().arr()[0].dict().clone();
            assert_eq!(objr["Type"], V::Name("OBJR".into()));
            let page = objr["Pg"].rf();
            assert_eq!(page, pages[firsts[k] + i], "link {i} of section {k}");
            let annot = pdf.obj(objr["Obj"].rf());
            assert_eq!(
                annot.get("Contents").map(text_of).as_deref(),
                Some("Go to the first page")
            );
            // The parent tree maps the annotation's key back to the Link element.
            let key = annot.get("StructParent").unwrap().int();
            let pt = pdf.obj(root.get("ParentTree").unwrap().rf());
            let nums = pt.get("Nums").unwrap().arr();
            let at = nums.chunks(2).find(|c| c[0].int() == key).unwrap();
            assert_eq!(at[1].rf(), l.rf());
            assert!(key < root.get("ParentTreeNextKey").unwrap().int());
        }
    }
}

// REQ: FOLIO-REQ-206
#[test]
fn tagged_sections_keep_one_structure_tree_with_a_link_element_for_every_button() {
    let (parts, out) = binder_std14();
    let pdf = Pdf::parse(out);
    check_structure(&pdf, &parts);
    // All parent tree keys are unique.
    let root = pdf.obj(pdf.catalog().get("StructTreeRoot").unwrap().rf());
    let pt = pdf.obj(root.get("ParentTree").unwrap().rf());
    let keys: Vec<i64> = pt
        .get("Nums")
        .unwrap()
        .arr()
        .chunks(2)
        .map(|c| c[0].int())
        .collect();
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted, keys, "ascending and unique");
}

fn tinos() -> Fonts<'static> {
    Fonts::tinos(&Limits::default()).unwrap()
}

// REQ: FOLIO-REQ-206
#[test]
fn a_pdfa_and_pdfua_binder_is_written_with_an_embedded_label_font_and_the_structure_intact() {
    let f = tinos();
    for level in [PdfA::A2b, PdfA::A3b] {
        let ro = RenderOptions {
            pdfa: Some(level),
            pdfua: true,
            ..RenderOptions::default()
        };
        let parts = three(&f, &ro);
        let out = build(&parts, options().with_pdfa(level).with_pdfua(true), &f);
        let pdf = Pdf::parse(out);
        let cat = pdf.catalog();
        assert!(cat.get("Metadata").is_some() && cat.get("OutputIntents").is_some());
        check_structure(&pdf, &parts);
        // The button face is an embedded subset (a Type0 font with a font file), not Helvetica.
        let pages = pdf.pages();
        let form = pdf
            .obj(pages[1])
            .get("Resources")
            .unwrap()
            .get("XObject")
            .unwrap()
            .get("IdxBtn")
            .unwrap()
            .rf();
        let font = pdf
            .obj(form)
            .get("Resources")
            .unwrap()
            .get("Font")
            .unwrap()
            .get("F1")
            .unwrap()
            .rf();
        assert_eq!(pdf.obj(font).get("Subtype").unwrap().name(), "Type0");
        // Every link annotation is print-flagged and has alternate text on a tagged link.
        for p in &pages {
            for a in annots(&pdf, *p) {
                assert_eq!(a.get("F").unwrap().int(), 4);
            }
        }
        // The XMP packet identifies the PDF/UA part.
        let xmp =
            String::from_utf8_lossy(pdf.stream(cat.get("Metadata").unwrap().rf())).to_string();
        assert!(
            xmp.contains("pdfuaid:part") && xmp.contains("Synthetic binder"),
            "{level:?}"
        );
    }
}

// REQ: FOLIO-REQ-206
#[test]
fn pdfa_and_pdfua_combinations_that_cannot_be_written_are_refused_with_a_typed_error() {
    let std = Fonts::std14();
    let tin = tinos();
    let plain = three(&tin, &RenderOptions::default());
    let ro = RenderOptions {
        pdfa: Some(PdfA::A2b),
        ..RenderOptions::default()
    };
    let pdfa_parts = three(&tin, &ro);
    let run = |parts: &[Vec<u8>], o: BinderOptions, f: &Fonts<'_>| {
        let secs = sections(parts);
        assemble_binder(
            &Binder::new("Synthetic package", &secs).with_options(o),
            f,
            &Theme::standard(),
        )
    };
    // A standard-14 face cannot be embedded: the button label is refused up front.
    assert!(matches!(
        run(&pdfa_parts, options().with_pdfa(PdfA::A2b), &std),
        Err(FolioError::Unsupported(m)) if m.contains("embeds every font")
    ));
    // Sections that are not PDF/A.
    assert!(matches!(
        run(&plain, options().with_pdfa(PdfA::A2b), &tin),
        Err(FolioError::Unsupported(m)) if m.contains("PDF/A")
    ));
    // PDF/UA without a language or a tagged section.
    let no_lang = BinderOptions::default().with_pdfua(true).with_info(Info {
        title: Some("T".into()),
        ..Info::default()
    });
    assert_eq!(
        run(&plain, no_lang, &tin),
        Err(FolioError::Invalid("PDF/UA needs a document language"))
    );
    let untagged = three(
        &tin,
        &RenderOptions {
            tagged: false,
            ..RenderOptions::default()
        },
    );
    assert_eq!(
        run(&untagged, options().with_pdfua(true), &tin),
        Err(FolioError::Invalid("PDF/UA needs tagged parts"))
    );
    // Sections that mix tagged and untagged files.
    let mixed = vec![plain[0].clone(), untagged[1].clone(), plain[2].clone()];
    assert!(matches!(
        run(&mixed, options(), &tin),
        Err(FolioError::Unsupported(m)) if m.contains("mix tagged and untagged")
    ));
}

// REQ: FOLIO-REQ-208
#[test]
fn section_count_file_size_and_text_lengths_are_limited() {
    let f = Fonts::std14();
    let bytes = three(&f, &RenderOptions::default());
    let one = &bytes[0];
    let run = |n: usize, o: BinderOptions| {
        let secs: Vec<BinderSection<'_>> = (0..n).map(|_| BinderSection::new("S", one)).collect();
        assemble_binder(
            &Binder::new("T", &secs).with_options(o),
            &f,
            &Theme::standard(),
        )
    };
    assert!(run(3, options()).is_ok());
    assert!(run(128, options()).is_ok());
    assert_eq!(run(129, options()), Err(FolioError::Limit("section count")));
    assert_eq!(
        run(0, options()),
        Err(FolioError::Invalid("binder has no sections"))
    );
    // The count must stay below `max_zip_entries`.
    let tight = options().with_limits(Limits::default().with_max_zip_entries(4));
    assert_eq!(
        run(4, tight.clone()),
        Err(FolioError::Limit("section count"))
    );
    assert_eq!(run(3, tight).err(), Some(FolioError::Limit("page count")));
    // The sum of the sections is bounded by the file size limit.
    let sum = one.len() * 2;
    let sized = |limit: usize| {
        run(
            2,
            options().with_limits(Limits::default().with_max_file_bytes(limit)),
        )
    };
    assert_eq!(sized(sum - 1), Err(FolioError::Limit("input PDF size")));
    assert!(sized(sum + 60_000).is_ok());
    // The output is bounded by the same limit: slip sheets and buttons are added to the input.
    assert_eq!(sized(sum), Err(FolioError::Limit("output size")));
    // Texts.
    let max = Limits::default().max_name_bytes() * 8;
    let title = |s: &str, label: Option<&str>| {
        let mut sec = BinderSection::new(s, one);
        if let Some(l) = label {
            sec = sec.with_label(l);
        }
        let secs = [sec];
        assemble_binder(
            &Binder::new("T", &secs).with_options(options()),
            &f,
            &Theme::standard(),
        )
    };
    assert_eq!(
        title("", None),
        Err(FolioError::Invalid("empty section title"))
    );
    assert_eq!(
        title(&"t".repeat(max + 1), None),
        Err(FolioError::Limit("section title length"))
    );
    assert_eq!(
        title("a", Some("")),
        Err(FolioError::Invalid("empty section label"))
    );
    assert_eq!(
        title("a", Some(&"l".repeat(max + 1))),
        Err(FolioError::Limit("section label length"))
    );
    let secs = [BinderSection::new("a", one)];
    let with = |title: &str, o: BinderOptions| {
        assemble_binder(
            &Binder::new(title, &secs).with_options(o),
            &f,
            &Theme::standard(),
        )
    };
    assert_eq!(
        with("", options()),
        Err(FolioError::Invalid("empty binder title"))
    );
    assert_eq!(
        with("T", options().with_index_texts("", "x")),
        Err(FolioError::Invalid("empty index label"))
    );
    assert_eq!(
        with("T", options().with_index_texts(&"L".repeat(33), "x")),
        Err(FolioError::Limit("index label length"))
    );
    assert_eq!(
        with("T", options().with_index_inset(pts(201))),
        Err(FolioError::Invalid("index inset must be 0 to 200 points"))
    );
}

// REQ: FOLIO-REQ-208
#[test]
fn a_section_that_tool_folio_did_not_write_or_that_was_changed_is_refused_without_a_panic() {
    let f = Fonts::std14();
    let bytes = three(&f, &RenderOptions::default());
    let run = |part: &[u8]| {
        let secs = [
            BinderSection::new("A", &bytes[0]),
            BinderSection::new("B", part),
        ];
        assemble_binder(
            &Binder::new("T", &secs).with_options(options()),
            &f,
            &Theme::standard(),
        )
    };
    assert!(run(&bytes[1]).is_ok());
    assert!(matches!(
        run(b"%PDF-1.4\n"),
        Err(FolioError::Unsupported(_))
    ));
    assert!(matches!(run(b""), Err(FolioError::Unsupported(_))));
    let mut changed = bytes[1].clone();
    let at = changed.windows(3).position(|w| w == b"BT\n").unwrap();
    changed[at] = b'b';
    assert_eq!(
        run(&changed),
        Err(FolioError::Malformed(
            "file /ID does not match its content (changed after it was written)"
        ))
    );
    // A binder is a part a merge accepts but not a section of another binder (its pages carry a
    // button already).
    let (_, whole) = binder_std14();
    assert!(matches!(
        run(&whole),
        Err(FolioError::Unsupported(m)) if m.contains("already carries")
    ));
    for cut in [10, bytes[1].len() / 2, bytes[1].len() - 1] {
        assert!(run(&bytes[1][..cut]).is_err());
    }
}

// REQ: FOLIO-REQ-209
#[test]
fn titles_with_parentheses_backslashes_and_non_ascii_text_are_escaped_everywhere() {
    let f = Fonts::std14();
    let bytes = three(&f, &RenderOptions::default());
    let odd = "Caf\u{e9} (Q1) \\ \u{2014} \u{20ac}9";
    let alt = "Back (home) \\ \u{e9}";
    let secs = [
        BinderSection::new(odd, &bytes[0])
            .with_label("Second ) line (")
            .with_subtitle("Sub \\"),
        BinderSection::new("Plain", &bytes[1]),
    ];
    let binder = Binder::new("Binder (draft) \\ \u{e9}", &secs)
        .with_options(options().with_index_texts("INDEX", alt));
    let out = assemble_binder(&binder, &f, &Theme::standard()).unwrap();
    let pdf = Pdf::parse(out.clone());
    let marks = outline(&pdf);
    assert_eq!(marks[0].0, "Binder (draft) \\ \u{e9}");
    assert_eq!(marks[0].2[0].0, format!("{odd} Second ) line ("));
    assert_eq!(marks[0].2[1].0, "Plain");
    // The link text of the buttons.
    let pages = pdf.pages();
    let a = index_links(&pdf, pages[1]).remove(0);
    assert_eq!(text_of(a.get("Contents").unwrap()), alt);
    // The file parses with the crate's strict reader (a merge accepts it as a part).
    assert!(merge_pdfs(
        &[MergePart {
            title: "x",
            bytes: &out
        }],
        &MergeOptions {
            info: info(),
            ..MergeOptions::default()
        }
    )
    .is_ok());
    // A character the face cannot show is a typed error, not a lossy substitution.
    let bad = [BinderSection::new("Snow \u{2603}", &bytes[0])];
    let r = assemble_binder(
        &Binder::new("T", &bad).with_options(options()),
        &f,
        &Theme::standard(),
    );
    assert!(matches!(r, Err(FolioError::Unsupported(_))), "{r:?}");
    let r = assemble_binder(
        &Binder::new("T", &[BinderSection::new("ok", &bytes[0])])
            .with_options(options().with_index_texts("I\u{2603}", "x")),
        &f,
        &Theme::standard(),
    );
    assert!(matches!(r, Err(FolioError::Unsupported(_))), "{r:?}");
}

// REQ: FOLIO-REQ-200
#[test]
fn a_long_section_list_makes_a_slip_sheet_of_more_than_one_page_and_the_order_still_holds() {
    let f = Fonts::std14();
    let one = render(&section_doc("A", 0), &f, &RenderOptions::default());
    let names: Vec<String> = (0..40).map(|i| format!("Section number {i}")).collect();
    let secs: Vec<BinderSection<'_>> = names
        .iter()
        .map(|n| BinderSection::new(n, &one).with_subtitle("Subtitle line"))
        .collect();
    let out = assemble_binder(
        &Binder::new("Many", &secs).with_options(options()),
        &f,
        &Theme::standard(),
    )
    .unwrap();
    let pdf = Pdf::parse(out);
    let pages = pdf.pages();
    let names_at = names_tree(&pdf);
    let slips: Vec<usize> = (0..40)
        .map(|k| names_at[format!("part1:slip-{k}").as_bytes()])
        .collect();
    // 40 entries of two lines do not fit a Letter page: each slip sheet takes more than one page,
    // so the slip sheets are further apart than two pages.
    assert!(slips.windows(2).all(|w| w[1] - w[0] > 2), "{slips:?}");
    // Every section page after a slip sheet's last page carries the button; no slip page does.
    let mut buttons = 0;
    for (at, p) in pages.iter().enumerate() {
        let drawn = streams(&pdf, *p)
            .iter()
            .any(|b| String::from_utf8_lossy(b).contains("/IdxBtn Do"));
        buttons += usize::from(drawn);
        if drawn {
            assert_eq!(
                pdf.obj(*p).get("MediaBox").unwrap().arr()[2],
                V::Int(400),
                "{at}"
            );
        }
    }
    assert_eq!(buttons, 40);
    assert!(pages.len() - buttons > 80);
}

// REQ: FOLIO-REQ-200
#[test]
fn page_labels_follow_the_interleaved_order_slip_sheets_and_unlabelled_sections_continue_the_count()
{
    let f = Fonts::std14();
    let sec = |restart: bool| {
        let mut s = Section::new(
            PageSetup {
                width: pts(300),
                height: pts(400),
                margin: pts(60),
            },
            vec![
                para(vec![t("First page")]),
                Block::Break(BreakKind::Page),
                para(vec![t("Second page")]),
            ],
        );
        s.restart_page_numbers = restart;
        s
    };
    let labelled = render(
        &Document {
            meta: section_doc("L", 0).meta,
            body: Body::Flow(vec![sec(false), sec(true)]),
        },
        &f,
        &RenderOptions::default(),
    );
    let plain = render(&section_doc("A", 0), &f, &RenderOptions::default());
    let secs = [
        BinderSection::new("Labelled", &labelled),
        BinderSection::new("Plain", &plain),
    ];
    let out = assemble_binder(
        &Binder::new("Labels", &secs).with_options(options()),
        &f,
        &Theme::standard(),
    )
    .unwrap();
    // Slip sheet (page 0), the labelled section's four pages (1 to 4, runs at 1 and 3), the second
    // slip sheet (5) and the plain section (6): each part without labels continues the plain count.
    let want = "/PageLabels << /Nums [0 << /S /D /St 1 >> 1 << /S /D /St 1 >> 3 << /S /D /St 1 >> 5 << /S /D /St 6 >> 6 << /S /D /St 7 >> ] >>";
    assert!(
        out.windows(want.len()).any(|w| w == want.as_bytes()),
        "{}",
        String::from_utf8_lossy(&out)
            .lines()
            .find(|l| l.contains("PageLabels"))
            .unwrap_or("none")
    );
    assert_eq!(Pdf::parse(out).pages().len(), 7);
}

/// Write binders for the external oracles when `FOLIO_ORACLE_DIR` names a directory.
#[test]
fn write_binders_for_the_external_oracles() {
    let Some(dir) = std::env::var_os("FOLIO_ORACLE_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let f = Fonts::std14();
    let bytes = three(&f, &RenderOptions::default());
    std::fs::write(dir.join("binder-std14.pdf"), build(&bytes, options(), &f)).unwrap();
    let tin = tinos();
    let ro = RenderOptions {
        pdfa: Some(PdfA::A2b),
        pdfua: true,
        ..RenderOptions::default()
    };
    let parts = three(&tin, &ro);
    let o = options().with_pdfa(PdfA::A2b).with_pdfua(true);
    std::fs::write(dir.join("binder-tinos-pdfa.pdf"), build(&parts, o, &tin)).unwrap();
    let base = render(&section_doc("R", 3), &f, &RenderOptions::default());
    for rotate in [90, 180, 270] {
        let part = with_rotate(&base, rotate);
        let secs = [BinderSection::new("Rotated", &part)];
        let binder = Binder::new("Rotation", &secs).with_options(options());
        let out = assemble_binder(&binder, &f, &Theme::standard()).unwrap();
        std::fs::write(dir.join(format!("binder-rotate-{rotate}.pdf")), out).unwrap();
    }
}

/// Write the binder seed of the fuzz corpus
/// (`cargo test -p tool-folio-pdf --test binder -- --ignored`).
#[test]
#[ignore = "writes the seed corpus"]
fn write_binder_seed() {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assurance/fuzz-corpus/pdf");
    std::fs::create_dir_all(&dir).unwrap();
    let f = Fonts::std14();
    let mk =
        |name: &str, extra: usize| render(&section_doc(name, extra), &f, &RenderOptions::default());
    let (a, b) = (mk("A", 0), mk("B", 3));
    let secs = [
        BinderSection::new("One", &a).with_subtitle("First"),
        BinderSection::new("Two", &b),
    ];
    let out = assemble_binder(
        &Binder::new("Seed", &secs).with_options(options()),
        &f,
        &Theme::standard(),
    )
    .unwrap();
    std::fs::write(dir.join("binder.bin"), out).unwrap();
}

/// The corpus seed of a binder is read back by the strict reader like any part.
// REQ: FOLIO-REQ-211
#[test]
fn the_binder_seed_of_the_fuzz_corpus_is_a_part_the_reader_accepts() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assurance/fuzz-corpus/pdf/binder.bin");
    let bytes = std::fs::read(path).unwrap();
    let merged = merge_pdfs(
        &[MergePart {
            title: "Seed",
            bytes: &bytes,
        }],
        &MergeOptions {
            info: info(),
            ..MergeOptions::default()
        },
    )
    .unwrap();
    assert!(merged.starts_with(b"%PDF-"));
}

// ---------------------------------------------------------------------------------------
// Review 21: forged parts, reachability, texts, limits and placement pins

const ACTION: FolioError =
    FolioError::Unsupported("PDF has an action tool-folio-pdf does not write");

/// A section with an internal link, an external link and some filler.
fn linked_section() -> Vec<u8> {
    let mut d = section_doc("L", 2);
    if let Body::Flow(secs) = &mut d.body {
        secs[0].blocks.push(para(vec![Inline::Link {
            target: "https://example.org/synthetic".into(),
            text: "the site".into(),
        }]));
    }
    render(&d, &Fonts::std14(), &RenderOptions::default())
}

/// The part merged alone and as the one section of a binder.
fn both(part: &[u8]) -> (Result<Vec<u8>, FolioError>, Result<Vec<u8>, FolioError>) {
    let merged = merge_pdfs(
        &[MergePart {
            title: "Part",
            bytes: part,
        }],
        &MergeOptions {
            info: info(),
            ..MergeOptions::default()
        },
    );
    let secs = [BinderSection::new("Section", part)];
    let binder = Binder::new("Forged", &secs).with_options(options());
    (
        merged,
        assemble_binder(&binder, &Fonts::std14(), &Theme::standard()),
    )
}

/// `part` with `from` replaced by `to` in every object that holds `needle` and `from`, and `extra`
/// objects added.
fn forged(part: &[u8], needle: &str, (from, to): (&str, &str), extra: &[&[u8]]) -> Vec<u8> {
    let has = |body: &[u8], t: &str| body.windows(t.len()).any(|w| w == t.as_bytes());
    forge_objects(
        part,
        &|_, body| {
            if !needle.is_empty() && has(body, needle) && has(body, from) {
                swap(body, from, to)
            } else {
                body.to_vec()
            }
        },
        extra,
    )
}

// REQ: FOLIO-REQ-212
#[test]
fn a_forged_part_with_an_action_the_writer_does_not_write_is_refused_in_a_merge_and_a_binder() {
    let part = linked_section();
    // The control: the same bytes rebuilt, with the checksum recomputed, are accepted.
    let same = forged(&part, "", ("", ""), &[]);
    assert_eq!(same, part, "the helper rebuilds the writer's own bytes");
    let (m, b) = both(&same);
    assert!(m.is_ok() && b.is_ok());
    // Edits of the link annotations: the internal link and the external link.
    let goto = "/S /GoTo /D (note)";
    let uri = "/S /URI /URI (https://example.org/synthetic)";
    let edits: [(&str, &str, &str); 12] = [
        (goto, "/S /JavaScript /JS (app.alert\\(1\\))", "JavaScript"),
        (goto, "/S /Launch /F (cmd)", "Launch"),
        (goto, "/S /SubmitForm /F (x)", "SubmitForm"),
        (goto, "/S /ImportData /F (x)", "ImportData"),
        (goto, "/S /GoToR /F (x) /D (n)", "GoToR"),
        (goto, "/S /GoToE /D (n)", "GoToE"),
        (goto, "/S /Rendition /OP 0", "Rendition"),
        (goto, "/S /Movie /T (m)", "Movie"),
        (goto, "/S /Sound /Sound 1 0 R", "Sound"),
        (
            uri,
            "/S /Zed /URI (https://example.org/synthetic)",
            "any other kind",
        ),
        (
            goto,
            "/S /GoTo /D (note) /Next << /S /GoTo /D (note) >>",
            "a chained action",
        ),
        (
            uri,
            "/S /URI /URI (https://example.org/synthetic) /IsMap true",
            "an extra key",
        ),
    ];
    for (from, to, why) in edits {
        let f = forged(&part, "/Subtype /Link", (from, to), &[]);
        let (m, b) = both(&f);
        assert_eq!(m, Err(ACTION), "merge: {why}");
        assert_eq!(b, Err(ACTION), "binder: {why}");
    }
    // An annotation that is not a link, a link with an additional action entry, a `/JS` entry.
    for (from, to, why) in [
        ("/Subtype /Link", "/Subtype /Widget", "a widget"),
        (
            "/Border [0 0 0]",
            "/Border [0 0 0] /AA << >>",
            "an additional action",
        ),
        (
            "/Border [0 0 0]",
            "/Border [0 0 0] /JS (x)",
            "a script entry",
        ),
        (
            "/Border [0 0 0]",
            "/Border [0 0 0] /OC 1 0 R",
            "an unknown annotation key",
        ),
    ] {
        let f = forged(&part, "/Subtype /Link", (from, to), &[]);
        let (m, b) = both(&f);
        assert_eq!(m, Err(ACTION), "merge: {why}");
        assert_eq!(b, Err(ACTION), "binder: {why}");
    }
    // An action object nothing refers to is refused too, as is a script entry anywhere.
    let orphans: [&[u8]; 6] = [
        b"<< /Type /Action /S /JavaScript /JS (app.alert\\(1\\)) >>",
        b"<< /S /JavaScript /JS (x) >>",
        b"<< /JS (x) >>",
        b"<< /S /GoToR /F (x) /D [0 /Fit] >>",
        b"<< /Type /Action /S /Named /N /Print >>",
        b"<< /Type /Action /S /Launch /F (x) >>",
    ];
    for o in orphans {
        let f = forged(&part, "", ("", ""), &[o]);
        let (m, b) = both(&f);
        assert_eq!(m, Err(ACTION), "merge: {}", String::from_utf8_lossy(o));
        assert_eq!(b, Err(ACTION), "binder: {}", String::from_utf8_lossy(o));
    }
    // A link that names its action by reference (the writer writes it in place) is refused.
    let f = forged(
        &part,
        "/Subtype /Link",
        ("/A << /S /GoTo /D (note) >>", "/A 1 0 R"),
        &[],
    );
    let (m, b) = both(&f);
    assert_eq!(m, Err(ACTION));
    assert_eq!(b, Err(ACTION));
}

// REQ: FOLIO-REQ-213
#[test]
fn only_objects_reachable_from_the_kept_pages_are_copied() {
    let part = linked_section();
    let (clean_m, clean_b) = both(&part);
    let (clean_m, clean_b) = (clean_m.unwrap(), clean_b.unwrap());
    // Harmless objects that nothing refers to (one refers to another, one is a stream): the
    // output is byte for byte what it is without them, and carries none of their text.
    let extra: [&[u8]; 3] = [
        b"<< /Marker (orphan-xyz) /Next 100 0 R >>",
        b"<< /Marker (orphan-two) >>",
        b"<< /Marker (orphan-stream) /Length 6 >>\nstream\norphan\nendstream",
    ];
    let f = forged(&part, "", ("", ""), &extra);
    assert_ne!(f, part);
    let (m, b) = both(&f);
    let (m, b) = (m.unwrap(), b.unwrap());
    assert_eq!(m, clean_m);
    assert_eq!(b, clean_b);
    assert!(!m.windows(6).any(|w| w == b"orphan"));
    assert!(!b.windows(6).any(|w| w == b"orphan"));
    // A reference to an object the file does not have is refused, not carried.
    let dangling = forged(
        &part,
        "/Type /Font",
        ("/Type /Font", "/Type /Font /Foo 999 0 R"),
        &[],
    );
    let (m, b) = both(&dangling);
    let missing = Err(FolioError::Malformed("reference to a missing object"));
    assert_eq!(m, missing);
    assert_eq!(b, missing);
}

// REQ: FOLIO-REQ-217
#[test]
fn a_forged_page_without_content_or_resources_is_refused_by_the_binder_and_not_stamped() {
    let part = linked_section();
    let strip = |key: &str| {
        forge_objects(
            &part,
            &|_, body| {
                let page = body.windows(12).any(|w| w == b"/Type /Page ");
                let Some(at) = body.windows(key.len()).position(|w| w == key.as_bytes()) else {
                    return body.to_vec();
                };
                if !page {
                    return body.to_vec();
                }
                // Remove the entry: the key and its value, a dictionary or a single token.
                let rest = &body[at + key.len()..];
                let end = if rest.starts_with(b"<<") {
                    let mut depth = 0_i32;
                    let mut i = 0;
                    loop {
                        match &rest[i..i + 2] {
                            b"<<" => depth += 1,
                            b">>" => depth -= 1,
                            _ => {
                                i += 1;
                                continue;
                            }
                        }
                        i += 2;
                        if depth == 0 {
                            break i;
                        }
                    }
                } else {
                    rest.windows(2)
                        .position(|w| w == b" /" || w == b" >")
                        .unwrap()
                };
                [&body[..at.saturating_sub(1)], &rest[end..]].concat()
            },
            &[],
        )
    };
    for key in ["/Contents ", "/Resources "] {
        let f = strip(key);
        assert_ne!(f, part, "{key}");
        let (m, b) = both(&f);
        assert!(m.is_ok(), "a merge carries it: {key}");
        assert_eq!(
            b,
            Err(FolioError::Malformed(
                "page has no content or resources as written"
            )),
            "{key}"
        );
    }
}

fn run_titles(
    part: &[u8],
    (binder_title, title, label, subtitle): (&str, &str, Option<&str>, Option<&str>),
    o: BinderOptions,
) -> Result<Vec<u8>, FolioError> {
    let mut sec = BinderSection::new(title, part);
    if let Some(l) = label {
        sec = sec.with_label(l);
    }
    if let Some(s) = subtitle {
        sec = sec.with_subtitle(s);
    }
    let secs = [sec];
    assemble_binder(
        &Binder::new(binder_title, &secs).with_options(o),
        &Fonts::std14(),
        &Theme::standard(),
    )
}

// REQ: FOLIO-REQ-214
#[test]
fn titles_of_only_white_space_or_with_control_and_invisible_characters_are_refused() {
    let part = render(
        &section_doc("A", 0),
        &Fonts::std14(),
        &RenderOptions::default(),
    );
    let ok = ("Binder", "Title", Some("Label"), Some("Sub"));
    assert!(run_titles(&part, ok, options()).is_ok());
    let bad = [
        "a\nb",
        "a\tb",
        "a\rb",
        "a\u{7f}b",
        "a\u{85}b",
        "a\u{202e}b",
        "a\u{202a}b",
        "a\u{2066}b",
        "a\u{200b}b",
        "a\u{200d}b",
        "a\u{2060}b",
        "a\u{feff}b",
        "a\u{ad}b",
        "a\u{2028}b",
        "a\u{2029}b",
        "a\u{61c}b",
    ];
    for s in bad {
        let want = |what: &'static str| Err(FolioError::Invalid(what));
        assert_eq!(
            run_titles(&part, ("Binder", s, None, None), options()).map(drop),
            want("section title has a control or invisible character"),
            "{s:?}"
        );
        assert_eq!(
            run_titles(&part, ("Binder", "T", Some(s), None), options()).map(drop),
            want("section label has a control or invisible character"),
            "{s:?}"
        );
        assert_eq!(
            run_titles(&part, ("Binder", "T", None, Some(s)), options()).map(drop),
            want("section subtitle has a control or invisible character"),
            "{s:?}"
        );
        assert_eq!(
            run_titles(&part, (s, "T", None, None), options()).map(drop),
            want("binder title has a control or invisible character"),
            "{s:?}"
        );
        assert_eq!(
            run_titles(
                &part,
                ("B", "T", None, None),
                options().with_index_texts(s, "x")
            )
            .map(drop),
            want("index label has a control or invisible character"),
            "{s:?}"
        );
        assert_eq!(
            run_titles(
                &part,
                ("B", "T", None, None),
                options().with_index_texts("INDEX", s)
            )
            .map(drop),
            want("index link text has a control or invisible character"),
            "{s:?}"
        );
    }
    // White space alone is empty.
    for s in [" ", "   ", "\t", "\n", " \u{a0} "] {
        assert_eq!(
            run_titles(&part, ("Binder", s, None, None), options()).map(drop),
            Err(FolioError::Invalid("empty section title")),
            "{s:?}"
        );
        assert_eq!(
            run_titles(&part, ("Binder", "T", Some(s), None), options()).map(drop),
            Err(FolioError::Invalid("empty section label")),
            "{s:?}"
        );
        assert_eq!(
            run_titles(&part, (s, "T", None, None), options()).map(drop),
            Err(FolioError::Invalid("empty binder title")),
            "{s:?}"
        );
    }
}

// REQ: FOLIO-REQ-216
#[test]
fn the_outline_entry_of_a_section_is_bounded_like_a_part_title_and_the_error_says_so() {
    let part = render(
        &section_doc("A", 0),
        &Fonts::std14(),
        &RenderOptions::default(),
    );
    // With `max_name_bytes` 16 the bound is 128 bytes. A 100 byte title and a 100 byte label are
    // each inside it, but the outline entry (title, a space, label) is 201 bytes.
    let o = options().with_limits(Limits::default().with_max_name_bytes(16));
    let (title, label) = ("T".repeat(100), "L".repeat(100));
    let run = |label: Option<&str>| run_titles(&part, ("B", &title, label, None), o.clone());
    assert_eq!(
        run(Some(&label)).map(drop),
        Err(FolioError::Limit("part title length"))
    );
    // The title alone, and the entry at exactly 128 bytes (100 + space + 27), are accepted; one
    // byte more is not.
    assert!(run(None).is_ok());
    assert!(run(Some(&label[..27])).is_ok());
    assert_eq!(
        run(Some(&label[..28])).map(drop),
        Err(FolioError::Limit("part title length"))
    );
}

// REQ: FOLIO-REQ-215
#[test]
fn a_binder_whose_slip_sheets_would_hold_too_much_text_is_refused_before_any_layout() {
    let part = render(
        &section_doc("A", 0),
        &Fonts::std14(),
        &RenderOptions::default(),
    );
    // 128 sections with 3 long lines each (each line within the text length limit): the slip
    // sheets would hold 128 times the whole list. The refusal comes from the text check, with its
    // own name, not from the page count after the layout.
    let line = "x".repeat(2000);
    let secs: Vec<BinderSection<'_>> = (0..128)
        .map(|_| {
            BinderSection::new(&line, &part)
                .with_label(&line)
                .with_subtitle(&line)
        })
        .collect();
    let binder = Binder::new("Pathological", &secs).with_options(options());
    assert_eq!(
        assemble_binder(&binder, &Fonts::std14(), &Theme::standard()),
        Err(FolioError::Limit("slip sheet text"))
    );
    // The same call with a larger name limit changes nothing: the cap is its own bound.
    let big = options().with_limits(Limits::default().with_max_name_bytes(100_000));
    let binder = Binder::new("Pathological", &secs).with_options(big);
    assert_eq!(
        assemble_binder(&binder, &Fonts::std14(), &Theme::standard()),
        Err(FolioError::Limit("slip sheet text"))
    );
}

/// `base` with `count` entries in the `/Annots` array of every page that has one.
fn with_annots(base: &[u8], count: usize) -> Vec<u8> {
    forge_objects(
        base,
        &|_, body| {
            let Some(at) = body.windows(9).position(|w| w == b"/Annots [") else {
                return body.to_vec();
            };
            let start = at + 9;
            let end = start + body[start..].iter().position(|c| *c == b']').unwrap();
            let first = String::from_utf8_lossy(&body[start..end])
                .split(" R")
                .next()
                .unwrap()
                .to_string();
            let list = vec![format!("{first} R"); count].join(" ");
            [&body[..start], list.as_bytes(), &body[end..]].concat()
        },
        &[],
    )
}

// REQ: FOLIO-REQ-208
#[test]
fn a_page_with_the_most_links_an_array_may_hold_takes_no_button_and_one_fewer_does() {
    let f = Fonts::std14();
    let base = render(&section_doc("A", 0), &f, &RenderOptions::default());
    let run = |part: &[u8]| {
        let secs = [BinderSection::new("Full", part)];
        assemble_binder(
            &Binder::new("Links", &secs).with_options(options()),
            &f,
            &Theme::standard(),
        )
    };
    assert!(run(&with_annots(&base, 8190)).is_ok());
    assert_eq!(
        run(&with_annots(&base, 8191)),
        Err(FolioError::Limit("links per page"))
    );
}

// REQ: FOLIO-REQ-203
#[test]
fn an_untagged_pdfa_binder_prints_every_link_and_has_no_structure_entries() {
    let f = tinos();
    let ro = RenderOptions {
        tagged: false,
        pdfa: Some(PdfA::A2b),
        ..RenderOptions::default()
    };
    let parts = three(&f, &ro);
    let out = build(&parts, options().with_pdfa(PdfA::A2b), &f);
    let pdf = Pdf::parse(out);
    assert!(pdf.catalog().get("StructTreeRoot").is_none());
    let pages = pdf.pages();
    let mut buttons = 0;
    for p in &pages {
        for a in annots(&pdf, *p) {
            assert_eq!(a.get("F").map(V::int), Some(4), "page {p}");
            assert!(a.get("StructParent").is_none());
        }
        buttons += index_links(&pdf, *p).len();
    }
    assert_eq!(buttons, pages.len() - 3);
}

// REQ: FOLIO-REQ-200
#[test]
fn a_merge_reads_a_quarter_turn_rotation_and_refuses_any_other() {
    let base = render(
        &section_doc("A", 0),
        &Fonts::std14(),
        &RenderOptions::default(),
    );
    let merge = |part: &[u8]| {
        merge_pdfs(
            &[MergePart {
                title: "Part",
                bytes: part,
            }],
            &MergeOptions {
                info: info(),
                ..MergeOptions::default()
            },
        )
    };
    for ok in [0, 90, 180, 270] {
        let m = merge(&with_rotate(&base, ok)).unwrap();
        let pdf = Pdf::parse(m);
        assert_eq!(pdf.obj(pdf.pages()[0]).get("Rotate").map(V::int), Some(ok));
    }
    for odd in [45, 1, 360, -90, 91] {
        assert_eq!(
            merge(&with_rotate(&base, odd)),
            Err(FolioError::Malformed("page rotation is not as written")),
            "{odd}"
        );
    }
}

// REQ: FOLIO-REQ-202
#[test]
fn the_button_lands_right_on_an_a4_page_with_non_integer_sizes_in_every_rotation() {
    let f = Fonts::std14();
    let a4 = Document {
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: Emu::from_raw(7_560_000),
                height: Emu::from_raw(10_692_000),
                margin: pts(60),
            },
            vec![para(vec![t("A4 page")])],
        )]),
        ..section_doc("A4", 0)
    };
    let base = render(&a4, &f, &RenderOptions::default());
    let size = Pdf::parse(base.clone()).obj(Pdf::parse(base.clone()).pages()[0]);
    let boxed: Vec<f64> = size
        .get("MediaBox")
        .unwrap()
        .arr()
        .iter()
        .map(num)
        .collect();
    assert_eq!(boxed, vec![0.0, 0.0, 595.276, 841.89]);
    let want: [(i64, [f64; 4], &str); 4] = [
        (0, [507.276, 24.0, 571.276, 44.0], "1 0 0 1 507.276 24 cm"),
        (
            90,
            [547.276, 749.89, 567.276, 813.89],
            "0 1 -1 0 567.276 749.89 cm",
        ),
        (180, [24.0, 797.89, 88.0, 817.89], "-1 0 0 -1 88 817.89 cm"),
        (270, [28.0, 28.0, 48.0, 92.0], "0 -1 1 0 28 92 cm"),
    ];
    for (rotate, expected, cm) in want {
        let part = if rotate == 0 {
            base.clone()
        } else {
            with_rotate(&base, rotate)
        };
        let secs = [BinderSection::new("A4", &part)];
        let binder = Binder::new("A4", &secs).with_options(options());
        let pdf = Pdf::parse(assemble_binder(&binder, &f, &Theme::standard()).unwrap());
        let page = pdf.pages()[1];
        let a = index_links(&pdf, page).remove(0);
        assert_eq!(rect(&a), expected.to_vec(), "rotate {rotate}");
        let stamp = String::from_utf8_lossy(&streams(&pdf, page)[1]).to_string();
        assert!(stamp.contains(cm), "rotate {rotate}: {stamp}");
    }
}

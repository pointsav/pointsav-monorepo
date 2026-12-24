// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Page references as links in the PDF (REQ-194, REQ-195): an `Inline::PageRef` is a clickable
//! internal link over its page label, a `GoTo` action to the named destination of its anchor, with
//! the print flag and no border; tagged output gives each one a `Link` element with an object
//! reference to the annotation; and `merge_pdfs` keeps each link pointing at its own part's page.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines,
    clippy::panic,
    clippy::expect_used,
    clippy::cast_precision_loss
)]

mod common;

use common::{Pdf, V};
use std::collections::BTreeMap;
use tool_folio_core::{Emu, Limits};
use tool_folio_ir::{
    Block, Body, BreakKind, Document, Inline, Meta, PageSetup, Pagination, Para, Section,
};
use tool_folio_layout::{Fonts, Theme};
use tool_folio_pdf::{merge_pdfs, render_pdf, Info, MergeOptions, MergePart, PdfA, RenderOptions};

fn pts(n: i64) -> Emu {
    Emu::from_points(n).unwrap()
}

fn para(inlines: Vec<Inline>) -> Block {
    Block::Para(Para {
        role: String::new(),
        inlines,
        pagination: Pagination::default(),
        align: None,
    })
}

fn t(s: &str) -> Inline {
    Inline::Text(s.into())
}

/// Page 1 refers to the anchor `a` (on page 2) and `b` (on page 3); `tag` makes the part's text
/// differ from another part's, the anchor names stay the same.
fn doc(tag: &str) -> Document {
    let blocks = vec![
        para(vec![
            t(&format!("{tag} see page ")),
            Inline::PageRef("a".into()),
            t(" and page "),
            Inline::PageRef("b".into()),
            t("."),
        ]),
        Block::Break(BreakKind::Page),
        para(vec![Inline::Anchor("a".into()), t("Second page")]),
        Block::Break(BreakKind::Page),
        para(vec![Inline::Anchor("b".into()), t("Third page")]),
    ];
    Document {
        meta: Meta {
            title: format!("Reference {tag}"),
            author: "Synthetic Author".into(),
            date: "2026-01-02".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: pts(300),
                height: pts(400),
                margin: pts(30),
            },
            blocks,
        )]),
    }
}

fn render(d: &Document, opts: &RenderOptions) -> Vec<u8> {
    render_pdf(d, &Fonts::std14(), &Theme::standard(), opts).unwrap()
}

fn num(v: &V) -> f64 {
    match v {
        V::Int(n) => *n as f64,
        V::Real(r) => *r,
        other => panic!("not a number: {other:?}"),
    }
}

/// Named destinations as `(page index, left, top)`.
fn dests(pdf: &Pdf) -> BTreeMap<Vec<u8>, (usize, f64, f64)> {
    let pages = pdf.pages();
    let names = pdf.catalog().get("Names").cloned().unwrap();
    let tree = pdf.obj(names.get("Dests").unwrap().rf());
    let mut out = BTreeMap::new();
    for pair in tree.get("Names").unwrap().arr().chunks(2) {
        let V::Str(k) = &pair[0] else { panic!() };
        let a = pair[1].arr();
        assert_eq!(a[1], V::Name("XYZ".into()));
        let page = pages.iter().position(|p| *p == a[0].rf()).unwrap();
        out.insert(k.clone(), (page, num(&a[2]), num(&a[3])));
    }
    out
}

/// The link annotations of a page: `(dictionary, destination name)`.
fn links(pdf: &Pdf, page: usize) -> Vec<(V, Vec<u8>)> {
    let p = pdf.obj(pdf.pages()[page]);
    let Some(annots) = p.get("Annots") else {
        return Vec::new();
    };
    annots
        .arr()
        .iter()
        .map(|a| {
            let d = pdf.obj(a.rf());
            assert_eq!(d.get("Subtype"), Some(&V::Name("Link".into())));
            let act = d.get("A").unwrap();
            assert_eq!(act.get("S").unwrap().name(), "GoTo");
            let V::Str(n) = act.get("D").unwrap() else {
                panic!()
            };
            let n = n.clone();
            (d, n)
        })
        .collect()
}

/// The `Link` elements of the structure tree with their annotation objects.
fn link_elements(pdf: &Pdf) -> Vec<(Vec<usize>, usize)> {
    fn walk(pdf: &Pdf, id: usize, out: &mut Vec<(Vec<usize>, usize)>) {
        let d = pdf.obj(id);
        let mut objrs = Vec::new();
        let mut mcrs = 0;
        for k in d.get("K").map_or(&[][..], V::arr) {
            match k {
                V::Ref(c) => walk(pdf, *c, out),
                V::Dict(m) if m["Type"] == V::Name("OBJR".into()) => objrs.push(m["Obj"].rf()),
                V::Dict(m) if m["Type"] == V::Name("MCR".into()) => mcrs += 1,
                _ => {}
            }
        }
        if d.get("S") == Some(&V::Name("Link".into())) {
            out.push((objrs, mcrs));
        }
    }
    let root = pdf.obj(pdf.catalog().get("StructTreeRoot").unwrap().rf());
    let mut out = Vec::new();
    walk(pdf, root.get("K").unwrap().rf(), &mut out);
    out
}

// REQ: FOLIO-REQ-194
#[test]
fn a_page_reference_is_a_goto_link_to_the_page_of_its_anchor() {
    let pdf = Pdf::parse(render(&doc("A"), &RenderOptions::default()));
    let d = dests(&pdf);
    let on_first = links(&pdf, 0);
    assert_eq!(on_first.len(), 2);
    assert!(links(&pdf, 1).is_empty() && links(&pdf, 2).is_empty());
    assert_eq!(on_first[0].1, b"a");
    assert_eq!(on_first[1].1, b"b");
    // The destination is the anchor's position on its page: page 2 and page 3, not the top of page.
    assert_eq!(d[&b"a"[..]].0, 1);
    assert_eq!(d[&b"b"[..]].0, 2);
    assert!(d[&b"a"[..]].2 > 0.0 && d[&b"a"[..]].2 < 400.0);
    let mut last_right = 0.0;
    for (a, _) in &on_first {
        // Print flag, no border, no appearance, no colour, no transparency.
        assert_eq!(a.get("F"), Some(&V::Int(4)));
        assert_eq!(
            a.get("Border"),
            Some(&V::Arr(vec![V::Int(0), V::Int(0), V::Int(0)]))
        );
        for key in ["AP", "C", "CA", "BS", "H", "Dest"] {
            assert!(a.get(key).is_none(), "{key}");
        }
        // The rectangle lies in the margin box, to the right of the earlier one, a label wide.
        let r: Vec<f64> = a.get("Rect").unwrap().arr().iter().map(num).collect();
        assert!(
            r[0] >= 30.0 && r[2] <= 270.0 && r[1] >= 30.0 && r[3] <= 370.0,
            "{r:?}"
        );
        let width = r[2] - r[0];
        assert!(width > 2.0 && width < 20.0, "one digit wide: {width}");
        assert!(r[0] > last_right);
        last_right = r[2];
        assert!(a.get("StructParent").is_some());
        let V::Str(c) = a.get("Contents").unwrap() else {
            panic!()
        };
        assert!(c == b"2" || c == b"3", "{c:?}");
    }
    // The text shows the page labels as before.
    let shown = pdf.content(pdf.pages()[0]).join("\n");
    assert!(
        shown.contains("(2) Tj") && shown.contains("(3) Tj"),
        "{shown}"
    );
}

// REQ: FOLIO-REQ-194
#[test]
fn tagged_output_gives_each_page_reference_a_link_element_with_its_annotation() {
    let pdf = Pdf::parse(render(&doc("A"), &RenderOptions::default()));
    let annots: Vec<usize> = pdf
        .obj(pdf.pages()[0])
        .get("Annots")
        .unwrap()
        .arr()
        .iter()
        .map(V::rf)
        .collect();
    let els = link_elements(&pdf);
    assert_eq!(els.len(), 2);
    for ((objrs, mcrs), annot) in els.iter().zip(&annots) {
        assert_eq!(objrs, &[*annot]);
        assert_eq!(*mcrs, 1, "the label is marked content inside the Link");
    }
    // Untagged output has the same links and no structure.
    let plain = Pdf::parse(render(
        &doc("A"),
        &RenderOptions {
            tagged: false,
            ..RenderOptions::default()
        },
    ));
    assert_eq!(links(&plain, 0).len(), 2);
    assert!(plain.catalog().get("StructTreeRoot").is_none());
    assert!(links(&plain, 0)
        .iter()
        .all(|(a, _)| a.get("StructParent").is_none()));
}

// REQ: FOLIO-REQ-194
#[test]
fn pdfa_and_pdfua_output_keeps_the_page_reference_links_conforming() {
    let lim = Limits::default();
    let tinos = Fonts::tinos(&lim).unwrap();
    for pdfa in [PdfA::A2b, PdfA::A3b] {
        let opts = RenderOptions {
            pdfa: Some(pdfa),
            pdfua: true,
            ..RenderOptions::default()
        };
        let bytes = render_pdf(&doc("A"), &tinos, &Theme::standard(), &opts).unwrap();
        let pdf = Pdf::parse(bytes.clone());
        let on_first = links(&pdf, 0);
        assert_eq!(on_first.len(), 2);
        for (a, _) in &on_first {
            assert_eq!(a.get("F"), Some(&V::Int(4)));
            assert!(a.get("Contents").is_some() && a.get("StructParent").is_some());
            assert!(a.get("AP").is_none() && a.get("CA").is_none());
        }
        assert_eq!(link_elements(&pdf).len(), 2);
        assert_eq!(
            render_pdf(&doc("A"), &tinos, &Theme::standard(), &opts).unwrap(),
            bytes
        );
    }
}

fn merge_opts(pdfa: Option<PdfA>) -> MergeOptions {
    MergeOptions {
        info: Info {
            title: Some("References".into()),
            author: Some("Synthetic Author".into()),
            creation_date: Some("2026-02-03".into()),
            lang: Some("en".into()),
            ..Info::default()
        },
        pdfa,
        pdfua: pdfa.is_some(),
        ..MergeOptions::default()
    }
}

// REQ: FOLIO-REQ-195
#[test]
fn page_reference_links_keep_their_own_part_after_a_merge() {
    let lim = Limits::default();
    let tinos = Fonts::tinos(&lim).unwrap();
    for pdfa in [None, Some(PdfA::A2b), Some(PdfA::A3b)] {
        let ropts = RenderOptions {
            pdfa,
            pdfua: pdfa.is_some(),
            ..RenderOptions::default()
        };
        // Three parts, one of them longer, all with the anchors `a` and `b`.
        let tags = ["A", "B", "C"];
        let bytes: Vec<Vec<u8>> = tags
            .iter()
            .map(|g| render_pdf(&doc(g), &tinos, &Theme::standard(), &ropts).unwrap())
            .collect();
        let parts: Vec<MergePart<'_>> = bytes
            .iter()
            .zip(tags)
            .map(|(b, g)| MergePart { title: g, bytes: b })
            .collect();
        let out = merge_pdfs(&parts, &merge_opts(pdfa)).unwrap();
        assert_eq!(out, merge_pdfs(&parts, &merge_opts(pdfa)).unwrap());
        let pdf = Pdf::parse(out);
        assert_eq!(pdf.pages().len(), 9);
        let d = dests(&pdf);
        for part in 0..3 {
            let first = part * 3;
            let on_first = links(&pdf, first);
            assert_eq!(on_first.len(), 2, "part {part}");
            for (i, (a, name)) in on_first.iter().enumerate() {
                assert_eq!(a.get("F"), Some(&V::Int(4)));
                let want = format!("part{}:{}", part + 1, ["a", "b"][i]);
                assert_eq!(name, want.as_bytes());
                // The destination is on the part's own second or third page, at the same place.
                let (page, _, top) = d[name];
                assert_eq!(page, first + 1 + i);
                assert!(top > 0.0);
            }
            for p in 1..3 {
                assert!(links(&pdf, first + p).is_empty());
            }
        }
        assert_eq!(link_elements(&pdf).len(), 6);
        if pdfa.is_some() {
            for (objrs, _) in link_elements(&pdf) {
                assert_eq!(objrs.len(), 1);
            }
        }
    }
}

/// Anchors with names that need escaping in a PDF literal string; page `n + 2` holds anchor `n`.
const AWKWARD: [&str; 5] = [
    "a(b)",
    "back\\slash",
    "))((",
    "caf\u{e9} \u{4e2d}",
    "nul\0end",
];

fn awkward_doc(tag: &str) -> Document {
    let mut head = vec![t(tag)];
    let mut blocks = Vec::new();
    for name in AWKWARD {
        head.push(t(" "));
        head.push(Inline::PageRef(name.into()));
    }
    blocks.push(para(head));
    for name in AWKWARD {
        blocks.push(Block::Break(BreakKind::Page));
        blocks.push(para(vec![Inline::Anchor(name.into()), t("Target")]));
    }
    let mut d = doc(tag);
    d.body = Body::Flow(vec![Section::new(
        PageSetup {
            width: pts(300),
            height: pts(400),
            margin: pts(30),
        },
        blocks,
    )]);
    d
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// The `/D (...)` text a link to `name` must carry, written the way the writer must write it.
fn escaped_d(prefix: &str, name: &str) -> Vec<u8> {
    let mut out = b"/D (".to_vec();
    for b in prefix.bytes().chain(name.bytes()) {
        match b {
            b'(' | b')' | b'\\' => {
                out.push(b'\\');
                out.push(b);
            }
            0x20..=0x7E => out.push(b),
            _ => out.extend_from_slice(format!("\\{b:03o}").as_bytes()),
        }
    }
    out.push(b')');
    out
}

fn check_awkward(bytes: &[u8], prefix: &str, first_page: usize) {
    for name in AWKWARD {
        let want = escaped_d(prefix, name);
        assert!(
            contains(bytes, &want),
            "{name:?}: missing {}",
            String::from_utf8_lossy(&want)
        );
    }
    // Spot-check the exact text for the backslash and the parentheses.
    assert!(contains(
        bytes,
        format!("/D ({prefix}back\\\\slash)").as_bytes()
    ));
    assert!(contains(bytes, format!("/D ({prefix}a\\(b\\))").as_bytes()));
    assert!(contains(
        bytes,
        format!("/D ({prefix}\\)\\)\\(\\()").as_bytes()
    ));
    // The strict reader accepts the file and decodes every name back to the original bytes.
    let pdf = Pdf::parse(bytes.to_vec());
    let d = dests(&pdf);
    let on_first = links(&pdf, first_page);
    assert_eq!(on_first.len(), AWKWARD.len());
    for (i, name) in AWKWARD.iter().enumerate() {
        let want = format!("{prefix}{name}");
        assert_eq!(on_first[i].1, want.as_bytes());
        assert_eq!(d[want.as_bytes()].0, first_page + 1 + i);
    }
}

// REQ: FOLIO-REQ-194
#[test]
fn anchor_names_with_parentheses_backslashes_nul_and_non_ascii_are_escaped_in_links() {
    let lim = Limits::default();
    let tinos = Fonts::tinos(&lim).unwrap();
    for pdfa in [None, Some(PdfA::A2b)] {
        let opts = RenderOptions {
            pdfa,
            pdfua: pdfa.is_some(),
            ..RenderOptions::default()
        };
        let bytes = render_pdf(&awkward_doc("A"), &tinos, &Theme::standard(), &opts).unwrap();
        check_awkward(&bytes, "", 0);
    }
}

// REQ: FOLIO-REQ-195
#[test]
fn merged_parts_keep_the_escaped_names_under_their_prefix() {
    let lim = Limits::default();
    let tinos = Fonts::tinos(&lim).unwrap();
    for pdfa in [None, Some(PdfA::A2b)] {
        let ropts = RenderOptions {
            pdfa,
            pdfua: pdfa.is_some(),
            ..RenderOptions::default()
        };
        let bytes: Vec<Vec<u8>> = ["A", "B"]
            .iter()
            .map(|g| render_pdf(&awkward_doc(g), &tinos, &Theme::standard(), &ropts).unwrap())
            .collect();
        let parts: Vec<MergePart<'_>> = bytes
            .iter()
            .zip(["A", "B"])
            .map(|(b, g)| MergePart { title: g, bytes: b })
            .collect();
        let out = merge_pdfs(&parts, &merge_opts(pdfa)).unwrap();
        let per = AWKWARD.len() + 1;
        check_awkward(&out, "part1:", 0);
        check_awkward(&out, "part2:", per);
        assert!(contains(&out, b"/D (part2:back\\\\slash)"));
    }
}

/// Write the files for the external oracles when `FOLIO_ORACLE_DIR` names a directory.
#[test]
fn write_page_reference_files_for_the_external_oracles() {
    let Some(dir) = std::env::var_os("FOLIO_ORACLE_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let tinos = Fonts::tinos(&Limits::default()).unwrap();
    for (name, pdfa) in [("plain", None), ("pdfa", Some(PdfA::A2b))] {
        let ropts = RenderOptions {
            pdfa,
            pdfua: pdfa.is_some(),
            ..RenderOptions::default()
        };
        let bytes: Vec<Vec<u8>> = ["A", "B", "C"]
            .iter()
            .map(|g| render_pdf(&doc(g), &tinos, &Theme::standard(), &ropts).unwrap())
            .collect();
        std::fs::write(dir.join(format!("part-{name}.pdf")), &bytes[0]).unwrap();
        let parts: Vec<MergePart<'_>> = bytes
            .iter()
            .zip(["A", "B", "C"])
            .map(|(b, g)| MergePart { title: g, bytes: b })
            .collect();
        std::fs::write(
            dir.join(format!("merged-{name}.pdf")),
            merge_pdfs(&parts, &merge_opts(pdfa)).unwrap(),
        )
        .unwrap();
    }
}

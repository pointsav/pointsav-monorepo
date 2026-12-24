// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! PDF merge and assembly (task F6): synthetic parts rendered by `render_pdf`, merged with
//! `merge_pdfs`, and the result read back with the test reader of `common` (an independent
//! reader: it shares no code with the crate's strict reader).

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
    clippy::items_after_statements,
    clippy::format_collect
)]

mod common;

use common::{Pdf, V};
use std::collections::{BTreeMap, BTreeSet};
use tool_folio_codec::sha256;
use tool_folio_core::{Emu, FolioError, Limits};
use tool_folio_ir::{
    Block, Body, BreakKind, Document, Heading, Inline, Meta, PageSetup, Pagination, Para, Section,
};
use tool_folio_layout::{Fonts, Theme};
use tool_folio_pdf::{merge_pdfs, render_pdf, Info, MergeOptions, MergePart, PdfA, RenderOptions};

fn pts(n: i64) -> Emu {
    Emu::from_points(n).unwrap()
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

fn t(s: &str) -> Inline {
    Inline::Text(s.into())
}

/// A synthetic tab: a level-1 heading, a paragraph with an internal link to the anchor `note`
/// (the same anchor name in every part) and an external link, `extra` filler paragraphs (so a
/// part can run to more than one page), and a level-2 heading that holds the anchor.
fn part_doc(tab: &str, extra: usize) -> Document {
    let mut blocks = vec![
        heading(1, vec![t(&format!("Tab {tab}"))]),
        para(vec![
            t("See the "),
            Inline::Link {
                target: "#note".into(),
                text: "note".into(),
            },
            t(" or "),
            Inline::Link {
                target: "https://example.org/synthetic".into(),
                text: "the site".into(),
            },
            t("."),
        ]),
    ];
    for k in 0..extra {
        blocks.push(para(vec![t(&format!(
            "Filler paragraph {k} of tab {tab}: alpha bravo charlie delta echo foxtrot golf hotel."
        ))]));
    }
    blocks.push(heading(
        2,
        vec![Inline::Anchor("note".into()), t(&format!("Note {tab}"))],
    ));
    blocks.push(para(vec![t("Closing text.")]));
    Document {
        meta: Meta {
            title: format!("Synthetic tab {tab}"),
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

fn render(d: &Document, fonts: &Fonts<'_>, opts: &RenderOptions) -> Vec<u8> {
    render_pdf(d, fonts, &Theme::standard(), opts).unwrap()
}

/// Three parts (one, three and two-ish pages), standard-14, tagged by default.
fn three(opts: &RenderOptions) -> Vec<Vec<u8>> {
    let f = Fonts::std14();
    vec![
        render(&part_doc("A", 0), &f, opts),
        render(&part_doc("B", 30), &f, opts),
        render(&part_doc("C", 12), &f, opts),
    ]
}

fn parts<'a>(bytes: &'a [Vec<u8>], titles: &[&'a str]) -> Vec<MergePart<'a>> {
    bytes
        .iter()
        .zip(titles)
        .map(|(b, t)| MergePart { title: t, bytes: b })
        .collect()
}

fn merge_opts() -> MergeOptions {
    MergeOptions {
        info: Info {
            title: Some("Synthetic binder".into()),
            author: Some("Synthetic Author".into()),
            creation_date: Some("2026-02-03".into()),
            lang: Some("en".into()),
            ..Info::default()
        },
        ..MergeOptions::default()
    }
}

const TITLES: [&str; 3] = ["Tab A: opening", "Tab B: schedules", "Tab C: closing"];

fn merged(bytes: &[Vec<u8>]) -> Vec<u8> {
    merge_pdfs(&parts(bytes, &TITLES), &merge_opts()).unwrap()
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

/// The bytes of every page's content stream, in page order.
fn contents(pdf: &Pdf) -> Vec<Vec<u8>> {
    pdf.pages()
        .iter()
        .map(|p| {
            let d = pdf.obj(*p);
            pdf.stream(d.get("Contents").unwrap().rf()).to_vec()
        })
        .collect()
}

/// Every reference in every object points at an object of the file.
fn refs_resolve(pdf: &Pdf) {
    fn walk(v: &V, n: usize) {
        match v {
            V::Ref(r) => assert!(*r >= 1 && *r < n, "dangling reference {r}"),
            V::Arr(a) => a.iter().for_each(|x| walk(x, n)),
            V::Dict(d) => d.values().for_each(|x| walk(x, n)),
            _ => {}
        }
    }
    let n = pdf.count_objects();
    for id in 1..n {
        walk(&pdf.obj(id), n);
    }
}

fn names_tree(pdf: &Pdf) -> BTreeMap<Vec<u8>, usize> {
    let cat = pdf.catalog();
    let mut out = BTreeMap::new();
    let Some(names) = cat.get("Names") else {
        return out;
    };
    let pages = pdf.pages();
    let tree = pdf.obj(names.get("Dests").unwrap().rf());
    let arr = tree.get("Names").unwrap().arr();
    for pair in arr.chunks(2) {
        let V::Str(k) = &pair[0] else { panic!() };
        let page = pages
            .iter()
            .position(|p| *p == pair[1].arr()[0].rf())
            .unwrap();
        out.insert(k.clone(), page);
    }
    out
}

// ---------------------------------------------------------------------------------------

// REQ: FOLIO-REQ-179
#[test]
fn three_parts_merge_in_order_with_their_pages_unchanged() {
    let bytes = three(&RenderOptions::default());
    let out = merged(&bytes);
    let pdf = Pdf::parse(out.clone());
    let sources: Vec<Pdf> = bytes.iter().map(|b| Pdf::parse(b.clone())).collect();
    let counts: Vec<usize> = sources.iter().map(|s| s.pages().len()).collect();
    assert!(
        counts.iter().all(|c| *c >= 1) && counts[1] >= 2,
        "{counts:?}"
    );
    assert_eq!(pdf.pages().len(), counts.iter().sum::<usize>());
    // Page content streams are the parts' streams, byte for byte and in order.
    let want: Vec<Vec<u8>> = sources.iter().flat_map(contents).collect();
    assert_eq!(contents(&pdf), want);
    // Page sizes are carried.
    for p in pdf.pages() {
        let mb = pdf.obj(p).get("MediaBox").unwrap().clone();
        assert_eq!(
            mb,
            V::Arr(vec![V::Int(0), V::Int(0), V::Int(300), V::Int(400)])
        );
    }
    refs_resolve(&pdf);
    // Information dictionary from the options; no clock.
    let info_at = out.windows(6).rposition(|w| w == b"/Info ").unwrap();
    let id: usize = String::from_utf8_lossy(&out[info_at + 6..])
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let info = pdf.obj(id);
    assert_eq!(text_of(info.get("Title").unwrap()), "Synthetic binder");
    assert_eq!(
        text_of(info.get("CreationDate").unwrap()),
        "D:20260203000000Z"
    );
    assert_eq!(text_of(info.get("Producer").unwrap()), "tool-folio-pdf");
    assert_eq!(pdf.catalog().get("Lang"), Some(&V::Str(b"en".to_vec())));
    // The trailer ID is the SHA-256 of the body, as the writer makes it.
    let xref = common::rfind(&out, b"\nxref\n") + 1;
    let digest = sha256(&out[..xref]);
    let hex: String = digest[..16].iter().map(|b| format!("{b:02X}")).collect();
    assert!(String::from_utf8_lossy(&out[xref..]).contains(&format!("/ID [<{hex}> <{hex}>]")));
}

// REQ: FOLIO-REQ-179
#[test]
fn merging_is_deterministic() {
    let bytes = three(&RenderOptions::default());
    let a = merged(&bytes);
    let b = merged(&three(&RenderOptions::default()));
    assert_eq!(a, b);
    assert_eq!(sha256(&a), sha256(&merged(&bytes)));
    // The order of the parts is the order of the pages.
    let swapped = vec![bytes[2].clone(), bytes[0].clone(), bytes[1].clone()];
    let c = merged(&swapped);
    assert_ne!(a, c);
    let first = Pdf::parse(c);
    assert_eq!(
        contents(&first)[0],
        contents(&Pdf::parse(bytes[2].clone()))[0]
    );
}

// REQ: FOLIO-REQ-181
#[test]
fn the_outline_has_one_entry_per_part_with_its_own_outline_nested() {
    let bytes = three(&RenderOptions::default());
    let pdf = Pdf::parse(merged(&bytes));
    let marks = outline(&pdf);
    assert_eq!(
        marks.iter().map(|m| m.0.as_str()).collect::<Vec<_>>(),
        TITLES.to_vec()
    );
    let mut offset = 0;
    for (m, src) in marks.iter().zip(&bytes) {
        let s = Pdf::parse(src.clone());
        // The part entry leads to the part's first page.
        assert_eq!(m.1, offset);
        // The part's own outline, shifted to its pages.
        let own = outline(&s);
        assert_ne!(own.len(), 0);
        fn shift(m: &[Mark], by: usize) -> Vec<Mark> {
            m.iter()
                .map(|k| Mark(k.0.clone(), k.1 + by, shift(&k.2, by)))
                .collect()
        }
        assert_eq!(m.2, shift(&own, offset));
        offset += s.pages().len();
    }
    assert_eq!(marks[1].2[0].0, "Tab B");
    assert_eq!(marks[1].2[0].2[0].0, "Note B");
    assert_eq!(
        pdf.catalog().get("PageMode"),
        Some(&V::Name("UseOutlines".into()))
    );
}

// REQ: FOLIO-REQ-182
#[test]
fn links_inside_a_part_keep_their_targets() {
    let bytes = three(&RenderOptions::default());
    let pdf = Pdf::parse(merged(&bytes));
    let names = names_tree(&pdf);
    // Every part had the anchor `note`; each is now named after its part.
    let mut offset = 0;
    for (i, src) in bytes.iter().enumerate() {
        let s = Pdf::parse(src.clone());
        let own = names_tree(&s);
        for (k, page) in &own {
            let mut key = format!("part{}:", i + 1).into_bytes();
            key.extend_from_slice(k);
            assert_eq!(names.get(&key), Some(&(page + offset)), "{key:?}");
        }
        offset += s.pages().len();
    }
    // Every GoTo action names a destination of the tree, of its own part.
    let pages = pdf.pages();
    let mut gotos = 0;
    let mut uris = 0;
    for (pi, p) in pages.iter().enumerate() {
        let Some(annots) = pdf.obj(*p).get("Annots").cloned() else {
            continue;
        };
        for a in annots.arr() {
            let d = pdf.obj(a.rf());
            let action = d.get("A").unwrap();
            match action.get("S").unwrap().name() {
                "GoTo" => {
                    let V::Str(n) = action.get("D").unwrap() else {
                        panic!()
                    };
                    let target = names[n];
                    let part = |page: usize| {
                        let mut o = 0;
                        for (k, b) in bytes.iter().enumerate() {
                            let c = Pdf::parse(b.clone()).pages().len();
                            if page < o + c {
                                return k;
                            }
                            o += c;
                        }
                        panic!()
                    };
                    assert_eq!(part(target), part(pi));
                    assert!(n.starts_with(format!("part{}:", part(pi) + 1).as_bytes()));
                    gotos += 1;
                }
                "URI" => uris += 1,
                other => panic!("{other}"),
            }
        }
    }
    assert_eq!((gotos, uris), (3, 3));
}

// REQ: FOLIO-REQ-183
#[test]
fn tagged_parts_merge_into_one_structure_tree() {
    let bytes = three(&RenderOptions::default());
    let pdf = Pdf::parse(merged(&bytes));
    let cat = pdf.catalog();
    assert_eq!(
        cat.get("MarkInfo").unwrap().get("Marked"),
        Some(&V::Word("true".into()))
    );
    let root = pdf.obj(cat.get("StructTreeRoot").unwrap().rf());
    let doc = pdf.obj(root.get("K").unwrap().rf());
    assert_eq!(doc.get("S").unwrap().name(), "Document");
    let kids = doc.get("K").unwrap().arr();
    assert_eq!(kids.len(), 3);
    for k in kids {
        let p = pdf.obj(k.rf());
        assert_eq!(p.get("S").unwrap().name(), "Part");
        assert_eq!(p.get("P").unwrap().rf(), root.get("K").unwrap().rf());
    }
    // The parent tree: the keys of every page and annotation are distinct and present; their
    // number is the sum of the parts' next keys.
    let nums = pdf.obj(root.get("ParentTree").unwrap().rf());
    let arr = nums.get("Nums").unwrap().arr();
    let keys: BTreeMap<i64, V> = arr.chunks(2).map(|c| (c[0].int(), c[1].clone())).collect();
    let next_sum: i64 = bytes
        .iter()
        .map(|b| {
            let s = Pdf::parse(b.clone());
            let r = s.obj(s.catalog().get("StructTreeRoot").unwrap().rf());
            r.get("ParentTreeNextKey").unwrap().int()
        })
        .sum();
    assert_eq!(root.get("ParentTreeNextKey").unwrap().int(), next_sum);
    assert_eq!(keys.len() as i64, next_sum);
    let mut seen = BTreeSet::new();
    for p in pdf.pages() {
        let d = pdf.obj(p);
        let k = d.get("StructParents").unwrap().int();
        assert!(seen.insert(k));
        // Each marked-content parent is a structure element whose page is this page.
        for e in keys[&k].arr() {
            let el = pdf.obj(e.rf());
            assert_eq!(el.get("Type").unwrap().name(), "StructElem");
        }
        if let Some(annots) = d.get("Annots") {
            for a in annots.arr() {
                let k = pdf.obj(a.rf()).get("StructParent").unwrap().int();
                assert!(seen.insert(k));
                let owner = pdf.obj(keys[&k].rf());
                assert_eq!(owner.get("S").unwrap().name(), "Link");
            }
        }
    }
    assert_eq!(seen.len() as i64, next_sum);
}

// REQ: FOLIO-REQ-183
#[test]
fn untagged_parts_merge_untagged_and_mixed_tagging_is_refused() {
    let plain = RenderOptions {
        tagged: false,
        ..RenderOptions::default()
    };
    let bytes = three(&plain);
    let pdf = Pdf::parse(merged(&bytes));
    assert!(pdf.catalog().get("StructTreeRoot").is_none());
    assert!(pdf.catalog().get("MarkInfo").is_none());
    let tagged = three(&RenderOptions::default());
    let mixed = vec![bytes[0].clone(), tagged[1].clone()];
    assert!(matches!(
        merge_pdfs(&parts(&mixed, &TITLES), &merge_opts()),
        Err(FolioError::Unsupported(_))
    ));
    // PDF/UA needs tagged parts, a title and a language.
    let ua = MergeOptions {
        pdfua: true,
        ..merge_opts()
    };
    assert!(merge_pdfs(&parts(&bytes, &TITLES), &ua).is_err());
    let mut no_title = ua.clone();
    no_title.info.title = None;
    assert_eq!(
        merge_pdfs(&parts(&tagged, &TITLES), &no_title),
        Err(FolioError::Invalid("PDF/UA needs a document title"))
    );
    assert!(merge_pdfs(&parts(&tagged, &TITLES), &ua).is_ok());
}

// REQ: FOLIO-REQ-184
#[test]
fn pdfa_parts_with_tinos_merge_to_pdfa_structure() {
    let lim = Limits::default();
    let tinos = Fonts::tinos(&lim).unwrap();
    let opts = RenderOptions {
        pdfa: Some(PdfA::A2b),
        pdfua: true,
        compress_content: true,
        ..RenderOptions::default()
    };
    let bytes: Vec<Vec<u8>> = [("A", 0), ("B", 25), ("C", 3)]
        .iter()
        .map(|(t, n)| render(&part_doc(t, *n), &tinos, &opts))
        .collect();
    let m = MergeOptions {
        pdfa: Some(PdfA::A2b),
        pdfua: true,
        ..merge_opts()
    };
    let out = merge_pdfs(&parts(&bytes, &TITLES), &m).unwrap();
    assert_eq!(out, merge_pdfs(&parts(&bytes, &TITLES), &m).unwrap());
    let pdf = Pdf::parse(out.clone());
    let cat = pdf.catalog();
    let xmp = String::from_utf8(pdf.stream(cat.get("Metadata").unwrap().rf()).to_vec()).unwrap();
    assert!(xmp.contains("<pdfaid:part>2</pdfaid:part>"));
    assert!(xmp.contains("<pdfuaid:part>1</pdfuaid:part>"));
    assert!(xmp.contains("Synthetic binder"));
    assert!(xmp.contains("<xmp:CreateDate>2026-02-03T00:00:00Z</xmp:CreateDate>"));
    assert_eq!(cat.get("OutputIntents").unwrap().arr().len(), 1);
    // One XMP packet and one output profile: the parts' own were dropped.
    let s = String::from_utf8_lossy(&out);
    assert_eq!(s.matches("/Type /Metadata").count(), 1);
    assert_eq!(s.matches("/GTS_PDFA1").count(), 1);
    assert!(s.contains("/ModDate (D:20260203000000Z)"));
    // Every font is embedded, and each part's font programs are carried byte for byte.
    let programs = |p: &Pdf| -> Vec<Vec<u8>> {
        (1..p.count_objects())
            .filter_map(|id| {
                let o = p.obj(id);
                matches!(&o, V::Dict(d) if d.contains_key("Length1")).then(|| p.stream(id).to_vec())
            })
            .collect()
    };
    let want: Vec<Vec<u8>> = bytes
        .iter()
        .flat_map(|b| programs(&Pdf::parse(b.clone())))
        .collect();
    assert_ne!(want.len(), 0);
    assert_eq!(programs(&pdf), want);
    assert!(!s.contains("/Subtype /Type1"));
    // Links keep the print flag PDF/A asks for.
    assert_eq!(
        s.matches("/Subtype /Link").count(),
        s.matches("/F 4 ").count()
    );
    // A PDF/A merge with a part that is not PDF/A is refused.
    let mut mixed = bytes.clone();
    mixed[1] = render(&part_doc("B", 0), &tinos, &RenderOptions::default());
    assert_eq!(
        merge_pdfs(&parts(&mixed, &TITLES), &m),
        Err(FolioError::Unsupported(
            "a PDF/A merge needs every part written as PDF/A"
        ))
    );
    // Without `pdfa` the same parts merge to plain PDF.
    let plain = merge_pdfs(&parts(&bytes, &TITLES), &merge_opts()).unwrap();
    assert!(!String::from_utf8_lossy(&plain).contains("/Metadata"));
}

// REQ: FOLIO-REQ-179
#[test]
fn a_merged_file_merges_again() {
    let bytes = three(&RenderOptions::default());
    let first = merged(&bytes);
    let again = merge_pdfs(
        &[
            MergePart {
                title: "Volume one",
                bytes: &first,
            },
            MergePart {
                title: "Appendix",
                bytes: &bytes[0],
            },
        ],
        &merge_opts(),
    )
    .unwrap();
    let pdf = Pdf::parse(again);
    let n = Pdf::parse(first).pages().len() + Pdf::parse(bytes[0].clone()).pages().len();
    assert_eq!(pdf.pages().len(), n);
    let marks = outline(&pdf);
    assert_eq!(marks[0].0, "Volume one");
    assert_eq!(
        marks[0].2.iter().map(|m| m.0.as_str()).collect::<Vec<_>>(),
        TITLES.to_vec()
    );
    assert!(names_tree(&pdf).contains_key(b"part1:part2:note".as_slice()));
    refs_resolve(&pdf);
}

// REQ: FOLIO-REQ-180
#[test]
fn a_pdf_not_written_by_tool_folio_is_refused() {
    // A small, valid PDF in the common hand-written style (another producer's layout).
    let foreign = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>\nendobj\nxref\n0 4\n0000000000 65535 f \n0000000009 00000 n \n0000000058 00000 n \n0000000115 00000 n \ntrailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n186\n%%EOF\n";
    let ours = three(&RenderOptions::default());
    let try_one = |b: &[u8]| {
        merge_pdfs(
            &[
                MergePart {
                    title: "Ok",
                    bytes: &ours[0],
                },
                MergePart {
                    title: "Other",
                    bytes: b,
                },
            ],
            &merge_opts(),
        )
    };
    assert!(matches!(try_one(foreign), Err(FolioError::Unsupported(_))));
    // Our own file under another header.
    let mut v14 = ours[0].clone();
    v14[7] = b'4';
    assert!(matches!(try_one(&v14), Err(FolioError::Unsupported(_))));
    // Our own file with a carriage return before `endobj` (another writer's line ends).
    let crlf = replace_once(&ours[0], b"\nendobj\n", b"\r\nendobj\n");
    assert!(matches!(try_one(&crlf), Err(FolioError::Unsupported(_))));
    // An incremental update appended to our file.
    let mut updated = ours[0].clone();
    updated.extend_from_slice(b"1 0 obj\n<< >>\nendobj\nxref\n0 1\n0000000000 65535 f \ntrailer\n<< /Size 2 >>\nstartxref\n0\n%%EOF\n");
    assert!(try_one(&updated).is_err());
    // A content byte changed after writing: the ID no longer matches.
    let mut changed = ours[0].clone();
    let at = changed.windows(3).position(|w| w == b"BT\n").unwrap();
    changed[at] = b'b';
    assert_eq!(
        try_one(&changed),
        Err(FolioError::Malformed(
            "file /ID does not match its content (changed after it was written)"
        ))
    );
    // Another producer string with a recomputed ID is still refused.
    let other = replace_once(&ours[0], b"(tool-folio-pdf)", b"(tool-folio-xyz)");
    assert!(matches!(
        try_one(&fix_id(&other)),
        Err(FolioError::Unsupported(
            "PDF producer is not tool-folio-pdf"
        ))
    ));
    // No parts, an empty title.
    assert_eq!(
        merge_pdfs(&[], &merge_opts()),
        Err(FolioError::Invalid("no parts to merge"))
    );
    assert_eq!(
        merge_pdfs(
            &[MergePart {
                title: "",
                bytes: &ours[0]
            }],
            &merge_opts()
        ),
        Err(FolioError::Invalid("empty part title"))
    );
}

fn replace_once(b: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let at = b.windows(from.len()).position(|w| w == from).unwrap();
    [&b[..at], to, &b[at + from.len()..]].concat()
}

/// Recompute the trailer ID of a file whose body was changed in place (same length).
fn fix_id(b: &[u8]) -> Vec<u8> {
    let mut b = b.to_vec();
    let (Some(x), Some(id)) = (
        b.windows(6).rposition(|w| w == b"\nxref\n"),
        b.windows(6).rposition(|w| w == b"/ID [<"),
    ) else {
        return b;
    };
    if id + 67 > b.len() {
        return b;
    }
    let xref = x + 1;
    let digest = sha256(&b[..xref]);
    let hex: String = digest[..16].iter().map(|x| format!("{x:02X}")).collect();
    let at = id + 6;
    b[at..at + 32].copy_from_slice(hex.as_bytes());
    b[at + 35..at + 67].copy_from_slice(hex.as_bytes());
    b
}

// REQ: FOLIO-REQ-180
#[test]
fn truncated_and_garbage_input_is_refused_without_panic() {
    let ours = three(&RenderOptions::default());
    let one = |b: &[u8]| {
        merge_pdfs(
            &[MergePart {
                title: "Part",
                bytes: b,
            }],
            &merge_opts(),
        )
    };
    assert!(one(&ours[0]).is_ok());
    for cut in (0..ours[0].len()).step_by(41).chain([ours[0].len() - 1]) {
        assert!(one(&ours[0][..cut]).is_err(), "cut at {cut}");
    }
    for garbage in [
        &b""[..],
        b"%PDF-1.7\n",
        b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n",
        b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\nxref\n",
        b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n1 0 obj\n[[[[[[[[",
        b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n1 0 obj\n<< /Length 99999999999 >>\nstream\n",
        b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n1 0 obj\n<< /Length -1 >>\nstream\n",
        b"\x00\x01\x02\x03 not a pdf at all",
    ] {
        assert!(one(garbage).is_err());
    }
    let deep = [
        b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n1 0 obj\n".to_vec(),
        b"[".repeat(100_000),
    ]
    .concat();
    assert_eq!(one(&deep), Err(FolioError::Limit("PDF nesting depth")));
    // A tight file-size limit is honoured for the input.
    let small = MergeOptions {
        limits: Limits::default().with_max_file_bytes(100),
        ..merge_opts()
    };
    assert_eq!(
        merge_pdfs(
            &[MergePart {
                title: "Part",
                bytes: &ours[0]
            }],
            &small
        ),
        Err(FolioError::Limit("input PDF size"))
    );
}

/// Seeds of the `pdf` fuzz kind: each merges alone; every byte flip (with the ID recomputed so
/// the change reaches the structure checks) and every cut is an error or a deterministic result,
/// never a panic.
// REQ: FOLIO-REQ-185
#[test]
fn the_fuzz_corpus_seeds_merge_and_their_mutants_do_not_panic() {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assurance/fuzz-corpus/pdf");
    let mut seeds: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "bin"))
        .collect();
    seeds.sort();
    assert!(seeds.len() >= 3, "{seeds:?}");
    let run = |b: &[u8]| {
        merge_pdfs(
            &[
                MergePart {
                    title: "One",
                    bytes: b,
                },
                MergePart {
                    title: "Two",
                    bytes: b,
                },
            ],
            &merge_opts(),
        )
    };
    let mut accepted = 0;
    for seed in &seeds {
        let bytes = std::fs::read(seed).unwrap();
        assert!(run(&bytes).is_ok(), "{seed:?}");
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15 ^ bytes.len() as u64;
        for i in 0..300 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let mut m = bytes.clone();
            let at = (x as usize) % m.len();
            m[at] = match i % 4 {
                0 => b'(',
                1 => b'/',
                2 => (x >> 32) as u8,
                _ => b'0' + (x % 10) as u8,
            };
            let m = if i % 2 == 0 { fix_id(&m) } else { m };
            let a = run(&m);
            assert_eq!(a, run(&m));
            accepted += usize::from(a.is_ok());
        }
    }
    // Some flips land in stream data or a number and still merge; most are refused.
    assert!(accepted < seeds.len() * 300);
}

/// Write the fuzz seeds (`cargo test -p tool-folio-pdf --test merge -- --ignored`).
#[test]
#[ignore = "writes the seed corpus"]
fn write_fuzz_seeds() {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assurance/fuzz-corpus/pdf");
    std::fs::create_dir_all(&dir).unwrap();
    let f = Fonts::std14();
    let plain = RenderOptions {
        tagged: false,
        ..RenderOptions::default()
    };
    let tagged = render(&part_doc("A", 0), &f, &RenderOptions::default());
    let untagged = render(&part_doc("B", 0), &f, &plain);
    let both = vec![
        tagged.clone(),
        render(&part_doc("C", 0), &f, &RenderOptions::default()),
    ];
    let m = merge_pdfs(&parts(&both, &TITLES), &merge_opts()).unwrap();
    std::fs::write(dir.join("tagged.bin"), &tagged).unwrap();
    std::fs::write(dir.join("untagged.bin"), &untagged).unwrap();
    std::fs::write(dir.join("merged.bin"), &m).unwrap();
}

/// Write merged files for the external oracles when `FOLIO_ORACLE_DIR` names a directory.
#[test]
fn write_merged_files_for_the_external_oracles() {
    let Some(dir) = std::env::var_os("FOLIO_ORACLE_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bytes = three(&RenderOptions::default());
    std::fs::write(dir.join("merged-std14.pdf"), merged(&bytes)).unwrap();
    let tinos = Fonts::tinos(&Limits::default()).unwrap();
    let opts = RenderOptions {
        pdfa: Some(PdfA::A2b),
        pdfua: true,
        ..RenderOptions::default()
    };
    let t: Vec<Vec<u8>> = [("A", 0), ("B", 25), ("C", 3)]
        .iter()
        .map(|(n, k)| render(&part_doc(n, *k), &tinos, &opts))
        .collect();
    let m = MergeOptions {
        pdfa: Some(PdfA::A2b),
        pdfua: true,
        ..merge_opts()
    };
    std::fs::write(
        dir.join("merged-tinos-pdfa.pdf"),
        merge_pdfs(&parts(&t, &TITLES), &m).unwrap(),
    )
    .unwrap();
    for (i, b) in t.iter().enumerate() {
        std::fs::write(dir.join(format!("part-{i}.pdf")), b).unwrap();
    }
}

fn has(b: &[u8], needle: &str) -> bool {
    b.windows(needle.len()).any(|w| w == needle.as_bytes())
}

/// `bytes` with `from` replaced by the same-length `to` and the ID recomputed, so the file passes
/// the checksum and reaches the structure checks.
fn forge(bytes: &[u8], from: &str, to: &str) -> Vec<u8> {
    assert_eq!(from.len(), to.len(), "a forged edit keeps every offset");
    fix_id(&replace_once(bytes, from.as_bytes(), to.as_bytes()))
}

fn merge_one(b: &[u8]) -> Result<Vec<u8>, FolioError> {
    merge_pdfs(
        &[MergePart {
            title: "Part",
            bytes: b,
        }],
        &merge_opts(),
    )
}

/// A part of two sections of two pages each; the second restarts the page numbers, so its page
/// labels are 1, 2, 1, 2 with a run at page 0 and one at page 2.
fn labelled_part() -> Vec<u8> {
    let sec = |restart: bool| {
        let mut s = Section::new(
            PageSetup {
                width: pts(300),
                height: pts(400),
                margin: pts(30),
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
    let d = Document {
        meta: part_doc("L", 0).meta,
        body: Body::Flow(vec![sec(false), sec(true)]),
    };
    render(&d, &Fonts::std14(), &RenderOptions::default())
}

// REQ: FOLIO-REQ-179
#[test]
fn merged_page_labels_move_to_each_part_and_unlabelled_parts_continue_the_count() {
    let l = labelled_part();
    assert!(has(
        &l,
        "/PageLabels << /Nums [0 << /S /D /St 1 >> 2 << /S /D /St 1 >> ] >>"
    ));
    let plain = render(
        &part_doc("A", 0),
        &Fonts::std14(),
        &RenderOptions::default(),
    );
    // Part one has four pages, so the unlabelled part starts at page 4 and counts on from 5; the
    // labelled part's runs move to its own first page, and so do its runs in the second copy.
    let m = merge_pdfs(
        &[
            MergePart {
                title: "L",
                bytes: &l,
            },
            MergePart {
                title: "A",
                bytes: &plain,
            },
            MergePart {
                title: "L2",
                bytes: &l,
            },
        ],
        &merge_opts(),
    )
    .unwrap();
    let pages = 4 + 1 + 4;
    assert!(
        has(
            &m,
            "/PageLabels << /Nums [0 << /S /D /St 1 >> 2 << /S /D /St 1 >> 4 << /S /D /St 5 >> 5 << /S /D /St 1 >> 7 << /S /D /St 1 >> ] >>"
        ),
        "{pages} pages"
    );
}

// REQ: FOLIO-REQ-180
#[test]
fn forged_page_labels_are_refused() {
    let l = labelled_part();
    assert!(merge_one(&l).is_ok());
    let runs = "0 << /S /D /St 1 >> 2 << /S /D /St 1 >>";
    // Keys not strictly ascending, or at or past the part's page count.
    for (to, why) in [
        ("0 << /S /D /St 1 >> 0 << /S /D /St 1 >>", "equal keys"),
        (
            "0 << /S /D /St 1 >> 4 << /S /D /St 1 >>",
            "key at the page count",
        ),
        (
            "0 << /S /D /St 1 >> 9 << /S /D /St 1 >>",
            "key past the page count",
        ),
        ("1 << /S /D /St 1 >> 2 << /S /D /St 1 >>", "first key not 0"),
    ] {
        let f = forge(&l, runs, to);
        assert!(merge_one(&f).is_err(), "{why}");
    }
    assert_eq!(
        merge_one(&forge(&l, "2 << /S /D /St 1 >>", "0 << /S /D /St 1 >>")),
        Err(FolioError::Malformed(
            "page label keys are not ascending within the part"
        ))
    );
    // A label dictionary the writer would not write.
    let bad = Err(FolioError::Malformed("page label is not as written"));
    assert_eq!(merge_one(&forge(&l, "/St 1 >> 2", "/St -1>> 2")), bad);
    assert_eq!(merge_one(&forge(&l, "/St 1 >> 2", "/St 0 >> 2")), bad);
    assert_eq!(
        merge_one(&forge(&l, "/S /D /St 1 >> 2", "/S /r /St 1 >> 2")),
        bad
    );
}

// REQ: FOLIO-REQ-180
#[test]
fn forged_structure_numbers_are_refused() {
    let big = render(
        &part_doc("Z", 300),
        &Fonts::std14(),
        &RenderOptions::default(),
    );
    assert!(merge_one(&big).is_ok());
    let at = big
        .windows(20)
        .position(|w| w == b"/ParentTreeNextKey 2")
        .or_else(|| big.windows(19).position(|w| w == b"/ParentTreeNextKey "))
        .unwrap();
    let start = at + "/ParentTreeNextKey ".len();
    let width = big[start..]
        .iter()
        .take_while(|c| c.is_ascii_digit())
        .count();
    assert!(width >= 2, "a two-digit next key is needed here");
    let next: i64 = std::str::from_utf8(&big[start..start + width])
        .unwrap()
        .parse()
        .unwrap();
    let key = format!("/ParentTreeNextKey {next}");
    // Negative next key (`-1` padded with zeros to the same width).
    let negative = format!("/ParentTreeNextKey -{:0>w$}", 1, w = width - 1);
    assert_eq!(
        merge_one(&forge(&big, &key, &negative)),
        Err(FolioError::Malformed("negative parent tree next key"))
    );
    // The highest key equal to the next key.
    let equal = format!("/ParentTreeNextKey {:0>width$}", next - 1);
    assert_eq!(
        merge_one(&forge(&big, &key, &equal)),
        Err(FolioError::Malformed("parent tree key past the next key"))
    );
    // Entries out of order: the second key made equal to the first.
    let t = forge(&big, "/Nums [0 [", "/Nums [1 [");
    assert_eq!(
        merge_one(&t),
        Err(FolioError::Malformed("parent tree keys are not ascending"))
    );
}

// REQ: FOLIO-REQ-180
#[test]
fn forged_page_boxes_and_page_trees_are_refused() {
    let one = render(
        &part_doc("A", 20),
        &Fonts::std14(),
        &RenderOptions::default(),
    );
    assert!(merge_one(&one).is_ok());
    let boxed = Err(FolioError::Malformed("first page box is not as written"));
    for to in [
        "[0 1 300 400]",
        "[1 0 300 400]",
        "[0 0 300 /00]",
        "[0 0 300 [0]]",
        "[0 0 300 4 0]",
        "[0 0 300 nul]",
    ] {
        let r = merge_one(&forge(&one, "[0 0 300 400]", to));
        assert!(r.is_err(), "{to}");
        if !to.contains("nul") && !to.contains("[0]]") {
            assert_eq!(r, boxed, "{to}");
        }
    }
    // A page count that is not the number of pages, and a page listed twice.
    let line_at = one
        .windows(15)
        .position(|w| w == b"<< /Type /Pages")
        .unwrap();
    let line_end = line_at + one[line_at..].iter().position(|c| *c == b'\n').unwrap();
    let line = String::from_utf8(one[line_at..line_end].to_vec()).unwrap();
    let count: usize = line
        .rsplit("/Count ")
        .next()
        .unwrap()
        .trim_end_matches(" >>")
        .parse()
        .unwrap();
    assert!((2..9).contains(&count), "{line}");
    let counted: Result<Vec<u8>, FolioError> =
        Err(FolioError::Malformed("page count is not as written"));
    let wrong = line.replace(
        &format!("/Count {count} >>"),
        &format!("/Count {} >>", count + 1),
    );
    assert_eq!(merge_one(&forge(&one, &line, &wrong)), counted);
    let kids = line
        .split("/Kids [")
        .nth(1)
        .unwrap()
        .split(']')
        .next()
        .unwrap();
    let mut ids: Vec<&str> = kids.split(" R ").filter(|x| !x.is_empty()).collect();
    ids[1] = ids[0];
    let dup = line.replace(kids, &(ids.join(" R ") + " R "));
    assert_eq!(
        merge_one(&forge(&one, &line, &dup)),
        Err(FolioError::Malformed("page tree is not as written"))
    );
}

// REQ: FOLIO-REQ-181
#[test]
fn a_merge_past_8191_pages_groups_them_and_each_group_counts_its_pages() {
    let one = render(
        &part_doc("A", 0),
        &Fonts::std14(),
        &RenderOptions {
            tagged: false,
            ..RenderOptions::default()
        },
    );
    let n = 8200;
    let parts: Vec<MergePart<'_>> = (0..n)
        .map(|_| MergePart {
            title: "P",
            bytes: &one,
        })
        .collect();
    let m = merge_pdfs(&parts, &merge_opts()).unwrap();
    assert!(has(&m, "/Count 4096 >>"), "groups of 4096 pages");
    assert!(has(&m, &format!("/Count {n} >>")));
    assert!(has(&m, &format!("/Count {} >>", n - 2 * 4096)));
    // The result is a valid part (every node's count is checked) and a forged count is not.
    assert!(merge_one(&m).is_ok());
    assert_eq!(
        merge_one(&forge(&m, "/Count 4096 >>", "/Count 4095 >>")),
        Err(FolioError::Malformed("page count is not as written"))
    );
}

// REQ: FOLIO-REQ-180
#[test]
fn the_sum_of_the_parts_is_bounded_by_the_file_size_limit() {
    let b = three(&RenderOptions::default());
    let sum: usize = b[..2].iter().map(Vec::len).sum();
    let two = |limit: usize| {
        merge_pdfs(
            &parts(&b[..2], &TITLES),
            &MergeOptions {
                limits: Limits::default().with_max_file_bytes(limit),
                ..merge_opts()
            },
        )
    };
    // Each part fits alone; together they do not.
    assert!(b[0].len() < sum - 1 && b[1].len() < sum - 1);
    assert_eq!(two(sum - 1), Err(FolioError::Limit("input PDF size")));
    // At the limit the parts are read and merged.
    assert!(two(sum).is_ok());
}

// REQ: FOLIO-REQ-180
#[test]
fn the_merged_output_is_bounded_by_the_file_size_limit() {
    let b = three(&RenderOptions::default());
    let sum: usize = b[..2].iter().map(Vec::len).sum();
    let two = |limit: usize| {
        merge_pdfs(
            &parts(&b[..2], &TITLES),
            &MergeOptions {
                limits: Limits::default()
                    .with_max_file_bytes(limit)
                    .with_max_name_bytes(sum),
                info: Info {
                    keywords: Some("k".repeat(sum)),
                    ..merge_opts().info
                },
                ..merge_opts()
            },
        )
    };
    let full = two(usize::MAX).unwrap().len();
    // The keywords make the output larger than the parts: a limit that admits the parts but not
    // the output is refused at the output.
    assert!(full > sum);
    assert_eq!(two(sum).err(), Some(FolioError::Limit("output size")));
    assert_eq!(two(full).unwrap().len(), full);
}

// REQ: FOLIO-REQ-180
#[test]
fn part_title_length_and_part_count_are_limited() {
    let b = three(&RenderOptions::default());
    let max = Limits::default().max_name_bytes() * 8;
    let ok = "t".repeat(max);
    let long = "t".repeat(max + 1);
    let one = |title: &str| {
        merge_pdfs(
            &[MergePart {
                title,
                bytes: &b[0],
            }],
            &merge_opts(),
        )
    };
    assert!(one(&ok).is_ok());
    assert_eq!(one(&long), Err(FolioError::Limit("part title length")));
    // Parts: the count must stay below `max_zip_entries`.
    let many = |n: usize, entries: usize| {
        merge_pdfs(
            &vec![
                MergePart {
                    title: "P",
                    bytes: &b[0],
                };
                n
            ],
            &MergeOptions {
                limits: Limits::default().with_max_zip_entries(entries),
                ..merge_opts()
            },
        )
    };
    assert_eq!(many(4, 4), Err(FolioError::Limit("part count")));
    assert!(many(3, 4).is_ok());
}

// REQ: FOLIO-REQ-180
#[test]
fn a_chain_of_merges_stops_at_the_outline_depth_limit() {
    let mut cur = render(
        &part_doc("A", 0),
        &Fonts::std14(),
        &RenderOptions::default(),
    );
    let mut levels = 0;
    let err = loop {
        match merge_one(&cur) {
            Ok(next) => cur = next,
            Err(e) => break e,
        }
        levels += 1;
        assert!(levels < 300, "no limit reached");
    };
    assert_eq!(err, FolioError::Limit("outline depth"));
    // The part's own outline is two levels deep and each merge adds one; the 256-level cap
    // therefore allows 255 merges (a file of 256 levels) and refuses the 256th.
    assert_eq!(levels, 255);
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! F5.11 in DOCX: rule blocks, three-slot lines, fill-in blanks (inline and in cells) and pictures.

#![allow(
    clippy::cast_possible_wrap,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::similar_names,
    clippy::many_single_char_names,
    clippy::items_after_statements,
    clippy::needless_range_loop,
    clippy::unreadable_literal,
    clippy::panic,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines
)]

mod common;

use common::xml::{in_order, parse, El};
use common::{part, well_formed};
use tool_folio_codec::{sha256_hex, ZipArchive};
use tool_folio_core::{Emu, FolioError, Ink, Limits, EMU_PER_POINT};
use tool_folio_docx::{render_docx, render_docx_themed};
use tool_folio_ir::{
    Block, Body, Cell, CellValue, Document, FieldKind, Image, ImageFormat, Inline, Meta, PageSetup,
    Pagination, Para, Row, RowRole, RuleWeight, Section, Slots, Table,
};
use tool_folio_layout::Theme;

const PNG: &[u8] = include_bytes!("../../pdf/tests/data/gray16-trns.png");
const JPEG: &[u8] = include_bytes!("../../pdf/tests/data/rgb-baseline.jpg");
const PT: i64 = EMU_PER_POINT;

fn pts(n: i64) -> Emu {
    Emu::from_raw(n * PT)
}

fn page() -> PageSetup {
    PageSetup {
        width: pts(612),
        height: pts(792),
        margin: pts(72),
    }
}

fn doc(s: Section) -> Document {
    Document {
        meta: Meta {
            title: "T".into(),
            author: "A".into(),
            date: "2026-11-22".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![s]),
    }
}

fn para(inlines: Vec<Inline>) -> Block {
    Block::Para(Para {
        role: String::new(),
        inlines,
        pagination: Pagination::default(),
        align: None,
    })
}

fn txt(s: &str) -> Vec<Inline> {
    vec![Inline::Text(s.into())]
}

fn image(format: ImageFormat, data: &[u8]) -> Image {
    Image {
        alt_text: "A \"synthetic\" <image> & more".into(),
        decorative: false,
        format,
        data: data.to_vec(),
        width: None,
        height: None,
    }
}

fn body_of(bytes: &[u8]) -> El {
    parse(&part(bytes, "word/document.xml"))
}

// REQ: FOLIO-REQ-130
#[test]
fn a_rule_is_an_empty_paragraph_with_a_bottom_border_of_the_theme_weight_and_ink() {
    let theme = Theme::formal();
    for (weight, sz) in [
        (RuleWeight::Light, "2"),
        (RuleWeight::Medium, "4"),
        (RuleWeight::Heavy, "8"),
    ] {
        let mut s = Section::new(page(), vec![para(txt("x"))]);
        s.header = vec![Block::Rule(weight)];
        let b = render_docx_themed(
            &doc(s),
            &theme,
            &Limits::default(),
            tool_folio_codec::Level::Store,
        )
        .unwrap();
        let h = part(&b, "word/header1.xml");
        assert!(well_formed(&h));
        let root = parse(&h);
        let bottom = &root.find_all("w:bottom")[0];
        assert_eq!(bottom.attr("w:val"), Some("single"));
        assert_eq!(bottom.attr("w:sz"), Some(sz), "eighths of a point");
        assert_eq!(
            bottom.attr("w:color"),
            Some("000000"),
            "formal is black only"
        );
        let ppr = root.find_all("w:pPr")[0];
        assert!(in_order(
            &ppr.kid_names(),
            &["w:pBdr", "w:spacing", "w:rPr"]
        ));
    }
    // Without a theme the standard theme's weights and grey ink apply.
    let mut s = Section::new(page(), vec![para(txt("x"))]);
    s.footer = vec![Block::Rule(RuleWeight::Medium)];
    let b = render_docx(&doc(s), &Limits::default()).unwrap();
    let f = parse(&part(&b, "word/footer1.xml"));
    assert_eq!(f.find_all("w:bottom")[0].attr("w:color"), Some("808080"));
    assert_eq!(f.find_all("w:bottom")[0].attr("w:sz"), Some("4"));
}

fn slots(left: Vec<Inline>, centre: Vec<Inline>, right: Vec<Inline>) -> Block {
    Block::Slots(Slots {
        role: String::new(),
        left,
        centre,
        right,
    })
}

// REQ: FOLIO-REQ-130
#[test]
fn slots_are_one_paragraph_with_a_centre_and_a_right_tab_at_the_content_edges() {
    let mut s = Section::new(page(), vec![para(txt("x"))]);
    s.footer = vec![slots(
        txt("L"),
        vec![
            Inline::Text("Page ".into()),
            Inline::FieldRef(FieldKind::Page),
            Inline::Text(" of ".into()),
            Inline::FieldRef(FieldKind::NumPages),
        ],
        txt("R"),
    )];
    let b = render_docx(&doc(s), &Limits::default()).unwrap();
    let f = parse(&part(&b, "word/footer1.xml"));
    let tabs = f.find_all("w:tab");
    let stops: Vec<_> = tabs.iter().filter(|t| t.attr("w:val").is_some()).collect();
    assert_eq!(stops[0].attr("w:val"), Some("center"));
    assert_eq!(stops[0].attr("w:pos"), Some("4680"), "half of 9360 twips");
    assert_eq!(stops[1].attr("w:val"), Some("right"));
    assert_eq!(stops[1].attr("w:pos"), Some("9360"));
    let p = f.find_all("w:p")[0];
    let ppr = p.child("w:pPr").unwrap();
    assert!(in_order(&ppr.kid_names(), &["w:pStyle", "w:tabs"]));
    // L, tab, "Page ", PAGE, " of ", NUMPAGES, tab, R: two separators only.
    assert_eq!(
        p.kids.iter().filter(|k| k.child("w:tab").is_some()).count(),
        2
    );
    let xml = part(&b, "word/footer1.xml");
    assert!(xml.contains(" PAGE ") && xml.contains(" NUMPAGES "));
    // NUMPAGES asks Word to update fields; the document says so.
    assert!(part(&b, "word/settings.xml").contains("updateFields"));
}

// REQ: FOLIO-REQ-130
#[test]
fn slots_write_no_tab_that_nothing_follows_and_a_page_field_alone_in_the_right_slot_needs_no_update(
) {
    let mut s = Section::new(page(), vec![para(txt("x"))]);
    s.header = vec![slots(txt("only left"), vec![], vec![])];
    s.footer = vec![slots(
        vec![],
        vec![],
        vec![Inline::FieldRef(FieldKind::Page)],
    )];
    let b = render_docx(&doc(s), &Limits::default()).unwrap();
    let h = parse(&part(&b, "word/header1.xml"));
    assert_eq!(
        h.find_all("w:p")[0]
            .kids
            .iter()
            .filter(|k| k.child("w:tab").is_some())
            .count(),
        0
    );
    let f = parse(&part(&b, "word/footer1.xml"));
    assert_eq!(
        f.find_all("w:p")[0]
            .kids
            .iter()
            .filter(|k| k.child("w:tab").is_some())
            .count(),
        2,
        "to the right tab"
    );
    assert!(
        b.windows(11).all(|w| w != b"settings.xm"),
        "a PAGE field needs no updateFields"
    );
}

fn blank_width_twips(root: &El) -> Vec<i64> {
    // Each blank is one or two runs of non-breaking spaces; widths add up per paragraph / cell.
    let mut out = Vec::new();
    for p in root.find_all("w:p") {
        let mut total = 0_i64;
        for r in p.kids.iter().filter(|r| r.name == "w:r") {
            let Some(rpr) = r.child("w:rPr") else {
                continue;
            };
            if let Some(sp) = rpr.child("w:spacing") {
                let n = r
                    .child("w:t")
                    .unwrap()
                    .text
                    .chars()
                    .filter(|c| *c == '\u{a0}')
                    .count() as i64;
                total += n * sp.attr("w:val").unwrap().parse::<i64>().unwrap();
            }
        }
        if total > 0 {
            out.push(total);
        }
    }
    out
}

// REQ: FOLIO-REQ-130
#[test]
fn a_blank_is_underlined_squeezed_spaces_spaced_out_to_its_width_in_twips() {
    for width_pt in [1_i64, 40, 100, 200, 468, 720] {
        let b = render_docx(
            &doc(Section::new(
                page(),
                vec![para(vec![
                    Inline::Text("a".into()),
                    Inline::Blank(pts(width_pt)),
                    Inline::Text("b".into()),
                ])],
            )),
            &Limits::default(),
        )
        .unwrap();
        let root = body_of(&b);
        assert_eq!(blank_width_twips(&root), [width_pt * 20], "{width_pt} pt");
        let runs: Vec<&El> = root
            .find_all("w:r")
            .into_iter()
            .filter(|r| {
                r.child("w:rPr")
                    .and_then(|p| p.child("w:spacing"))
                    .is_some()
            })
            .collect();
        for r in &runs {
            let rpr = r.child("w:rPr").unwrap();
            assert!(
                in_order(&rpr.kid_names(), &["w:spacing", "w:w", "w:u"]),
                "schema order of run properties"
            );
            assert_eq!(rpr.child("w:w").unwrap().attr("w:val"), Some("1"));
            assert_eq!(rpr.child("w:u").unwrap().attr("w:val"), Some("single"));
        }
        assert!(runs.len() <= 2);
        let total_chars: usize = runs
            .iter()
            .map(|r| r.child("w:t").unwrap().text.chars().count())
            .sum();
        assert!((2..=65).contains(&total_chars));
    }
    // A width that is not a whole number of twips rounds to the nearest.
    let b = render_docx(
        &doc(Section::new(
            page(),
            vec![para(vec![Inline::Blank(Emu::from_raw(100 * PT + 300))])],
        )),
        &Limits::default(),
    )
    .unwrap();
    assert_eq!(blank_width_twips(&body_of(&b)), [2000]);
}

// REQ: FOLIO-REQ-130
#[test]
fn a_blank_in_a_table_cell_is_the_same_runs_in_the_cell_paragraph() {
    let cell = |value| Cell {
        value,
        span: 1,
        role: String::new(),
        align: None,
        indent: 0,
    };
    let table = Block::Table(Table {
        columns: 2,
        column_specs: Vec::new(),
        repeat_header_rows: 0,
        rows: vec![Row {
            cells: vec![
                cell(CellValue::Text("Date".into())),
                cell(CellValue::Blank(pts(90))),
            ],
            can_split: false,
            role: RowRole::Body,
        }],
        rules_from_col: None,
    });
    let b = render_docx(&doc(Section::new(page(), vec![table])), &Limits::default()).unwrap();
    let root = body_of(&b);
    let cells = root.find_all("w:tc");
    assert_eq!(blank_width_twips(cells[0]), Vec::<i64>::new());
    assert_eq!(blank_width_twips(cells[1]), [1800]);
    assert!(well_formed(&part(&b, "word/document.xml")));
}

// REQ: FOLIO-REQ-129
#[test]
fn a_png_is_a_media_part_with_a_relationship_a_content_type_and_an_inline_drawing_of_its_size() {
    let mut img = image(ImageFormat::Png, PNG);
    img.width = Some(pts(120));
    let b = render_docx(
        &doc(Section::new(page(), vec![Block::Image(img)])),
        &Limits::default(),
    )
    .unwrap();
    let z = ZipArchive::parse(&b, &Limits::default()).unwrap();
    let media = z.find("word/media/image1.png").unwrap();
    assert_eq!(z.read(media).unwrap(), PNG, "the file is stored as given");
    let ct = part(&b, "[Content_Types].xml");
    assert!(ct.contains("<Default Extension=\"png\" ContentType=\"image/png\"/>"));
    assert!(!ct.contains("jpeg"));
    let rels = part(&b, "word/_rels/document.xml.rels");
    assert!(
        rels.contains("Id=\"rIdI1\"")
            && rels.contains("relationships/image\" Target=\"media/image1.png\"")
    );
    let xml = part(&b, "word/document.xml");
    assert!(well_formed(&xml));
    let root = parse(&xml);
    let inline = root.find_all("wp:inline")[0];
    let ext = inline.child("wp:extent").unwrap();
    // The PNG is 8 by 4 pixels: 120 pt wide, so 60 pt tall, in EMU.
    assert_eq!(
        (ext.attr("cx"), ext.attr("cy")),
        (Some("1524000"), Some("762000"))
    );
    let xfrm_ext = root
        .find_all("a:ext")
        .into_iter()
        .find(|e| e.attr("cx").is_some())
        .unwrap();
    assert_eq!(
        (xfrm_ext.attr("cx"), xfrm_ext.attr("cy")),
        (Some("1524000"), Some("762000"))
    );
    let doc_pr = inline.child("wp:docPr").unwrap();
    assert_eq!(
        doc_pr.attr("descr"),
        Some("A \"synthetic\" <image> & more"),
        "alt text, unescaped by the reader"
    );
    assert_eq!(root.find_all("a:blip")[0].attr("r:embed"), Some("rIdI1"));
    assert!(in_order(
        &inline.kid_names(),
        &[
            "wp:extent",
            "wp:effectExtent",
            "wp:docPr",
            "wp:cNvGraphicFramePr",
            "a:graphic"
        ]
    ));
}

// REQ: FOLIO-REQ-129
#[test]
fn equal_images_share_one_part_distinct_ones_are_numbered_in_order_of_first_use() {
    let a = || Block::Image(image(ImageFormat::Png, PNG));
    let j = || Block::Image(image(ImageFormat::Jpeg, JPEG));
    let b = render_docx(
        &doc(Section::new(page(), vec![a(), j(), a(), j()])),
        &Limits::default(),
    )
    .unwrap();
    let z = ZipArchive::parse(&b, &Limits::default()).unwrap();
    let names: Vec<&str> = z
        .entries()
        .iter()
        .map(tool_folio_codec::ZipEntry::name)
        .filter(|n| n.starts_with("word/media/"))
        .collect();
    assert_eq!(names, ["word/media/image1.png", "word/media/image2.jpeg"]);
    let root = body_of(&b);
    let ids: Vec<&str> = root
        .find_all("a:blip")
        .iter()
        .map(|e| e.attr("r:embed").unwrap())
        .collect();
    assert_eq!(ids, ["rIdI1", "rIdI2", "rIdI1", "rIdI2"]);
    let drawing_ids: Vec<&str> = root
        .find_all("wp:docPr")
        .iter()
        .map(|e| e.attr("id").unwrap())
        .collect();
    assert_eq!(drawing_ids, ["1", "2", "3", "4"], "drawing ids are unique");
    let ct = part(&b, "[Content_Types].xml");
    assert!(ct.contains("Extension=\"png\"") && ct.contains("Extension=\"jpeg\""));
    // Deterministic: the same document gives the same bytes.
    let again = render_docx(
        &doc(Section::new(page(), vec![a(), j(), a(), j()])),
        &Limits::default(),
    )
    .unwrap();
    assert_eq!(sha256_hex(&b), sha256_hex(&again));
}

// REQ: FOLIO-REQ-129
#[test]
fn an_image_is_scaled_down_to_the_content_box_and_never_enlarged() {
    // Natural size of the 32 by 16 JPEG is far below the page; a width of 1000 pt is fitted.
    let mut wide = image(ImageFormat::Jpeg, JPEG);
    wide.width = Some(pts(1000));
    wide.height = Some(pts(500));
    let mut tall = image(ImageFormat::Jpeg, JPEG);
    tall.width = Some(pts(100));
    tall.height = Some(pts(2000));
    let natural = image(ImageFormat::Jpeg, JPEG);
    let b = render_docx(
        &doc(Section::new(
            page(),
            vec![
                Block::Image(wide),
                Block::Image(tall),
                Block::Image(natural),
            ],
        )),
        &Limits::default(),
    )
    .unwrap();
    let root = body_of(&b);
    let sizes: Vec<(i64, i64)> = root
        .find_all("wp:extent")
        .iter()
        .map(|e| {
            (
                e.attr("cx").unwrap().parse().unwrap(),
                e.attr("cy").unwrap().parse().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        sizes[0],
        (468 * PT, 234 * PT),
        "scaled to the content width, aspect kept"
    );
    assert_eq!(
        sizes[1],
        (411_480, 648 * PT),
        "scaled to the content height, aspect kept"
    );
    assert_eq!(
        sizes[2],
        (32 * 9525, 16 * 9525),
        "natural size (96 per inch) is not enlarged"
    );
}

// REQ: FOLIO-REQ-129
#[test]
fn a_decorative_image_has_empty_alt_text_and_the_decorative_mark_and_an_image_in_a_header_is_refused(
) {
    let mut deco = image(ImageFormat::Png, PNG);
    deco.decorative = true;
    deco.alt_text = String::new();
    let b = render_docx(
        &doc(Section::new(page(), vec![Block::Image(deco.clone())])),
        &Limits::default(),
    )
    .unwrap();
    let xml = part(&b, "word/document.xml");
    assert!(xml.contains("descr=\"\"") && xml.contains("decorative"));
    assert!(well_formed(&xml));
    let mut s = Section::new(page(), vec![para(txt("x"))]);
    s.header = vec![Block::Image(deco)];
    assert_eq!(
        render_docx(&doc(s), &Limits::default()),
        Err(FolioError::Unsupported("images in headers and footers"))
    );
    // A file that is not what it says is refused before anything is written.
    let bad = image(ImageFormat::Png, JPEG);
    assert!(render_docx(
        &doc(Section::new(page(), vec![Block::Image(bad)])),
        &Limits::default()
    )
    .is_err());
}

// REQ: FOLIO-REQ-133
#[test]
fn a_document_without_images_writes_no_drawing_namespace_content_type_or_relationship() {
    let b = render_docx(
        &doc(Section::new(page(), vec![para(txt("plain"))])),
        &Limits::default(),
    )
    .unwrap();
    for (name, needle) in [
        ("word/document.xml", "wp:"),
        ("[Content_Types].xml", "image/"),
        ("word/_rels/document.xml.rels", "relationships/image"),
    ] {
        assert!(!part(&b, name).contains(needle), "{name}");
    }
    let z = ZipArchive::parse(&b, &Limits::default()).unwrap();
    assert!(z
        .entries()
        .iter()
        .all(|e| !e.name().starts_with("word/media")));
    let _ = Ink::Gray(0);
}

// REQ: FOLIO-REQ-129
#[test]
fn dedup_is_by_content_two_files_of_one_length_are_two_parts() {
    // Same length, one byte different inside the entropy-coded data (not a marker byte).
    let mut other = JPEG.to_vec();
    let at = (0..other.len())
        .rev()
        .skip(40)
        .find(|i| other[*i] != 0xFF && other[*i + 1] != 0xFF && other[*i - 1] != 0xFF)
        .unwrap();
    other[at] ^= 1;
    assert_eq!(other.len(), JPEG.len());
    assert_ne!(other.as_slice(), JPEG);
    let a = Block::Image(image(ImageFormat::Jpeg, JPEG));
    let b = Block::Image(image(ImageFormat::Jpeg, &other));
    let bytes = render_docx(
        &doc(Section::new(page(), vec![a.clone(), b, a])),
        &Limits::default(),
    )
    .unwrap();
    let z = ZipArchive::parse(&bytes, &Limits::default()).unwrap();
    let names: Vec<&str> = z
        .entries()
        .iter()
        .map(tool_folio_codec::ZipEntry::name)
        .filter(|n| n.starts_with("word/media/"))
        .collect();
    assert_eq!(names, ["word/media/image1.jpeg", "word/media/image2.jpeg"]);
    let ids: Vec<String> = body_of(&bytes)
        .find_all("a:blip")
        .iter()
        .map(|e| e.attr("r:embed").unwrap().to_string())
        .collect();
    assert_eq!(ids, ["rIdI1", "rIdI2", "rIdI1"]);
}

// REQ: FOLIO-REQ-129
#[test]
fn a_decorative_image_has_an_empty_descr_even_when_it_has_alt_text() {
    let mut deco = image(ImageFormat::Png, PNG);
    deco.decorative = true;
    assert!(!deco.alt_text.is_empty());
    let b = render_docx(
        &doc(Section::new(page(), vec![Block::Image(deco)])),
        &Limits::default(),
    )
    .unwrap();
    let xml = part(&b, "word/document.xml");
    assert_eq!(xml.matches("descr=\"\"").count(), 2, "docPr and cNvPr");
    assert!(!xml.contains("synthetic"), "the alt text is not written");
}

// REQ: FOLIO-REQ-129
#[test]
fn alt_text_with_tab_newline_and_carriage_return_is_written_as_character_references() {
    let mut img = image(ImageFormat::Png, PNG);
    img.alt_text = "a\tb\nc\rd & \"e\"".into();
    let b = render_docx(
        &doc(Section::new(page(), vec![Block::Image(img)])),
        &Limits::default(),
    )
    .unwrap();
    let xml = part(&b, "word/document.xml");
    assert_eq!(
        xml.matches("descr=\"a&#9;b&#10;c&#13;d &amp; &quot;e&quot;\"")
            .count(),
        2
    );
    assert!(well_formed(&xml));
}

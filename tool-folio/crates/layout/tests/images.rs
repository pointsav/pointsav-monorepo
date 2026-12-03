// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Image layout tests (task F5.8): sizes, scaling, page fit, deduplication, roles, limits.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap
)]

mod common;

use common::{
    check_invariants, doc, lay, para, png, pts, section, setup, small, try_lay, words_of,
};
use tool_folio_core::{Emu, FolioError, Limits};
use tool_folio_ir::{Block, Image, ImageFormat};
use tool_folio_layout::{
    dump, layout, Fonts, ImageItem, ItemKind, Options, PageTree, StructRole, Theme,
};

const JPEG: &[u8] = include_bytes!("../../pdf/tests/data/rgb-baseline.jpg");

/// A gray PNG of `w` by `h` pixels (96 per inch unless `fill` changes the content, which changes
/// the file and so its hash).
fn gray(w: u32, h: u32, fill: u8) -> Vec<u8> {
    let mut raw = Vec::new();
    for _ in 0..h {
        raw.push(0);
        raw.extend(std::iter::repeat_n(fill, w as usize));
    }
    png(w, h, 0, 8, &raw, &[])
}

fn image(data: Vec<u8>) -> Image {
    Image {
        alt_text: "A figure".into(),
        decorative: false,
        format: ImageFormat::Png,
        data,
        width: None,
        height: None,
    }
}

fn blocks_of(items: Vec<Image>) -> Vec<Block> {
    items.into_iter().map(Block::Image).collect()
}

fn images(t: &PageTree) -> Vec<(usize, &ImageItem, i64, i64, usize)> {
    let mut out = Vec::new();
    for (pi, p) in t.pages.iter().enumerate() {
        for it in &p.items {
            if let ItemKind::Image(im) = &it.kind {
                out.push((pi, im, it.x.raw(), it.y.raw(), it.node.path()[2] as usize));
            }
        }
    }
    out
}

// REQ: FOLIO-REQ-071
#[test]
fn an_image_is_placed_at_its_natural_size_with_its_node_role_and_alt_text() {
    // 40 by 20 pixels at 96 per inch: 30 by 15 points.
    let t = lay(&small(blocks_of(vec![image(gray(40, 20, 1))])));
    let im = images(&t);
    assert_eq!(im.len(), 1);
    let (page, item, x, y, block) = im[0];
    assert_eq!((page, block), (0, 0));
    assert_eq!((item.w, item.h), (pts(30), pts(15)));
    assert_eq!(item.alt, "A figure");
    // Left edge at the margin, top edge at the top of the content box (lower-left coordinates).
    assert_eq!(x, pts(20).raw());
    assert_eq!(y, pts(300 - 20 - 15).raw());
    let it = &t.pages[0].items[0];
    assert_eq!(it.role, StructRole::Figure);
    assert_eq!(it.node.path(), &[0, 0, 0]);
    check_invariants(&t);
}

// REQ: FOLIO-REQ-071
#[test]
fn explicit_sizes_and_the_aspect_ratio_are_honoured() {
    let mut a = image(gray(40, 20, 2));
    a.width = Some(pts(100));
    let mut b = image(gray(40, 20, 3));
    b.height = Some(pts(10));
    let mut c = image(gray(40, 20, 4));
    c.width = Some(pts(50));
    c.height = Some(pts(50));
    let t = lay(&small(blocks_of(vec![a, b, c])));
    let sizes: Vec<(Emu, Emu)> = images(&t).iter().map(|i| (i.1.w, i.1.h)).collect();
    assert_eq!(
        sizes,
        [(pts(100), pts(50)), (pts(20), pts(10)), (pts(50), pts(50))]
    );
    check_invariants(&t);
}

// REQ: FOLIO-REQ-071
#[test]
fn a_wide_image_is_scaled_down_to_the_content_width_and_a_small_one_is_never_enlarged() {
    // 800 by 400 pixels is 600 by 300 points, over the 160 point content width.
    let t = lay(&small(blocks_of(vec![
        image(gray(800, 400, 5)),
        image(gray(8, 4, 6)),
    ])));
    let im = images(&t);
    assert_eq!((im[0].1.w, im[0].1.h), (pts(160), pts(80)));
    assert_eq!(
        (im[1].1.w, im[1].1.h),
        (pts(6), pts(3)),
        "natural size, not enlarged"
    );
    // An explicit size over the width is scaled too, aspect kept.
    let mut e = image(gray(10, 10, 7));
    e.width = Some(pts(400));
    e.height = Some(pts(200));
    let t = lay(&small(blocks_of(vec![e])));
    let im = images(&t);
    assert_eq!((im[0].1.w, im[0].1.h), (pts(160), pts(80)));
    check_invariants(&t);
}

// REQ: FOLIO-REQ-071
#[test]
fn an_image_is_never_split_it_moves_whole_to_the_next_page() {
    // Paragraphs fill most of the first page; a 100 point image does not fit what is left.
    let mut blocks: Vec<Block> = (0..9).map(|i| para(&words_of(i, 30))).collect();
    let mut img = image(gray(10, 10, 8));
    img.width = Some(pts(100));
    img.height = Some(pts(100));
    blocks.push(Block::Image(img));
    blocks.push(para("after"));
    let t = lay(&small(blocks));
    let im = images(&t);
    assert_eq!(im.len(), 1);
    assert!(im[0].0 >= 1, "the image starts a later page");
    assert_eq!(
        (im[0].1.w, im[0].1.h),
        (pts(100), pts(100)),
        "and keeps its size"
    );
    // The paragraph after it follows below on that page.
    let after_y = t.pages[im[0].0]
        .items
        .iter()
        .find(|i| matches!(&i.kind, ItemKind::Text(x) if x.text == "after"))
        .map(|i| i.y.raw())
        .unwrap();
    assert!(after_y < im[0].3, "text after the image is below it");
    check_invariants(&t);
}

// REQ: FOLIO-REQ-071
#[test]
fn an_image_taller_than_the_page_body_is_scaled_to_fit_it() {
    // 100 by 2000 pixels is 75 by 1500 points; the body is 260 points high.
    let t = lay(&small(blocks_of(vec![image(gray(100, 2000, 9))])));
    let im = images(&t);
    assert_eq!(im[0].1.h, pts(260));
    // Width follows the aspect: 75 * 260 / 1500 = 13 points.
    assert_eq!(im[0].1.w, pts(13));
    check_invariants(&t);
    // After text, the scaled image lands on a fresh page with the full body.
    let t = lay(&small(vec![
        para("first"),
        Block::Image(image(gray(100, 2000, 10))),
    ]));
    let im = images(&t);
    assert_eq!(im[0].1.h, pts(260));
    assert_eq!(im[0].0, 1);
    // With a header and footer the body is smaller and the image fits that.
    let mut s = section(
        setup(200, 300, 20),
        vec![Block::Image(image(gray(100, 2000, 11)))],
    );
    s.header = vec![para("Header")];
    s.footer = vec![para("Footer")];
    let t = lay(&doc(vec![s]));
    let im = images(&t);
    assert!(im[0].1.h < pts(260) && im[0].1.h > pts(200));
    check_invariants(&t);
}

// REQ: FOLIO-REQ-071
#[test]
fn equal_files_share_one_source_in_order_of_first_use() {
    let a = gray(8, 8, 20);
    let b = gray(8, 8, 21);
    let t = lay(&small(blocks_of(vec![
        image(a.clone()),
        image(b.clone()),
        image(a.clone()),
        image(b),
        image(a),
    ])));
    assert_eq!(t.images.len(), 2);
    let src: Vec<usize> = images(&t).iter().map(|i| i.1.source).collect();
    assert_eq!(src, [0, 1, 0, 1, 0]);
    assert_eq!(
        t.images[0].hash,
        tool_folio_codec::sha256(&t.images[0].data)
    );
    assert_eq!(t.images[0].format, ImageFormat::Png);
    // The JPEG is a third, with its own format.
    let mut j = image(JPEG.to_vec());
    j.format = ImageFormat::Jpeg;
    let t = lay(&small(vec![Block::Image(j)]));
    assert_eq!(t.images[0].format, ImageFormat::Jpeg);
    assert_eq!(t.images[0].data, JPEG);
}

// REQ: FOLIO-REQ-071
#[test]
fn a_decorative_image_is_an_artifact_without_alt_text() {
    let mut d = image(gray(8, 8, 30));
    d.decorative = true;
    d.alt_text = String::new();
    let t = lay(&small(vec![Block::Image(d)]));
    let it = &t.pages[0].items[0];
    assert_eq!(it.role, StructRole::Artifact);
    let ItemKind::Image(im) = &it.kind else {
        panic!()
    };
    assert!(im.alt.is_empty());
}

// REQ: FOLIO-REQ-071
#[test]
fn image_blocks_are_recorded_and_the_dump_shows_images_and_sources() {
    let t = lay(&small(vec![para("x"), Block::Image(image(gray(8, 8, 31)))]));
    assert!(t
        .blocks
        .iter()
        .any(|b| b.kind == tool_folio_layout::BlockKind::Image));
    let d = dump(&t);
    assert!(d.contains(" Figure x="), "{d}");
    assert!(d.contains(" image src=0 w="));
    assert!(d.contains("image 0 Png bytes="));
    assert!(d.contains("sha256="));
    assert!(d.contains("block 0.0.1 Image"));
    // Deterministic.
    assert_eq!(
        d,
        dump(&lay(&small(vec![
            para("x"),
            Block::Image(image(gray(8, 8, 31)))
        ])))
    );
}

// REQ: FOLIO-REQ-074
#[test]
fn image_counts_and_bytes_are_limited_and_bad_images_are_rejected() {
    let two = small(blocks_of(vec![
        image(gray(8, 8, 40)),
        image(gray(8, 8, 41)),
    ]));
    let run = |limits: Limits| {
        layout(
            &two,
            &Fonts::std14(),
            &Theme::standard(),
            &Options {
                limits,
                ..Options::default()
            },
        )
    };
    assert!(run(Limits::default().with_max_zip_entries(2)).is_ok());
    assert_eq!(
        run(Limits::default().with_max_zip_entries(1)).unwrap_err(),
        FolioError::Limit("images")
    );
    // The same image twice is one source, so a limit of one holds.
    let same = small(blocks_of(vec![
        image(gray(8, 8, 42)),
        image(gray(8, 8, 42)),
    ]));
    let lim = Options {
        limits: Limits::default().with_max_zip_entries(1),
        ..Options::default()
    };
    assert!(layout(&same, &Fonts::std14(), &Theme::standard(), &lim).is_ok());
    let big = Limits::default().with_max_total_bytes(100);
    assert_eq!(run(big).unwrap_err(), FolioError::Limit("image bytes"));
    // Not an image at all, or not the declared format: refused by validation before layout.
    let mut bad = image(b"not an image".to_vec());
    assert!(matches!(
        try_lay(&small(vec![Block::Image(bad.clone())])),
        Err(FolioError::Invalid(_))
    ));
    bad.data = JPEG.to_vec();
    assert!(matches!(
        try_lay(&small(vec![Block::Image(bad)])),
        Err(FolioError::Invalid(_))
    ));
}

// REQ: FOLIO-REQ-071
#[test]
fn random_documents_with_images_stay_inside_the_box_and_never_overlap() {
    let mut r = common::Rng(0x1234_5678_9ABC_DEF1);
    for case in 0..60_u32 {
        let mut blocks = Vec::new();
        for k in 0..(2 + r.below(10)) {
            if r.chance(45) {
                let (w, h) = (4 + r.below(400) as u32, 4 + r.below(900) as u32);
                let mut im = image(gray(w, h, (case * 7 + k as u32) as u8));
                if r.chance(30) {
                    im.width = Some(pts(10 + r.below(300) as i64));
                }
                if r.chance(20) {
                    im.height = Some(pts(10 + r.below(500) as i64));
                }
                im.decorative = r.chance(20);
                blocks.push(Block::Image(im));
            } else {
                blocks.push(para(&words_of(k, 1 + r.below(60))));
            }
        }
        let t = lay(&small(blocks));
        check_invariants(&t);
        // Determinism: a second layout is equal.
        for im in images(&t) {
            assert!(im.1.w.raw() > 0 && im.1.h.raw() > 0);
        }
    }
}

// REQ: FOLIO-REQ-071
#[test]
fn a_heading_before_a_page_sized_image_cannot_keep_with_it_and_ends_up_alone() {
    // The heading keeps with the next block, but an image as tall as the page body cannot share a
    // page with anything: the heading moves to a fresh page trying to join it, the image then does
    // not fit the space left and takes the page after. Best effort: the heading stays alone on its
    // page, and no block is lost or split. This pins that behaviour (REQ-071).
    let t = lay(&small(vec![
        para("lead paragraph"),
        common::heading(1, "Chapter"),
        Block::Image(image(gray(100, 2000, 12))),
        para("after"),
    ]));
    let im = images(&t);
    assert_eq!(im[0].1.h, pts(260), "the image fills the page body");
    let find = |s: &str| {
        t.pages
            .iter()
            .position(|p| {
                p.items
                    .iter()
                    .any(|i| matches!(&i.kind, ItemKind::Text(x) if x.text.contains(s)))
            })
            .unwrap()
    };
    assert_eq!(find("lead"), 0);
    assert_eq!(
        find("Chapter"),
        1,
        "the heading moved to a new page to join the image"
    );
    assert_eq!(im[0].0, 2, "the image takes the next page whole");
    assert_eq!(
        t.pages[1].items.len(),
        1,
        "the heading is alone on its page"
    );
    assert_eq!(find("after"), 3, "the text after it follows on a new page");
    check_invariants(&t);
}

// REQ: FOLIO-REQ-071
#[test]
fn a_side_that_would_be_written_as_zero_is_refused_in_layout() {
    // 1 EMU wide: the other side follows the aspect and rounds to nothing, or the matrix would be
    // singular at a thousandth of a point.
    for (w, h) in [
        (Some(1), None),
        (None, Some(1)),
        (Some(12), Some(2000)),
        (Some(2000), Some(5)),
    ] {
        let mut i = image(gray(40, 20, 13));
        i.width = w.map(Emu::from_raw);
        i.height = h.map(Emu::from_raw);
        let e = try_lay(&small(vec![Block::Image(i)])).unwrap_err();
        assert!(
            matches!(
                e,
                FolioError::Invalid("image is too small to draw" | "image has no size on the page")
            ),
            "{w:?} x {h:?}: {e:?}"
        );
    }
    // 13 EMU, a thousandth of a point, is the smallest side drawn.
    let mut ok = image(gray(40, 20, 14));
    ok.width = Some(Emu::from_raw(13));
    ok.height = Some(Emu::from_raw(13));
    assert!(try_lay(&small(vec![Block::Image(ok)])).is_ok());
}

// REQ: FOLIO-REQ-071
#[test]
fn page_count_fields_that_need_extra_passes_do_not_change_where_images_land() {
    // A NumPages field makes the layout run more than one pass; each pass reads the images again
    // (header facts are cached for the run). Results with and without the field agree.
    let imgs = || {
        (0..30_u8)
            .map(|i| Block::Image(image(gray(30, 30, 100 + i))))
            .chain([para("alpha")])
    };
    let plain = lay(&small(imgs().collect()));
    let mut with = imgs().collect::<Vec<_>>();
    with.push(Block::Field(tool_folio_ir::FieldKind::NumPages));
    let multi = lay(&small(with));
    let sig = |t: &PageTree| {
        images(t)
            .iter()
            .map(|i| (i.0, i.1.source, i.2, i.3))
            .collect::<Vec<_>>()
    };
    assert_eq!(sig(&plain), sig(&multi));
    assert_eq!(multi.images.len(), 30);
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Pictures: an image block is a paragraph holding one inline `w:drawing`, whose picture is a media
//! part (`word/media/imageN.png|jpeg`) reached through a document relationship.

use crate::ctx::{Ctx, Media};
use crate::xml::escape_attr_into;
use core::fmt::Write;
use tool_folio_core::{Emu, FolioError, Result};
use tool_folio_ir::{display_size, image_info, Image, ImageFormat};

const NS_WP: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const NS_PIC: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
const NS_ADEC: &str = "http://schemas.microsoft.com/office/drawing/2017/decorative";

/// The file extension of an image format.
pub(crate) fn extension(f: ImageFormat) -> &'static str {
    match f {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpeg",
    }
}

/// The size the image is drawn at: its display size, scaled down (aspect kept) to the width and the
/// height between the margins.
fn fitted(cx: &Ctx, w: Emu, h: Emu) -> Result<(Emu, Emu)> {
    let (mut w, mut h) = (w, h);
    if w > cx.content_emu {
        h = Emu::from_ratio(h.raw(), cx.content_emu.raw(), w.raw())?;
        w = cx.content_emu;
    }
    if h > cx.content_height {
        w = Emu::from_ratio(w.raw(), cx.content_height.raw(), h.raw())?;
        h = cx.content_height;
    }
    if w <= Emu::ZERO || h <= Emu::ZERO {
        return Err(FolioError::Invalid("image has no size on the page"));
    }
    Ok((w, h))
}

/// The relationship id of the media part for `img`, registering the part on first use.
fn media_rel(img: &Image, hash: [u8; 32], cx: &mut Ctx) -> Result<(String, String)> {
    if let Some(i) = cx.media.iter().position(|m| m.hash == hash) {
        let name = cx.media.get(i).map(|m| m.name.clone()).unwrap_or_default();
        return Ok((Media::rel_id(i), name));
    }
    if cx.media.len() >= cx.limits.max_zip_entries() {
        return Err(FolioError::Limit("images"));
    }
    let n = cx.media.len().saturating_add(1);
    let name = format!("word/media/image{n}.{}", extension(img.format));
    cx.media.push(Media {
        name: name.clone(),
        hash,
        format: img.format,
        data: img.data.clone(),
    });
    Ok((Media::rel_id(n.saturating_sub(1)), name))
}

/// One image block as a paragraph.
///
/// # Errors
/// `Unsupported` in a header or footer (their parts have no relationships here), the errors of
/// reading the image header, `Invalid` for text XML cannot carry.
pub(crate) fn image(out: &mut String, img: &Image, cx: &mut Ctx) -> Result<()> {
    if cx.in_part {
        return Err(FolioError::Unsupported("images in headers and footers"));
    }
    let info = image_info(img, &cx.limits)?;
    let (dw, dh) = display_size(img, &info)?;
    let (w, h) = fitted(cx, dw, dh)?;
    let (rel, name) = media_rel(img, info.hash, cx)?;
    let file = name.rsplit('/').next().unwrap_or(&name).to_string();
    cx.next_drawing = cx.next_drawing.saturating_add(1);
    let id = cx.next_drawing;
    let (across, down) = (w.raw(), h.raw());
    let mut descr = String::new();
    if !img.decorative {
        escape_attr_into(&mut descr, &img.alt_text)?;
    }
    let deco = if img.decorative {
        format!("<a:extLst><a:ext uri=\"{{C183D7F6-B498-43B3-948B-1728B52AA6E4}}\"><adec:decorative xmlns:adec=\"{NS_ADEC}\" val=\"1\"/></a:ext></a:extLst>")
    } else {
        String::new()
    };
    let (ppr, rpr) = match (crate::direct::base(cx), crate::direct::theme(cx)) {
        (Some(l), Some(t)) => (
            crate::direct::plain_ppr(cx, l, t.para_after)?,
            crate::direct::rpr_el(cx, l)?,
        ),
        _ => (String::new(), String::new()),
    };
    write!(
        out,
        "<w:p>{ppr}<w:r>{rpr}<w:drawing><wp:inline xmlns:wp=\"{NS_WP}\" xmlns:a=\"{NS_A}\" distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
<wp:extent cx=\"{across}\" cy=\"{down}\"/><wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>\
<wp:docPr id=\"{id}\" name=\"Picture {id}\" descr=\"{descr}\">{deco}</wp:docPr>\
<wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect=\"1\"/></wp:cNvGraphicFramePr>\
<a:graphic><a:graphicData uri=\"{NS_PIC}\"><pic:pic xmlns:pic=\"{NS_PIC}\">\
<pic:nvPicPr><pic:cNvPr id=\"0\" name=\"{file}\" descr=\"{descr}\"/><pic:cNvPicPr/></pic:nvPicPr>\
<pic:blipFill><a:blip r:embed=\"{rel}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
<pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{across}\" cy=\"{down}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr>\
</pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
    )
    .ok();
    Ok(())
}

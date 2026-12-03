// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Facts about an [`Image`] read from its header, and the display-size rule shared by every
//! backend.

use crate::model::{Image, ImageFormat};
use tool_folio_codec::{jpeg_end, parse_jpeg_header, parse_png_info, sha256};
use tool_folio_core::{Emu, FolioError, Limits, Result, EMU_PER_INCH};

/// EMU per pixel at 96 pixels per inch is the default density.
const DEFAULT_DPI: i64 = 96;

/// EMU in a metre divided by 100: `EMU_PER_INCH / 0.0254 = 36000000`, so pixels per metre `ppm`
/// give `36000000 / ppm` EMU per pixel.
const EMU_PER_METRE_NUM: i64 = 36_000_000;

/// EMU per centimetre.
const EMU_PER_CM: i64 = 360_000;

/// What the header of an image file says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageInfo {
    /// Width in pixels.
    pub width_px: u32,
    /// Height in pixels.
    pub height_px: u32,
    /// Width at the file's own density.
    pub natural_width: Emu,
    /// Height at the file's own density.
    pub natural_height: Emu,
    /// SHA-256 of the file bytes (identifies the image; equal files share one PDF object).
    pub hash: [u8; 32],
}

fn map_codec(e: FolioError) -> FolioError {
    match e {
        FolioError::Malformed(_) => FolioError::Invalid("image data is malformed"),
        other => other,
    }
}

/// Read the header of an image and compute its natural size.
///
/// # Errors
/// `Invalid` when the bytes are not the declared format or are malformed; `Unsupported` for an
/// interlaced PNG, a JPEG frame type or sample precision outside baseline and progressive 8-bit,
/// or a JPEG component count other than 1, 3 and 4; `Limit` over the pixel limit.
pub fn image_info(img: &Image, limits: &Limits) -> Result<ImageInfo> {
    let png = img.data.starts_with(&[0x89, b'P', b'N', b'G']);
    let jpeg = img.data.starts_with(&[0xFF, 0xD8, 0xFF]);
    let declared = match img.format {
        ImageFormat::Png => png,
        ImageFormat::Jpeg => jpeg,
    };
    if !declared {
        return Err(FolioError::Invalid(if png || jpeg {
            "image data does not match its declared format"
        } else {
            "image data is not a PNG or a JPEG file"
        }));
    }
    let (w, h, per) = match img.format {
        ImageFormat::Png => {
            let p = parse_png_info(&img.data, limits).map_err(map_codec)?;
            let per = p
                .phys
                .map(|(x, y)| (EMU_PER_METRE_NUM, i64::from(x), i64::from(y)));
            (p.width, p.height, per)
        }
        ImageFormat::Jpeg => {
            let j = parse_jpeg_header(&img.data, limits).map_err(map_codec)?;
            jpeg_end(&img.data).map_err(map_codec)?;
            if j.precision() != 8 {
                return Err(FolioError::Unsupported("jpeg sample precision"));
            }
            let per = match j.jfif_density() {
                Some((1, x, y)) => Some((EMU_PER_INCH, i64::from(x), i64::from(y))),
                Some((2, x, y)) => Some((EMU_PER_CM, i64::from(x), i64::from(y))),
                _ => None,
            };
            (j.width(), j.height(), per)
        }
    };
    let (natural_width, natural_height) = natural_size(w, h, per)?;
    Ok(ImageInfo {
        width_px: w,
        height_px: h,
        natural_width,
        natural_height,
        hash: sha256(&img.data),
    })
}

/// The natural size of `w` by `h` pixels at the density `per` (EMU per unit, then pixels per
/// unit in x and y). A missing or zero density, and one so high that a side rounds to nothing,
/// give the default 96 pixels per inch instead.
fn natural_size(w: u32, h: u32, per: Option<(i64, i64, i64)>) -> Result<(Emu, Emu)> {
    let by = |(unit, dx, dy): (i64, i64, i64)| -> Result<(Emu, Emu)> {
        Ok((
            Emu::from_ratio(i64::from(w), unit, dx)?,
            Emu::from_ratio(i64::from(h), unit, dy)?,
        ))
    };
    let default = (EMU_PER_INCH, DEFAULT_DPI, DEFAULT_DPI);
    let stated = per.filter(|(_, x, y)| *x > 0 && *y > 0).unwrap_or(default);
    let size = by(stated)?;
    if size.0 > Emu::ZERO && size.1 > Emu::ZERO {
        Ok(size)
    } else {
        by(default)
    }
}

/// The size an image is shown at before layout fits it to a page: both sides when both are given;
/// when one is, the other from the aspect ratio of the pixels (as the natural size has it); else
/// the natural size. With both sides given the file's own size is not consulted. A density so
/// high that a side of the natural size rounds to zero is replaced by 96 pixels per inch when the
/// size is read ([`image_info`]).
///
/// # Errors
/// `Limit` on length overflow, `Invalid` when the natural size is zero.
pub fn display_size(img: &Image, info: &ImageInfo) -> Result<(Emu, Emu)> {
    let (nw, nh) = (info.natural_width, info.natural_height);
    if let (Some(w), Some(h)) = (img.width, img.height) {
        return Ok((w, h));
    }
    if nw <= Emu::ZERO || nh <= Emu::ZERO {
        return Err(FolioError::Invalid("image has no natural size"));
    }
    Ok(match (img.width, img.height) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, Emu::from_ratio(nh.raw(), w.raw(), nw.raw())?),
        (None, Some(h)) => (Emu::from_ratio(nw.raw(), h.raw(), nh.raw())?, h),
        (None, None) => (nw, nh),
    })
}

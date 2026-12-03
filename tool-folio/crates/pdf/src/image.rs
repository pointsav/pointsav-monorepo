// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Image XObjects: JPEG passed through as `DCTDecode`, PNG as `FlateDecode`.
//!
//! - JPEG (baseline or progressive, 8-bit, 1, 3 or 4 components) is embedded unchanged. A CMYK
//!   file with an Adobe marker gets `/Decode [1 0 1 0 1 0 1 0]` (Adobe CMYK is stored inverted).
//! - A PNG without alpha is embedded without decoding its pixels: the original zlib stream
//!   (checked by a full decode first) with PNG predictors (`/Predictor 15`), so a compressed
//!   file stays compressed. Palette images become `/Indexed`, a gray or RGB colour key becomes
//!   `/Mask`, 16-bit samples keep `/BitsPerComponent 16`.
//! - A PNG with alpha (gray+alpha, RGBA, or a palette with `tRNS`) is decoded; the colour
//!   plane (DeviceGray or DeviceRGB, 8 bit; 16-bit samples keep their high byte, the codec's
//!   rule) and a separate 8-bit DeviceGray `/SMask` are written as zlib streams: deflated at
//!   `Level::Default` when the document was asked to compress images, otherwise made of stored
//!   (uncompressed) blocks, so such images are large.
//! - 16-bit gray or RGB PNG with a `tRNS` colour key also takes the alpha route: PDF readers
//!   compare a `/Mask` key against the high byte only, so a keyed pixel would stay opaque.
//! - The alpha route is bounded before any pixel is decoded: the expanded colour and alpha
//!   planes of one image may not exceed `max_entry_bytes / 16` (`Limit("image expanded size")`),
//!   worked out from the header alone, so a small file that claims a huge canvas is refused at once.
//! - Colour is Device spaces only; no ICC profiles in images. With PDF/A (`RenderOptions::pdfa`) the
//!   document's sRGB output intent covers `DeviceRGB` and `DeviceGray`, and a `DeviceCMYK` JPEG that a
//!   page draws is refused.

#![allow(clippy::doc_markdown)]

use crate::objects::stream;
use crate::syntax::hex_string;
use core::fmt::Write;
use tool_folio_codec::{
    decode_png, jpeg_end, parse_jpeg_header, parse_png_info, zlib_compress, Level, PngColor,
    PngImage, PngInfo,
};
use tool_folio_core::{FolioError, Limits, Result};

/// Handle of an image registered with `PdfDoc::add_image`. It names the resource `/Im<n>` on every
/// page that draws it. A handle also carries a key taken from the image's hash, so a page that
/// draws a handle from another document is refused when it is added (unless that document holds
/// the same image at the same place, when the handle is valid as it stands).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ImageId {
    index: usize,
    key: u64,
}

impl ImageId {
    pub(crate) fn new(index: usize, hash: &[u8; 32]) -> Self {
        Self {
            index,
            key: key_of(hash),
        }
    }

    pub(crate) fn index(self) -> usize {
        self.index
    }

    pub(crate) fn key(self) -> u64 {
        self.key
    }
}

/// The first eight bytes of an image hash, big-endian.
pub(crate) fn key_of(hash: &[u8; 32]) -> u64 {
    let mut b = [0_u8; 8];
    for (d, s) in b.iter_mut().zip(hash) {
        *d = *s;
    }
    u64::from_be_bytes(b)
}

/// The colour space of an image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Space {
    Gray,
    Rgb,
    Cmyk,
    Indexed { hival: usize, table: Vec<u8> },
}

/// An image ready to be written: its dictionary facts and its stream.
#[derive(Clone, Debug)]
pub(crate) struct Prepared {
    width: u32,
    height: u32,
    space: Space,
    bpc: u8,
    filter: &'static str,
    parms: Option<String>,
    decode: Option<&'static str>,
    mask: Option<String>,
    data: Vec<u8>,
    smask: Option<Box<Prepared>>,
}

impl Prepared {
    /// Stream bytes held, including the soft mask.
    pub(crate) fn bytes(&self) -> usize {
        self.data
            .len()
            .saturating_add(self.smask.as_ref().map_or(0, |m| m.bytes()))
    }

    /// Whether the image is DeviceCMYK.
    pub(crate) fn is_cmyk(&self) -> bool {
        self.space == Space::Cmyk
    }

    /// The soft mask, if any.
    pub(crate) fn smask(&self) -> Option<&Prepared> {
        self.smask.as_deref()
    }

    /// The stream object body. `smask_ref` is the object number of the written soft mask.
    pub(crate) fn object(&self, smask_ref: Option<usize>) -> Vec<u8> {
        let space = match &self.space {
            Space::Gray => "/DeviceGray".to_string(),
            Space::Rgb => "/DeviceRGB".to_string(),
            Space::Cmyk => "/DeviceCMYK".to_string(),
            Space::Indexed { hival, table } => {
                format!("[/Indexed /DeviceRGB {hival} {}]", hex_string(table))
            }
        };
        let mut d = format!(
            "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace {space} \
/BitsPerComponent {} /Filter /{}",
            self.width, self.height, self.bpc, self.filter
        );
        if let Some(p) = &self.parms {
            write!(d, " /DecodeParms << {p} >>").ok();
        }
        if let Some(dec) = self.decode {
            write!(d, " /Decode {dec}").ok();
        }
        if let Some(m) = &self.mask {
            write!(d, " /Mask {m}").ok();
        }
        if let Some(s) = smask_ref {
            write!(d, " /SMask {s} 0 R").ok();
        }
        stream(&d, &self.data)
    }
}

/// An image on the alpha route may expand to at most `max_entry_bytes / EXPANSION_SHARE`.
const EXPANSION_SHARE: usize = 16;

/// A zlib stream of `data`: deflated when `compress` is set and that is strictly smaller than the
/// stored-block form, otherwise stored blocks only.
fn zlib_pack(data: &[u8], compress: bool, limits: &Limits) -> Result<Vec<u8>> {
    if compress {
        if let Ok(z) = zlib_compress(data, Level::Default, limits) {
            let stored = data
                .len()
                .div_ceil(65_535)
                .max(1)
                .saturating_mul(5)
                .saturating_add(data.len())
                .saturating_add(6);
            if z.len() < stored {
                return Ok(z);
            }
        }
    }
    zlib_compress(data, Level::Store, limits)
}

/// Decode and prepare an image file for embedding.
///
/// # Errors
/// `Invalid` for bytes that are neither PNG nor JPEG; the codec's errors for a malformed,
/// interlaced (`Unsupported`) or oversize file; `Unsupported` for 12-bit JPEG.
pub(crate) fn prepare(data: &[u8], limits: &Limits, compress: bool) -> Result<Prepared> {
    if data.starts_with(&[0x89, b'P', b'N', b'G']) {
        prepare_png(data, limits, compress)
    } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        prepare_jpeg(data, limits)
    } else {
        Err(FolioError::Invalid("image is neither a PNG nor a JPEG"))
    }
}

fn prepare_jpeg(data: &[u8], limits: &Limits) -> Result<Prepared> {
    let j = parse_jpeg_header(data, limits)?;
    let end = jpeg_end(data)?;
    if j.precision() != 8 {
        return Err(FolioError::Unsupported("jpeg sample precision"));
    }
    let (space, decode) = match j.components() {
        1 => (Space::Gray, None),
        3 => (Space::Rgb, None),
        _ => (
            Space::Cmyk,
            j.adobe_transform().map(|_| "[1 0 1 0 1 0 1 0]"),
        ),
    };
    Ok(Prepared {
        width: j.width(),
        height: j.height(),
        space,
        bpc: 8,
        filter: "DCTDecode",
        parms: None,
        decode,
        mask: None,
        data: data.get(..end).unwrap_or(data).to_vec(),
        smask: None,
    })
}

/// Whether the image is written as a colour plane plus a soft mask: it has alpha samples, palette
/// transparency, or (16-bit only) a colour key that `/Mask` cannot express.
fn alpha_route(info: &PngInfo) -> bool {
    match info.color {
        PngColor::GrayAlpha | PngColor::Rgba => true,
        PngColor::Palette => info.transparency,
        PngColor::Gray | PngColor::Rgb => info.transparency && info.bit_depth == 16,
    }
}

/// Bytes of the colour and alpha planes of an image on the alpha route, from the header alone.
fn expanded_bytes(info: &PngInfo) -> Option<usize> {
    let colors = if matches!(info.color, PngColor::Gray | PngColor::GrayAlpha) {
        1_usize
    } else {
        3
    };
    let (w, h) = (
        usize::try_from(info.width).ok()?,
        usize::try_from(info.height).ok()?,
    );
    w.checked_mul(h)?.checked_mul(colors.checked_add(1)?)
}

fn prepare_png(data: &[u8], limits: &Limits, compress: bool) -> Result<Prepared> {
    let info = parse_png_info(data, limits)?;
    let alpha = alpha_route(&info);
    if alpha && expanded_bytes(&info).is_none_or(|n| n > limits.max_entry_bytes() / EXPANSION_SHARE)
    {
        return Err(FolioError::Limit("image expanded size"));
    }
    let p = decode_png(data, limits)?;
    if alpha {
        return prepare_png_alpha(&p, limits, compress);
    }
    let (space, colors) = match p.color() {
        PngColor::Rgb => (Space::Rgb, 3),
        PngColor::Palette => (
            Space::Indexed {
                hival: p.palette().len().saturating_sub(1),
                table: p.palette().iter().flatten().copied().collect(),
            },
            1,
        ),
        _ => (Space::Gray, 1),
    };
    let mask = p.trns_key().map(|k| match p.color() {
        PngColor::Rgb => format!("[{0} {0} {1} {1} {2} {2}]", k[0], k[1], k[2]),
        _ => format!("[{0} {0}]", k[0]),
    });
    Ok(Prepared {
        width: p.width(),
        height: p.height(),
        space,
        bpc: p.bit_depth(),
        filter: "FlateDecode",
        parms: Some(format!(
            "/Predictor 15 /Colors {colors} /BitsPerComponent {} /Columns {}",
            p.bit_depth(),
            p.width()
        )),
        decode: None,
        mask,
        data: p.idat().to_vec(),
        smask: None,
    })
}

fn prepare_png_alpha(p: &PngImage, limits: &Limits, compress: bool) -> Result<Prepared> {
    let rgba = p.to_rgba8(limits)?;
    let gray = matches!(p.color(), PngColor::Gray | PngColor::GrayAlpha);
    let mut color = Vec::new();
    let mut alpha = Vec::with_capacity(rgba.len() / 4);
    for px in rgba.chunks_exact(4) {
        if gray {
            color.extend(px.first());
        } else {
            color.extend(px.get(..3).unwrap_or(&[]));
        }
        alpha.extend(px.get(3));
    }
    let plane = |space, data: &[u8]| -> Result<Prepared> {
        Ok(Prepared {
            width: p.width(),
            height: p.height(),
            space,
            bpc: 8,
            filter: "FlateDecode",
            parms: None,
            decode: None,
            mask: None,
            data: zlib_pack(data, compress, limits)?,
            smask: None,
        })
    };
    let mut img = plane(if gray { Space::Gray } else { Space::Rgb }, &color)?;
    img.smask = Some(Box::new(plane(Space::Gray, &alpha)?));
    Ok(img)
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Images as `data:` URIs. Only the two types the IR can hold are written, and the media type
//! comes from the declared format, which validation has already checked against the bytes.

use crate::base64;
use crate::cx::Cx;
use crate::escape::esc;
use crate::out::Out;
use crate::units::px;
use tool_folio_core::{FolioError, Result};
use tool_folio_ir::{display_size, image_info, Image, ImageFormat};

/// Write an image block: a `<figure>` holding an `<img>` with its display size in pixels.
///
/// # Errors
/// `Limit` when the encoded image does not fit the output cap, and the image errors of
/// `image_info` and `display_size`.
pub(crate) fn image(cx: &Cx<'_>, out: &mut Out, img: &Image) -> Result<()> {
    let info = image_info(img, cx.limits)?;
    let (w, h) = display_size(img, &info)?;
    let mime = match img.format {
        ImageFormat::Png => "image/png",
        ImageFormat::Jpeg => "image/jpeg",
    };
    let coded = base64::encoded_len(img.data.len()).ok_or(FolioError::Limit("image bytes"))?;
    out.room(coded.saturating_add(mime.len()).saturating_add(128))
        .map_err(|_| FolioError::Limit("html image does not fit the output cap"))?;
    let alt = if img.decorative {
        String::new()
    } else {
        esc(&img.alt_text)
    };
    let hidden = if img.decorative {
        " role=\"presentation\""
    } else {
        ""
    };
    out.put("<figure class=\"img\"><img src=\"data:")?;
    out.put(mime)?;
    out.put(";base64,")?;
    out.put(&base64::encode(&img.data))?;
    out.put(&format!(
        "\" alt=\"{alt}\"{hidden} width=\"{}\" height=\"{}\"></figure>\n",
        px(w)?,
        px(h)?
    ))
}

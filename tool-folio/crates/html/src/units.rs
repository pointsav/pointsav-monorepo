// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! CSS number formatting from integer lengths and colours. No float is involved anywhere.

use std::fmt::{Arguments, Write};
use tool_folio_core::{Emu, Ink, Result, EMU_PER_POINT};

/// Append formatted text to `s` (writing to a `String` cannot fail).
pub(crate) fn add(s: &mut String, args: Arguments<'_>) {
    let _ = s.write_fmt(args);
}

/// `h` hundredths as a decimal with the trailing zeros dropped: 1100 is `11`, 550 is `5.5`.
fn hundredths(h: i64) -> String {
    let sign = if h < 0 { "-" } else { "" };
    let a = h.unsigned_abs();
    let (whole, frac) = (a.div_euclid(100), a.rem_euclid(100));
    if frac == 0 {
        format!("{sign}{whole}")
    } else if frac.rem_euclid(10) == 0 {
        format!("{sign}{whole}.{}", frac.div_euclid(10))
    } else {
        format!("{sign}{whole}.{frac:02}")
    }
}

/// A length in points, rounded to a hundredth, as CSS (`11pt`, `5.5pt`, `0.25pt`).
///
/// # Errors
/// `Limit` when the length does not fit.
pub(crate) fn pt(e: Emu) -> Result<String> {
    let h = Emu::from_ratio(e.raw(), 100, EMU_PER_POINT)?.raw();
    Ok(format!("{}pt", hundredths(h)))
}

/// Hundredths of a percent as CSS (`2500` is `25%`, `3333` is `33.33%`).
pub(crate) fn percent(bp: u32) -> String {
    format!("{}%", hundredths(i64::from(bp)))
}

/// A whole number of pixels at 96 per inch, at least 1, for a length.
///
/// # Errors
/// `Limit` when the length does not fit.
pub(crate) fn px(e: Emu) -> Result<i64> {
    let v = Emu::from_ratio(e.raw(), 1, 9525)?.raw();
    Ok(v.max(1))
}

/// One CMYK channel to RGB: `(255 - c) * (255 - k) / 255`, rounded down.
fn from_cmyk(c: u8, k: u8) -> u8 {
    let v = u32::from(255_u8.saturating_sub(c)).saturating_mul(u32::from(255_u8.saturating_sub(k)));
    u8::try_from(v.checked_div(255).unwrap_or(0)).unwrap_or(255)
}

/// A colour as `#rrggbb`. CMYK is converted with the plain device formula (the HTML output is
/// RGB; there is no colour management).
pub(crate) fn ink(colour: Ink) -> String {
    let (r, g, b) = match colour {
        Ink::Gray(v) => (v, v, v),
        Ink::Rgb(r, g, b) => (r, g, b),
        Ink::Cmyk(cy, ma, ye, key) => (from_cmyk(cy, key), from_cmyk(ma, key), from_cmyk(ye, key)),
    };
    format!("#{r:02x}{g:02x}{b:02x}")
}

#[cfg(test)]
mod tests {
    use super::{ink, percent, pt, px};
    use tool_folio_core::{Emu, Ink};

    // REQ: FOLIO-REQ-101
    #[test]
    fn lengths_and_percentages_are_decimal_without_floats() {
        assert_eq!(pt(Emu::from_points(11).unwrap()).unwrap(), "11pt");
        assert_eq!(pt(Emu::from_raw(6350)).unwrap(), "0.5pt");
        assert_eq!(pt(Emu::from_raw(3175)).unwrap(), "0.25pt");
        assert_eq!(pt(Emu::ZERO).unwrap(), "0pt");
        assert_eq!(pt(Emu::from_raw(-12700)).unwrap(), "-1pt");
        assert!(pt(Emu::from_raw(i64::MAX)).is_ok(), "i128 intermediates");
        assert_eq!(percent(2500), "25%");
        assert_eq!(percent(3333), "33.33%");
        assert_eq!(percent(1), "0.01%");
        assert_eq!(percent(10000), "100%");
        assert_eq!(px(Emu::from_inches(1).unwrap()).unwrap(), 96);
        assert_eq!(px(Emu::from_raw(1)).unwrap(), 1);
    }

    // REQ: FOLIO-REQ-101
    #[test]
    fn colours_are_six_digit_hex() {
        assert_eq!(ink(Ink::Gray(230)), "#e6e6e6");
        assert_eq!(ink(Ink::Rgb(5, 99, 193)), "#0563c1");
        assert_eq!(ink(Ink::Cmyk(0, 0, 0, 0)), "#ffffff");
        assert_eq!(ink(Ink::Cmyk(0, 0, 0, 255)), "#000000");
        assert_eq!(ink(Ink::Cmyk(255, 0, 0, 0)), "#00ffff");
        assert_eq!(ink(Ink::Cmyk(0, 255, 0, 0)), "#ff00ff");
        assert_eq!(ink(Ink::Cmyk(0, 0, 255, 0)), "#ffff00");
        // (204 * 204) / 255 = 163, (153 * 204) / 255 = 122, (102 * 204) / 255 = 81, each rounded down.
        assert_eq!(ink(Ink::Cmyk(51, 102, 153, 51)), "#a37a51");
        assert_eq!(ink(Ink::Cmyk(0, 0, 0, 51)), "#cccccc");
    }
}

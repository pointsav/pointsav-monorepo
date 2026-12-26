// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The INDEX button of a binder: where it goes on a page, what it looks like and the objects that
//! draw and link it.
//!
//! The button is one Form `XObject` (a dark rounded rectangle with the label in white, drawn with an
//! embedded bold face) shared by every page. A page gets a short content stream that places the form
//! with a `cm` matrix chosen from the page box and `/Rotate`, and one link annotation over it.
//! Geometry is integer thousandths of a point throughout.

use crate::embed::write_font;
use crate::objects::{stream, Objects};
use crate::reader::{get, Dict, Val};
use crate::syntax::{fixed3, hex_string, literal_string, text_string, winansi};
use core::fmt::Write;
use std::collections::BTreeMap;
use tool_folio_core::{FolioError, Limits, Result};
use tool_folio_font::{Font, Std14};
use tool_folio_layout::{Face, Family, FontSlot, Fonts};

/// Default button height in thousandths of a point.
const HEIGHT: i64 = 20_000;
/// Default (and narrowest) button width.
const MIN_WIDTH: i64 = 64_000;
/// Default label size in thousandths of a point.
const LABEL: i64 = 8_000;
/// Default inset from the page edges.
const INSET: i64 = 24_000;
/// Space either side of the label, in thousandths of a point.
const PAD: i64 = 8_000;
/// Default corner radius; the Bezier control offset of a corner is 0.5523 of the radius.
const RADIUS: i64 = 4_000;
const CONTROL_PER_10000: i64 = 5_523;
/// Extra inset of a page shown rotated by a quarter turn (the clear space of a landscape footer
/// rule), in thousandths of a point.
const ROTATED_EXTRA: i64 = 4_000;

/// The size and position of the button, in thousandths of a point. `width` is the least width:
/// a label that needs more (with [`PAD`] either side) widens the button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Geometry {
    pub(crate) width: i64,
    pub(crate) height: i64,
    /// Inset from the visual right (or left) edge.
    pub(crate) inset_x: i64,
    /// Inset from the visual bottom edge.
    pub(crate) inset_y: i64,
    pub(crate) radius: i64,
    pub(crate) label_size: i64,
}

impl Default for Geometry {
    fn default() -> Self {
        Self {
            width: MIN_WIDTH,
            height: HEIGHT,
            inset_x: INSET,
            inset_y: INSET,
            radius: RADIUS,
            label_size: LABEL,
        }
    }
}

impl Geometry {
    /// Refuse values outside the ranges the drawing is good for.
    ///
    /// # Errors
    /// `Invalid` with a message naming the value and its range.
    pub(crate) fn check(&self) -> Result<()> {
        if !(16_000..=400_000).contains(&self.width) {
            return Err(FolioError::Invalid("index width must be 16 to 400 points"));
        }
        if !(8_000..=200_000).contains(&self.height) {
            return Err(FolioError::Invalid("index height must be 8 to 200 points"));
        }
        if !(0..=200_000).contains(&self.inset_x) || !(0..=200_000).contains(&self.inset_y) {
            return Err(FolioError::Invalid("index inset must be 0 to 200 points"));
        }
        if self.radius < 0 || self.radius > self.width.min(self.height) / 2 {
            return Err(FolioError::Invalid(
                "index corner radius must be 0 to half the smaller side",
            ));
        }
        if !(4_000..=72_000).contains(&self.label_size) || self.label_size > self.height {
            return Err(FolioError::Invalid(
                "index label size must be 4 to 72 points and not more than the height",
            ));
        }
        Ok(())
    }
}

/// Where on the visual bottom edge the button sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    /// The visual lower-right corner, `inset_x` from the right edge.
    Right,
    /// The visual lower-left corner, `inset_x` from the left edge.
    Left,
    /// The button's left edge this far (thousandths) from the visual left edge.
    Fixed(i64),
}
/// Most links one page may carry (the implementation limit of an array).
const MAX_ANNOTS: usize = crate::trees::MAX_ARRAY;
/// The resource name of the button form on a page.
pub(crate) const FORM_NAME: &str = "IdxBtn";

const BOX: FolioError = FolioError::Malformed("page box is not as written");

/// The face of the label.
#[derive(Clone, Debug)]
enum Label {
    Std(Std14),
    Ttf(Vec<u8>),
}

/// What the button says and how it is drawn, decided before anything is written.
#[derive(Clone, Debug)]
pub(crate) struct StampSpec {
    label: Label,
    /// The characters of the label as the font shows them.
    show: Vec<u8>,
    /// Glyph number to character, for the embedded face.
    used: BTreeMap<u16, char>,
    /// Alternate text of the link (`/Contents`).
    alt: String,
    /// Button width (the geometry's, or wider for the label).
    width: i64,
    /// Text start from the left edge of the button.
    text_x: i64,
    /// Height, insets, radius and label size.
    geom: Geometry,
}

/// The objects one page gets: the content stream that draws the button and the link over it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PageStamp {
    pub(crate) content: usize,
    pub(crate) annot: usize,
}

/// Where the button sits on one page, in the page's own (unrotated) space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    /// Lower-left and upper-right corner of the link rectangle.
    pub(crate) rect: [i64; 4],
    /// The `cm` matrix: a, b, c, d (each 0, 1 or -1) and e, f in thousandths.
    pub(crate) cm: [i64; 6],
}

/// The advance of the label in thousandths of a point at `size` (thousandths of a point).
fn text_width(
    face: &Label,
    (label, size): (&str, i64),
    limits: &Limits,
) -> Result<(i64, Vec<u8>, BTreeMap<u16, char>)> {
    let mut used = BTreeMap::new();
    match face {
        Label::Std(f) => {
            let mut bytes = Vec::new();
            for c in label.chars() {
                bytes.push(
                    winansi(c).ok_or(FolioError::Unsupported("character has no WinAnsi code"))?,
                );
            }
            // Widths are in thousandths of an em: units times the size in points.
            let units = i64::try_from(f.text_units(label)).unwrap_or(i64::MAX);
            let w = units.saturating_mul(size) / 1000;
            Ok((w, literal_string(&bytes), used))
        }
        Label::Ttf(data) => {
            let font = Font::parse(data, limits)?;
            let mut hex = Vec::new();
            let mut units = 0_i64;
            for c in label.chars() {
                let g = font
                    .glyph_for(c)
                    .ok_or(FolioError::Unsupported("character not in font"))?;
                used.entry(g).or_insert(c);
                hex.extend_from_slice(&g.to_be_bytes());
                units = units.saturating_add(i64::from(font.advance(g)?));
            }
            let per_em = i64::from(font.units_per_em().max(1));
            let w = units.saturating_mul(size).checked_div(per_em).unwrap_or(0);
            Ok((w, hex_string(&hex).into_bytes(), used))
        }
    }
}

impl StampSpec {
    /// The button for `label` in the bold sans face of `fonts`, with the size and insets of `geom`.
    ///
    /// # Errors
    /// `Unsupported` for a character the face cannot show, or for a standard-14 face when `pdfa` is
    /// set (PDF/A embeds every font); `Invalid` for a geometry value outside its range
    /// ([`Geometry::check`]).
    pub(crate) fn new(
        fonts: &Fonts<'_>,
        (label, alt): (&str, &str),
        geom: Geometry,
        (limits, pdfa): (&Limits, bool),
    ) -> Result<Self> {
        let slot = FontSlot {
            family: Family::Sans,
            bold: true,
            italic: false,
        };
        let face = match fonts.face(slot) {
            Face::Std14(f) => {
                if pdfa {
                    return Err(FolioError::Unsupported(
                        "PDF/A embeds every font; the INDEX button needs an embedded face",
                    ));
                }
                Label::Std(*f)
            }
            Face::TrueType(f) => Label::Ttf(f.data().to_vec()),
        };
        geom.check()?;
        let (tw, show, used) = text_width(&face, (label, geom.label_size), limits)?;
        let width = tw.saturating_add(PAD.saturating_mul(2)).max(geom.width);
        let text_x = width.saturating_sub(tw) / 2;
        Ok(Self {
            label: face,
            show,
            used,
            alt: alt.to_string(),
            width,
            text_x,
            geom,
        })
    }

    /// The form content: the rounded rectangle and the label (its baseline centred in the
    /// height, less half the label size).
    fn form_content(&self) -> String {
        let (wide, high, rad) = (self.width, self.geom.height, self.geom.radius);
        let ctl = rad.saturating_mul(CONTROL_PER_10000) / 10_000;
        let text_y = high.saturating_sub(self.geom.label_size) / 2;
        let (wr, hr, rk) = (
            wide.saturating_sub(rad),
            high.saturating_sub(rad),
            rad.saturating_sub(ctl),
        );
        let (wrk, hrk) = (wr.saturating_add(ctl), hr.saturating_add(ctl));
        let path: [(Vec<i64>, char); 9] = [
            (vec![rad, 0], 'm'),
            (vec![wr, 0], 'l'),
            (vec![wrk, 0, wide, rk, wide, rad], 'c'),
            (vec![wide, hr], 'l'),
            (vec![wide, hrk, wrk, high, wr, high], 'c'),
            (vec![rad, high], 'l'),
            (vec![rk, high, 0, hrk, 0, hr], 'c'),
            (vec![0, rad], 'l'),
            (vec![0, rk, rk, 0, rad, 0], 'c'),
        ];
        let mut out = String::from("0 0.18 0.39 rg\n");
        for (nums, op) in path {
            let text: Vec<String> = nums.iter().map(|v| fixed3(*v)).collect();
            writeln!(out, "{} {op}", text.join(" ")).ok();
        }
        write!(
            out,
            "f\n1 g\nBT\n/F1 {} Tf\n{} {} Td\n{} Tj\nET\n",
            fixed3(self.geom.label_size),
            fixed3(self.text_x),
            fixed3(text_y),
            String::from_utf8_lossy(&self.show)
        )
        .ok();
        out
    }

    /// Write the font and the form; returns the form's object number.
    pub(crate) fn write_form(&self, o: &mut Objects, limits: &Limits) -> Result<usize> {
        let font = match &self.label {
            Label::Std(f) => o.add(
                format!(
                    "<< /Type /Font /Subtype /Type1 /BaseFont /{} /Encoding /WinAnsiEncoding >>",
                    f.base_font()
                )
                .into_bytes(),
            )?,
            Label::Ttf(data) => write_font(o, data, &self.used, (limits, false))?,
        };
        let dict = format!(
            "/Type /XObject /Subtype /Form /BBox [0 0 {} {}] /Resources << /Font << /F1 {font} 0 R >> >>",
            fixed3(self.width),
            fixed3(self.geom.height)
        );
        o.add(stream(&dict, self.form_content().as_bytes()))
    }

    /// The placement on a page of `w` by `h` thousandths shown rotated by `rotate` degrees: the
    /// visual lower-right corner, the insets from both edges (4 points more for a quarter turn).
    #[cfg(test)]
    pub(crate) fn place(&self, size: (i64, i64), rotate: i64) -> Result<Place> {
        self.place_at(size, rotate, Side::Right)
    }

    /// The placement on a page of `w` by `h` thousandths shown rotated by `rotate` degrees, on
    /// `side` of the visual bottom edge, `inset_y` above it (4 points more on both insets for a
    /// quarter turn). The room above the button, and beside it for `Right` and `Left`, must be at
    /// least the inset; a `Fixed` button must lie inside the page.
    pub(crate) fn place_at(&self, (w, h): (i64, i64), rotate: i64, side: Side) -> Result<Place> {
        const SMALL: FolioError = FolioError::Invalid("page too small for the INDEX button");
        let (bw, bh) = (self.width, self.geom.height);
        let quarter = matches!(rotate, 90 | 270);
        let extra = if quarter { ROTATED_EXTRA } else { 0 };
        let (mx, my) = (
            self.geom.inset_x.saturating_add(extra),
            self.geom.inset_y.saturating_add(extra),
        );
        // The page as the viewer shows it.
        let (vw, vh) = if quarter { (h, w) } else { (w, h) };
        // The far edge of a button `size` long, `m` from the near edge, when the room left on the
        // other side is at least `m`.
        let far = |page: i64, m: i64, size: i64| {
            page.checked_sub(m)
                .and_then(|v| v.checked_sub(size))
                .filter(|room| *room >= m)
        };
        far(vh, my, bh).ok_or(SMALL)?;
        let vy = my;
        let vx = match side {
            Side::Right => far(vw, mx, bw).ok_or(SMALL)?,
            Side::Left => far(vw, mx, bw).map(|_| mx).ok_or(SMALL)?,
            Side::Fixed(x) => {
                if x < 0 || x.checked_add(bw).is_none_or(|end| end > vw) {
                    return Err(FolioError::Invalid(
                        "INDEX button at a fixed x does not fit the page",
                    ));
                }
                x
            }
        };
        // The button's visual lower-left corner (vx, vy), mapped into stored page space.
        let (x1, y1) = (vx.saturating_add(bw), vy.saturating_add(bh));
        let (rect, cm) = match rotate {
            0 => ([vx, vy, x1, y1], [1, 0, 0, 1, vx, vy]),
            90 => (
                [w.saturating_sub(y1), vx, w.saturating_sub(vy), x1],
                [0, 1, -1, 0, w.saturating_sub(vy), vx],
            ),
            180 => (
                [
                    w.saturating_sub(x1),
                    h.saturating_sub(y1),
                    w.saturating_sub(vx),
                    h.saturating_sub(vy),
                ],
                [-1, 0, 0, -1, w.saturating_sub(vx), h.saturating_sub(vy)],
            ),
            270 => (
                [vy, h.saturating_sub(x1), y1, h.saturating_sub(vx)],
                [0, -1, 1, 0, vy, h.saturating_sub(vx)],
            ),
            _ => return Err(FolioError::Malformed("page rotation is not as written")),
        };
        Ok(Place { rect, cm })
    }

    /// The text of the link.
    pub(crate) fn alt(&self) -> &str {
        &self.alt
    }
}

/// A number written with up to three decimals into an integer of thousandths.
fn milli(v: &Val) -> Option<i64> {
    match v {
        Val::Int(i) => i.checked_mul(1000),
        Val::Real(text) => {
            let s = std::str::from_utf8(text).ok()?;
            let (neg, s) = s.strip_prefix('-').map_or((false, s), |r| (true, r));
            let (whole, frac) = s.split_once('.')?;
            if frac.is_empty() || frac.len() > 3 {
                return None;
            }
            let digits = format!("{frac:0<3}");
            let n = whole
                .parse::<i64>()
                .ok()?
                .checked_mul(1000)?
                .checked_add(digits.parse::<i64>().ok()?)?;
            Some(if neg { n.checked_neg()? } else { n })
        }
        _ => None,
    }
}

/// `(width, height)` in thousandths from a page dictionary written as `[0 0 w h]`.
pub(crate) fn page_size(page: &Dict) -> Result<(i64, i64)> {
    let Some(Val::Arr(b)) = get(page, "MediaBox") else {
        return Err(BOX);
    };
    let [Val::Int(0), Val::Int(0), w, h] = b.as_slice() else {
        return Err(BOX);
    };
    match (milli(w), milli(h)) {
        (Some(w), Some(h)) if w > 0 && h > 0 => Ok((w, h)),
        _ => Err(BOX),
    }
}

/// The page's `/Rotate` in degrees (0 when absent).
pub(crate) fn page_rotation(page: &Dict) -> Result<i64> {
    match get(page, "Rotate") {
        None => Ok(0),
        Some(Val::Int(r @ (0 | 90 | 180 | 270))) => Ok(*r),
        Some(_) => Err(FolioError::Malformed("page rotation is not as written")),
    }
}

/// The content stream that draws the button on a page.
pub(crate) fn page_content(place: &Place, tagged: bool) -> Vec<u8> {
    let cm: Vec<String> = place
        .cm
        .iter()
        .enumerate()
        .map(|(i, v)| fixed3(if i < 4 { v.saturating_mul(1000) } else { *v }))
        .collect();
    let mut out = String::new();
    if tagged {
        out.push_str("/Artifact BMC\n");
    }
    write!(out, "q\n{} cm\n/{FORM_NAME} Do\nQ\n", cm.join(" ")).ok();
    if tagged {
        out.push_str("EMC\n");
    }
    stream("", out.as_bytes())
}

/// The link annotation over the button; `home` is the object of the page it leads to and `top` the
/// top edge of that page as the part wrote it.
pub(crate) fn annotation(
    place: &Place,
    spec: &StampSpec,
    (home, top): (usize, &Val),
    (print, key): (bool, Option<i64>),
) -> Vec<u8> {
    let r: Vec<String> = place.rect.iter().map(|v| fixed3(*v)).collect();
    let mut out = format!(
        "<< /Type /Annot /Subtype /Link /Rect [{}] /Border [0 0 0] ",
        r.join(" ")
    )
    .into_bytes();
    if print {
        out.extend_from_slice(b"/F 4 ");
    }
    out.extend_from_slice(b"/Contents ");
    out.extend_from_slice(&text_string(spec.alt()));
    out.push(b' ');
    if let Some(k) = key {
        out.extend_from_slice(format!("/StructParent {k} ").as_bytes());
    }
    let mut dest = Vec::new();
    crate::reader::write_val(top, &mut dest);
    out.extend_from_slice(format!("/A << /S /GoTo /D [{home} 0 R /XYZ 0 ").as_bytes());
    out.extend_from_slice(&dest);
    out.extend_from_slice(b" null] >> >>");
    out
}

/// Put the button on a page dictionary: its content stream after the page's own, the form among its
/// resources and the link among its annotations.
///
/// # Errors
/// `Unsupported` for a page whose entries are not in the shape the writer uses; `Malformed` for a
/// page with no `/Contents` or no `/Resources` (the button could not be drawn); `Limit` for a page
/// that would hold more links than an array may.
pub(crate) fn stamp_page(nd: &mut Dict, stamp: &PageStamp, form: usize) -> Result<()> {
    let shape = FolioError::Unsupported("PDF has an entry tool-folio-pdf does not write");
    for (k, v) in nd.iter_mut() {
        match (k.as_slice(), &mut *v) {
            (b"Contents", Val::Ref(r)) => {
                *v = Val::Arr(vec![Val::Ref(*r), Val::Ref(stamp.content)]);
            }
            (b"Contents", Val::Arr(_)) => {
                return Err(FolioError::Unsupported(
                    "section already carries an INDEX button (a binder is not a section of another)",
                ));
            }
            (b"Resources", Val::Dict(res)) => add_form(res, form),
            (b"Annots", Val::Arr(a)) => {
                if a.len() >= MAX_ANNOTS {
                    return Err(FolioError::Limit("links per page"));
                }
                a.push(Val::Ref(stamp.annot));
            }
            (b"Contents" | b"Resources" | b"Annots", _) => return Err(shape),
            _ => {}
        }
    }
    // A page without a content stream or resources (a forged file; the writer always writes both)
    // would get a link with no visible button.
    if get(nd, "Contents").is_none() || get(nd, "Resources").is_none() {
        return Err(FolioError::Malformed(
            "page has no content or resources as written",
        ));
    }
    if get(nd, "Annots").is_none() {
        nd.push((b"Annots".to_vec(), Val::Arr(vec![Val::Ref(stamp.annot)])));
    }
    Ok(())
}

fn add_form(res: &mut Dict, form: usize) {
    let entry = (FORM_NAME.as_bytes().to_vec(), Val::Ref(form));
    for (k, v) in res.iter_mut() {
        if let (b"XObject", Val::Dict(x)) = (k.as_slice(), v) {
            x.push(entry);
            return;
        }
    }
    res.push((b"XObject".to_vec(), Val::Dict(vec![entry])));
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, clippy::too_many_lines)]
mod tests {
    use super::*;

    fn spec() -> StampSpec {
        with_geometry(Geometry::default())
    }

    fn with_geometry(geom: Geometry) -> StampSpec {
        StampSpec::new(
            &Fonts::std14(),
            ("INDEX", "Go to the first page"),
            geom,
            (&Limits::default(), false),
        )
        .unwrap()
    }

    // REQ: FOLIO-REQ-221
    #[test]
    fn the_default_geometry_draws_the_form_the_binder_drew_before_the_options() {
        let button = spec();
        assert_eq!(button.width, 64_000);
        let content = button.form_content();
        assert!(
            content.starts_with("0 0.18 0.39 rg\n4 0 m\n60 0 l\n"),
            "{content}"
        );
        assert!(content.contains("62.209 0 64 1.791 64 4 c\n"), "{content}");
        assert!(
            content.contains("f\n1 g\nBT\n/F1 8 Tf\n")
                && content.ends_with(" 6 Td\n(INDEX) Tj\nET\n"),
            "{content}"
        );
    }

    // REQ: FOLIO-REQ-221
    #[test]
    fn a_caller_geometry_sets_the_size_the_radius_and_the_label_and_a_wide_label_widens_the_box() {
        let geom = Geometry {
            width: 54_000,
            height: 14_000,
            inset_x: 24_000,
            inset_y: 14_000,
            radius: 2_000,
            label_size: 7_000,
        };
        let button = with_geometry(geom);
        assert_eq!(button.width, 54_000);
        let content = button.form_content();
        // Radius 2: the control offset is 1.104; the label baseline is (14 - 7) / 2 = 3.5.
        assert!(
            content.starts_with("0 0.18 0.39 rg\n2 0 m\n52 0 l\n"),
            "{content}"
        );
        assert!(content.contains("53.104 0 54 0.896 54 2 c\n"), "{content}");
        assert!(
            content.contains("/F1 7 Tf\n") && content.contains(" 3.5 Td\n"),
            "{content}"
        );
        // A label wider than the box minus the pads widens the box; the text stays centred.
        let long = StampSpec::new(
            &Fonts::std14(),
            ("A MUCH LONGER LABEL", "x"),
            geom,
            (&Limits::default(), false),
        )
        .unwrap();
        assert!(long.width > 54_000, "{}", long.width);
        assert_eq!(long.text_x, 8_000);
        // A zero radius draws square corners (control offset 0, every curve degenerate).
        let square = with_geometry(Geometry {
            radius: 0,
            ..Geometry::default()
        });
        assert!(
            square
                .form_content()
                .starts_with("0 0.18 0.39 rg\n0 0 m\n64 0 l\n"),
            "{}",
            square.form_content()
        );
    }

    // REQ: FOLIO-REQ-221
    #[test]
    fn a_label_size_with_a_fraction_of_a_point_is_measured_at_that_size() {
        // INDEX in Helvetica-Bold is 3056 thousandths of an em (I 278, N 722, D 722, E 667,
        // X 667): at 7.5 points it is 22.92 points wide, centred in 64: (64 - 22.92) / 2 = 20.54;
        // the baseline is (20 - 7.5) / 2 = 6.25.
        let button = with_geometry(Geometry {
            label_size: 7_500,
            ..Geometry::default()
        });
        assert_eq!(button.width, 64_000);
        assert_eq!(button.text_x, 20_540);
        let content = button.form_content();
        assert!(
            content.contains("/F1 7.5 Tf\n20.54 6.25 Td\n(INDEX) Tj"),
            "{content}"
        );
    }

    // REQ: FOLIO-REQ-221
    #[test]
    fn geometry_values_outside_their_ranges_are_refused_with_the_value_named() {
        let d = Geometry::default();
        assert_eq!(d.check(), Ok(()));
        let bad = [
            (
                Geometry { width: 15_999, ..d },
                "index width must be 16 to 400 points",
            ),
            (
                Geometry {
                    width: 400_001,
                    ..d
                },
                "index width must be 16 to 400 points",
            ),
            (
                Geometry { height: 7_999, ..d },
                "index height must be 8 to 200 points",
            ),
            (
                Geometry {
                    height: 200_001,
                    ..d
                },
                "index height must be 8 to 200 points",
            ),
            (
                Geometry { inset_x: -1, ..d },
                "index inset must be 0 to 200 points",
            ),
            (
                Geometry {
                    inset_y: 200_001,
                    ..d
                },
                "index inset must be 0 to 200 points",
            ),
            (
                Geometry { radius: -1, ..d },
                "index corner radius must be 0 to half the smaller side",
            ),
            (
                Geometry {
                    radius: 10_001,
                    ..d
                },
                "index corner radius must be 0 to half the smaller side",
            ),
            (
                Geometry {
                    label_size: 3_999,
                    ..d
                },
                "index label size must be 4 to 72 points and not more than the height",
            ),
            (
                Geometry {
                    label_size: 20_001,
                    ..d
                },
                "index label size must be 4 to 72 points and not more than the height",
            ),
            (
                Geometry {
                    label_size: 72_001,
                    height: 100_000,
                    ..d
                },
                "index label size must be 4 to 72 points and not more than the height",
            ),
        ];
        for (g, msg) in bad {
            assert_eq!(g.check(), Err(FolioError::Invalid(msg)), "{g:?}");
        }
        // At the edges.
        for g in [
            Geometry { width: 16_000, ..d },
            Geometry {
                width: 400_000,
                ..d
            },
            Geometry {
                height: 8_000,
                label_size: 8_000,
                radius: 4_000,
                ..d
            },
            Geometry {
                radius: 10_000,
                ..d
            },
            Geometry {
                inset_x: 0,
                inset_y: 200_000,
                ..d
            },
            Geometry {
                label_size: 72_000,
                height: 72_000,
                ..d
            },
        ] {
            assert_eq!(g.check(), Ok(()), "{g:?}");
        }
    }

    // REQ: FOLIO-REQ-222
    #[test]
    fn the_left_and_fixed_placements_sit_on_the_visual_bottom_edge_in_every_rotation() {
        let button = spec();
        let (wide, high) = (600_000, 800_000);
        let bw = button.width;
        for rotate in [0_i64, 90, 180, 270] {
            let visual_w = if rotate % 180 == 0 { wide } else { high };
            let inset = if rotate % 180 == 0 { 24_000 } else { 28_000 };
            let apply = |place: &Place, lx: i64, ly: i64| -> (i64, i64) {
                let [ma, mb, mc, md, me, mf] = place.cm;
                (ma * lx + mc * ly + me, mb * lx + md * ly + mf)
            };
            let to_visual = |(x, y): (i64, i64)| -> (i64, i64) {
                match rotate {
                    0 => (x, y),
                    90 => (y, wide - x),
                    180 => (wide - x, high - y),
                    _ => (high - y, x),
                }
            };
            let left = button.place_at((wide, high), rotate, Side::Left).unwrap();
            assert_eq!(
                to_visual(apply(&left, 0, 0)),
                (inset, inset),
                "left {rotate}"
            );
            assert_eq!(
                to_visual(apply(&left, bw, HEIGHT)),
                (inset + bw, inset + HEIGHT),
                "left {rotate}"
            );
            let fixed = button
                .place_at((wide, high), rotate, Side::Fixed(100_000))
                .unwrap();
            assert_eq!(
                to_visual(apply(&fixed, 0, 0)),
                (100_000, inset),
                "fixed {rotate}"
            );
            // The right placement is the one `place` gives.
            assert_eq!(
                button.place_at((wide, high), rotate, Side::Right),
                button.place((wide, high), rotate),
                "{rotate}"
            );
            // Every rectangle lies inside the stored page and is ordered.
            for p in [&left, &fixed] {
                let [x0, y0, x1, y1] = p.rect;
                assert!(x0 < x1 && y0 < y1 && x0 >= 0 && y0 >= 0 && x1 <= wide && y1 <= high);
            }
            // A fixed x that runs past the visual right edge, or is negative, is refused.
            let bad = Err(FolioError::Invalid(
                "INDEX button at a fixed x does not fit the page",
            ));
            assert_eq!(
                button.place_at((wide, high), rotate, Side::Fixed(visual_w - bw + 1)),
                bad
            );
            assert!(button
                .place_at((wide, high), rotate, Side::Fixed(visual_w - bw))
                .is_ok());
            assert_eq!(button.place_at((wide, high), rotate, Side::Fixed(-1)), bad);
        }
        // Separate insets: 24 from the side, 14 from the bottom, upright and rotated.
        let low = with_geometry(Geometry {
            inset_y: 14_000,
            ..Geometry::default()
        });
        assert_eq!(
            low.place_at((400_000, 500_000), 0, Side::Right)
                .unwrap()
                .rect,
            [312_000, 14_000, 376_000, 34_000]
        );
        assert_eq!(
            low.place_at((400_000, 500_000), 0, Side::Left)
                .unwrap()
                .rect,
            [24_000, 14_000, 88_000, 34_000]
        );
        assert_eq!(
            low.place_at((400_000, 500_000), 90, Side::Left)
                .unwrap()
                .rect,
            [362_000, 28_000, 382_000, 92_000]
        );
    }

    // REQ: FOLIO-REQ-202
    #[test]
    fn the_button_sits_at_the_visual_lower_right_corner_in_every_rotation() {
        let button = spec();
        // A page 600 by 800 points as stored; shown 600 by 800 (0, 180) or 800 by 600 (90, 270).
        let (wide, high) = (600_000, 800_000);
        let bw = button.width;
        for rotate in [0_i64, 90, 180, 270] {
            let place = button.place((wide, high), rotate).unwrap();
            // The button's own frame has its origin at its visual lower-left, x right, y up; map a
            // point of it into stored space with the matrix, then into the visual page.
            let apply = |lx: i64, ly: i64| -> (i64, i64) {
                let [ma, mb, mc, md, me, mf] = place.cm;
                (ma * lx + mc * ly + me, mb * lx + md * ly + mf)
            };
            let to_visual = |(x, y): (i64, i64)| -> (i64, i64) {
                match rotate {
                    0 => (x, y),
                    90 => (y, wide - x),
                    180 => (wide - x, high - y),
                    _ => (high - y, x),
                }
            };
            let visual_w = if rotate % 180 == 0 { wide } else { high };
            let inset = if rotate % 180 == 0 { 24_000 } else { 28_000 };
            assert_eq!(
                to_visual(apply(bw, 0)),
                (visual_w - inset, inset),
                "lower right, rotate {rotate}"
            );
            assert_eq!(
                to_visual(apply(0, HEIGHT)),
                (visual_w - inset - bw, inset + HEIGHT),
                "upper left, rotate {rotate}"
            );
            let [x0, y0, x1, y1] = place.rect;
            assert!(
                x0 >= 0 && y0 >= 0 && x1 <= wide && y1 <= high,
                "rotate {rotate}"
            );
        }
    }

    // REQ: FOLIO-REQ-202
    #[test]
    fn a_page_too_small_for_the_button_is_refused_and_a_bad_rotation_is_malformed() {
        let button = spec();
        assert_eq!(
            button.place((80_000, 800_000), 0),
            Err(FolioError::Invalid("page too small for the INDEX button"))
        );
        assert_eq!(
            button.place((600_000, 800_000), 45),
            Err(FolioError::Malformed("page rotation is not as written"))
        );
    }

    // REQ: FOLIO-REQ-208
    #[test]
    fn a_page_with_the_most_links_an_array_may_hold_takes_no_more() {
        let stamp = PageStamp {
            content: 9,
            annot: 10,
        };
        let page = |links: usize| -> Dict {
            vec![
                (b"Contents".to_vec(), Val::Ref(3)),
                (b"Resources".to_vec(), Val::Dict(Vec::new())),
                (b"Annots".to_vec(), Val::Arr(vec![Val::Ref(4); links])),
            ]
        };
        let mut ok = page(MAX_ANNOTS - 1);
        assert!(stamp_page(&mut ok, &stamp, 7).is_ok());
        let mut full = page(MAX_ANNOTS);
        assert_eq!(
            stamp_page(&mut full, &stamp, 7),
            Err(FolioError::Limit("links per page"))
        );
        // The form is in the resources, the stream after the page's own, the link last.
        let (_, contents) = &ok[0];
        assert_eq!(*contents, Val::Arr(vec![Val::Ref(3), Val::Ref(9)]));
        let Some(Val::Dict(res)) = get(&ok, "Resources") else {
            panic!()
        };
        assert_eq!(
            get(res, "XObject"),
            Some(&Val::Dict(vec![(b"IdxBtn".to_vec(), Val::Ref(7))]))
        );
        let Some(Val::Arr(a)) = get(&ok, "Annots") else {
            panic!()
        };
        assert_eq!(a.last(), Some(&Val::Ref(10)));
        // A page without links gets an array of its own; a shape the writer does not use is refused.
        let mut bare: Dict = vec![
            (b"Contents".to_vec(), Val::Ref(3)),
            (b"Resources".to_vec(), Val::Dict(Vec::new())),
        ];
        assert!(stamp_page(&mut bare, &stamp, 7).is_ok());
        assert_eq!(get(&bare, "Annots"), Some(&Val::Arr(vec![Val::Ref(10)])));
        let mut odd: Dict = vec![(b"Contents".to_vec(), Val::Name(b"x".to_vec()))];
        assert!(stamp_page(&mut odd, &stamp, 7).is_err());
        // A page that already has a stamp (a binder used as a section) is refused.
        let mut again: Dict = vec![(
            b"Contents".to_vec(),
            Val::Arr(vec![Val::Ref(3), Val::Ref(4)]),
        )];
        assert!(matches!(
            stamp_page(&mut again, &stamp, 7),
            Err(FolioError::Unsupported(m)) if m.contains("already carries")
        ));
    }

    // REQ: FOLIO-REQ-202
    #[test]
    fn page_numbers_read_as_the_writer_writes_them() {
        assert_eq!(milli(&Val::Int(612)), Some(612_000));
        assert_eq!(milli(&Val::Real(b"595.276".to_vec())), Some(595_276));
        assert_eq!(milli(&Val::Real(b"841.9".to_vec())), Some(841_900));
        assert_eq!(milli(&Val::Real(b"1.2345".to_vec())), None);
        assert_eq!(milli(&Val::Name(b"x".to_vec())), None);
    }

    // REQ: FOLIO-REQ-202
    #[test]
    fn negative_numbers_keep_their_sign_and_a_page_box_must_be_positive() {
        assert_eq!(milli(&Val::Int(-3)), Some(-3_000));
        assert_eq!(milli(&Val::Real(b"-1.5".to_vec())), Some(-1_500));
        assert_eq!(milli(&Val::Real(b"-0.25".to_vec())), Some(-250));
        assert_eq!(milli(&Val::Real(b"0.5".to_vec())), Some(500));
        let boxed = |w: Val, h: Val| -> Dict {
            vec![(
                b"MediaBox".to_vec(),
                Val::Arr(vec![Val::Int(0), Val::Int(0), w, h]),
            )]
        };
        let neg = Val::Real(b"-612.5".to_vec());
        assert_eq!(page_size(&boxed(neg.clone(), Val::Int(792))), Err(BOX));
        assert_eq!(page_size(&boxed(Val::Int(612), neg)), Err(BOX));
        assert_eq!(
            page_size(&boxed(
                Val::Real(b"595.276".to_vec()),
                Val::Real(b"841.89".to_vec())
            )),
            Ok((595_276, 841_890))
        );
    }

    // REQ: FOLIO-REQ-202
    #[test]
    fn the_button_needs_the_inset_on_both_sides_and_not_less() {
        let button = spec();
        let (bw, bh) = (button.width, HEIGHT);
        let small = Err(FolioError::Invalid("page too small for the INDEX button"));
        // Upright: the room left of the button must be at least the inset (24 points) and so must
        // the room above it. Exactly the inset is accepted, one thousandth less is not.
        let (w, h) = (24_000 + bw + 24_000, 24_000 + bh + 24_000);
        assert!(button.place((w, h), 0).is_ok());
        assert_eq!(button.place((w - 1, h), 0), small);
        assert_eq!(button.place((w, h - 1), 0), small);
        // A page narrower than the inset plus the button but wider than the button and its right
        // inset (the room left of the button is between 0 and the inset) is refused too.
        assert_eq!(button.place((24_000 + bw + 12_000, h), 0), small);
        assert_eq!(button.place((w, 24_000 + bh + 12_000), 0), small);
        // A quarter turn uses the 28 point inset and swaps the button's sides.
        let (w, h) = (28_000 + bh + 28_000, 28_000 + bw + 28_000);
        assert!(button.place((w, h), 90).is_ok());
        assert_eq!(button.place((w - 1, h), 90), small);
        assert_eq!(button.place((w, h - 1), 270), small);
    }

    // REQ: FOLIO-REQ-202
    #[test]
    fn an_a4_page_and_a_page_of_fractional_size_place_the_button_in_every_rotation() {
        let button = spec();
        let (bw, bh) = (button.width, HEIGHT);
        assert_eq!(bw, 64_000);
        let a4 = (595_276, 841_890);
        let want = [
            (
                0,
                [507_276, 24_000, 571_276, 44_000],
                [1, 0, 0, 1, 507_276, 24_000],
            ),
            (
                90,
                [547_276, 749_890, 567_276, 813_890],
                [0, 1, -1, 0, 567_276, 749_890],
            ),
            (
                180,
                [24_000, 797_890, 88_000, 817_890],
                [-1, 0, 0, -1, 88_000, 817_890],
            ),
            (
                270,
                [28_000, 28_000, 48_000, 92_000],
                [0, -1, 1, 0, 28_000, 92_000],
            ),
        ];
        for (rotate, rect, cm) in want {
            assert_eq!(
                button.place(a4, rotate),
                Ok(Place { rect, cm }),
                "A4 rotate {rotate}"
            );
        }
        let odd = (612_500, 792_250);
        let want = [
            (
                90,
                [564_500, 700_250, 584_500, 764_250],
                [0, 1, -1, 0, 584_500, 700_250],
            ),
            (
                270,
                [28_000, 28_000, 48_000, 92_000],
                [0, -1, 1, 0, 28_000, 92_000],
            ),
        ];
        for (rotate, rect, cm) in want {
            assert_eq!(
                button.place(odd, rotate),
                Ok(Place { rect, cm }),
                "612.5 by 792.25 rotate {rotate}"
            );
        }
        assert_eq!(bh, 20_000);
    }

    // REQ: FOLIO-REQ-217
    #[test]
    fn a_page_without_a_content_stream_or_resources_is_refused_not_given_a_link_alone() {
        let stamp = PageStamp {
            content: 9,
            annot: 10,
        };
        let refused = Err(FolioError::Malformed(
            "page has no content or resources as written",
        ));
        let mut no_contents: Dict = vec![(b"Resources".to_vec(), Val::Dict(Vec::new()))];
        assert_eq!(stamp_page(&mut no_contents, &stamp, 7), refused);
        let mut no_resources: Dict = vec![(b"Contents".to_vec(), Val::Ref(3))];
        assert_eq!(stamp_page(&mut no_resources, &stamp, 7), refused);
        let mut neither: Dict = Vec::new();
        assert_eq!(stamp_page(&mut neither, &stamp, 7), refused);
    }
}

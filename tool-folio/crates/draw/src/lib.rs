// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! tool-folio-draw (L2): vector scene, SVG and PDF fragment writers.
//!
//! Skeleton (task F0.1). Design: BRIEF-tool-folio-architecture.
//!
//! The first primitive (the coloured tab edge, REQ-175): [`FillRect`], a rectangle filled with one
//! device colour and never stroked, in page coordinates (EMU from the bottom-left corner of the
//! page, y up, as PDF draws). [`edge_strip`] places one against the left or right edge of a page,
//! measured from the top of the page as a printer measures a thumb tab. Writers turn a primitive
//! into their own operators; nothing here writes bytes.

#![forbid(unsafe_code)]

use tool_folio_core::{Emu, FolioError, Ink, Result};

/// A rectangle filled with one device colour, with no stroke, in page coordinates: the origin is
/// the lower-left corner, in EMU from the bottom-left corner of the page.
///
/// A value always has a positive width and height, a non-negative origin, and edges that do not
/// overflow (checked by [`FillRect::new`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FillRect {
    x: Emu,
    y: Emu,
    w: Emu,
    h: Emu,
    ink: Ink,
}

impl FillRect {
    /// A filled rectangle with lower-left corner `origin` and size `size`.
    ///
    /// # Errors
    /// `Invalid` for a width or height that is not positive or an origin below zero; `Limit` when
    /// an edge overflows.
    pub fn new(origin: (Emu, Emu), size: (Emu, Emu), ink: Ink) -> Result<Self> {
        if size.0 <= Emu::ZERO || size.1 <= Emu::ZERO {
            return Err(FolioError::Invalid(
                "filled rectangle size must be positive",
            ));
        }
        if origin.0 < Emu::ZERO || origin.1 < Emu::ZERO {
            return Err(FolioError::Invalid("filled rectangle lies off the page"));
        }
        origin.0.checked_add(size.0)?;
        origin.1.checked_add(size.1)?;
        Ok(Self {
            x: origin.0,
            y: origin.1,
            w: size.0,
            h: size.1,
            ink,
        })
    }

    /// Left edge.
    #[must_use]
    pub fn x(&self) -> Emu {
        self.x
    }

    /// Bottom edge.
    #[must_use]
    pub fn y(&self) -> Emu {
        self.y
    }

    /// Width.
    #[must_use]
    pub fn w(&self) -> Emu {
        self.w
    }

    /// Height.
    #[must_use]
    pub fn h(&self) -> Emu {
        self.h
    }

    /// Fill colour.
    #[must_use]
    pub fn ink(&self) -> Ink {
        self.ink
    }

    /// Right edge (`x + w`, checked when the rectangle was made).
    #[must_use]
    pub fn right(&self) -> Emu {
        self.x.checked_add(self.w).unwrap_or(self.x)
    }

    /// Top edge (`y + h`, checked when the rectangle was made).
    #[must_use]
    pub fn top(&self) -> Emu {
        self.y.checked_add(self.h).unwrap_or(self.y)
    }

    /// Whether the rectangle lies inside a page of `width` by `height` (edges may touch).
    #[must_use]
    pub fn within(&self, width: Emu, height: Emu) -> bool {
        self.right() <= width && self.top() <= height
    }
}

/// The vertical edge of a page a strip is drawn against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// The left edge (`x = 0`).
    Left,
    /// The right edge (`x = page width`).
    Right,
}

/// A strip against one vertical edge of a `page` (width, height): `width` wide, `height` high, its
/// top edge `top` below the top of the page.
///
/// # Errors
/// `Invalid` when a size is not positive, `top` is below zero, or the strip would leave the page
/// (wider than the page, or reaching below its bottom edge); `Limit` on overflow.
pub fn edge_strip(
    page: (Emu, Emu),
    edge: Edge,
    (width, top, height): (Emu, Emu, Emu),
    ink: Ink,
) -> Result<FillRect> {
    if width <= Emu::ZERO || height <= Emu::ZERO {
        return Err(FolioError::Invalid(
            "filled rectangle size must be positive",
        ));
    }
    if top < Emu::ZERO || width > page.0 || top.checked_add(height)? > page.1 {
        return Err(FolioError::Invalid("edge strip runs off the page"));
    }
    let x = match edge {
        Edge::Left => Emu::ZERO,
        Edge::Right => page.0.checked_sub(width)?,
    };
    let y = page.1.checked_sub(top)?.checked_sub(height)?;
    FillRect::new((x, y), (width, height), ink)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn pts(n: i64) -> Emu {
        Emu::from_points(n).unwrap()
    }

    // REQ: FOLIO-REQ-175
    #[test]
    fn a_rectangle_keeps_its_corner_size_and_colour() {
        let r = FillRect::new((pts(10), pts(20)), (pts(30), pts(40)), Ink::Rgb(1, 2, 3)).unwrap();
        assert_eq!(
            (r.x(), r.y(), r.w(), r.h()),
            (pts(10), pts(20), pts(30), pts(40))
        );
        assert_eq!((r.right(), r.top()), (pts(40), pts(60)));
        assert_eq!(r.ink(), Ink::Rgb(1, 2, 3));
        assert!(r.within(pts(40), pts(60)));
        assert!(!r.within(pts(39), pts(60)));
        assert!(!r.within(pts(40), pts(59)));
    }

    // REQ: FOLIO-REQ-175
    #[test]
    fn an_empty_or_negative_rectangle_is_refused() {
        let g = Ink::Gray(0);
        for size in [
            (Emu::ZERO, pts(1)),
            (pts(1), Emu::ZERO),
            (pts(-1), pts(1)),
            (pts(1), pts(-1)),
        ] {
            assert!(matches!(
                FillRect::new((Emu::ZERO, Emu::ZERO), size, g),
                Err(FolioError::Invalid(_))
            ));
        }
        assert!(matches!(
            FillRect::new((pts(-1), Emu::ZERO), (pts(1), pts(1)), g),
            Err(FolioError::Invalid(_))
        ));
        assert!(matches!(
            FillRect::new((Emu::ZERO, pts(-1)), (pts(1), pts(1)), g),
            Err(FolioError::Invalid(_))
        ));
    }

    // REQ: FOLIO-REQ-175
    #[test]
    fn an_overflowing_edge_is_an_error_not_a_panic() {
        let big = Emu::from_raw(i64::MAX);
        assert!(FillRect::new((big, Emu::ZERO), (pts(1), pts(1)), Ink::Gray(0)).is_err());
        assert!(FillRect::new((Emu::ZERO, big), (pts(1), pts(1)), Ink::Gray(0)).is_err());
    }

    // REQ: FOLIO-REQ-175
    #[test]
    fn a_right_strip_touches_the_right_edge_measured_from_the_top() {
        // A 612 by 792 page, a strip 18 wide whose top is 72 below the top of the page, 144 high.
        let r = edge_strip(
            (pts(612), pts(792)),
            Edge::Right,
            (pts(18), pts(72), pts(144)),
            Ink::Gray(128),
        )
        .unwrap();
        assert_eq!((r.x(), r.right()), (pts(594), pts(612)));
        assert_eq!((r.y(), r.top()), (pts(576), pts(720)));
        assert_eq!(r.ink(), Ink::Gray(128));
    }

    // REQ: FOLIO-REQ-175
    #[test]
    fn a_left_strip_starts_at_zero() {
        let r = edge_strip(
            (pts(612), pts(792)),
            Edge::Left,
            (pts(18), Emu::ZERO, pts(792)),
            Ink::Gray(0),
        )
        .unwrap();
        assert_eq!(
            (r.x(), r.y(), r.w(), r.h()),
            (Emu::ZERO, Emu::ZERO, pts(18), pts(792))
        );
    }

    // REQ: FOLIO-REQ-175
    #[test]
    fn a_strip_that_leaves_the_page_is_refused() {
        let page = (pts(612), pts(792));
        let g = Ink::Gray(0);
        for geom in [
            (pts(18), pts(700), pts(100)),
            (pts(18), pts(-1), pts(100)),
            (pts(613), Emu::ZERO, pts(10)),
            (Emu::ZERO, Emu::ZERO, pts(10)),
            (pts(18), Emu::ZERO, Emu::ZERO),
        ] {
            assert!(
                matches!(
                    edge_strip(page, Edge::Right, geom, g),
                    Err(FolioError::Invalid(_))
                ),
                "{geom:?}"
            );
        }
        // Exactly the page height is fine.
        assert!(edge_strip(page, Edge::Right, (pts(18), Emu::ZERO, pts(792)), g).is_ok());
    }
}

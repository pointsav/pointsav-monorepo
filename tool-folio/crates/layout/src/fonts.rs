// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Font faces used for measuring: a standard-14 face or a parsed TrueType font.

use crate::tree::{Family, FontSlot};
use tool_folio_core::{Emu, FolioError, Limits, Result};
use tool_folio_font::{check_embedding, Font, MissingGlyph, Std14};
use tool_folio_fonts_tinos as tinos;

/// Helvetica and Helvetica-Bold ascender and descender in 1/1000 em (Adobe AFM).
const STD_ASCENT: i64 = 718;
const STD_DESCENT: i64 = 207;

/// One face.
#[derive(Clone, Debug)]
pub enum Face<'a> {
    /// A standard-14 face (metrics built in, nothing embedded).
    Std14(Std14),
    /// A parsed TrueType font (embedded by the backend).
    TrueType(Font<'a>),
}

/// The faces of one family: regular and bold, and optionally italic and bold italic.
#[derive(Clone, Debug)]
pub struct FaceSet<'a> {
    regular: Face<'a>,
    bold: Face<'a>,
    italic: Option<Face<'a>>,
    bold_italic: Option<Face<'a>>,
}

impl<'a> FaceSet<'a> {
    /// Upright faces only: italic text falls back to regular and bold italic to bold (counted in
    /// [`PageTree::fallback_faces`](crate::PageTree)).
    #[must_use]
    pub fn new(regular: Face<'a>, bold: Face<'a>) -> Self {
        Self {
            regular,
            bold,
            italic: None,
            bold_italic: None,
        }
    }

    /// Add the italic and bold italic faces.
    #[must_use]
    pub fn with_italics(mut self, italic: Face<'a>, bold_italic: Face<'a>) -> Self {
        self.italic = Some(italic);
        self.bold_italic = Some(bold_italic);
        self
    }

    /// Helvetica, Helvetica-Bold, Helvetica-Oblique and Helvetica-BoldOblique.
    #[must_use]
    pub fn std14() -> Self {
        Self::new(
            Face::Std14(Std14::Helvetica),
            Face::Std14(Std14::HelveticaBold),
        )
        .with_italics(
            Face::Std14(Std14::HelveticaOblique),
            Face::Std14(Std14::HelveticaBoldOblique),
        )
    }

    /// The four bundled Tinos faces (Regular, Bold, Italic, Bold Italic), each checked with
    /// `check_embedding` (subsetting included).
    ///
    /// # Errors
    /// The font parser's error if a bundled face does not parse within `limits`, or
    /// `Unsupported` if its licence flags forbid embedding.
    pub fn tinos(limits: &Limits) -> Result<FaceSet<'static>> {
        let load = |face| -> Result<Face<'static>> {
            let font = Font::parse(tinos::bytes(face), limits)?;
            check_embedding(&font, true)?;
            Ok(Face::TrueType(font))
        };
        Ok(
            FaceSet::new(load(tinos::Face::Regular)?, load(tinos::Face::Bold)?)
                .with_italics(load(tinos::Face::Italic)?, load(tinos::Face::BoldItalic)?),
        )
    }

    /// The face for a weight and slant, and whether it is a fallback for the exact one.
    fn pick(&self, bold: bool, italic: bool) -> (&Face<'a>, bool) {
        match (bold, italic) {
            (false, false) => (&self.regular, false),
            (true, false) => (&self.bold, false),
            (false, true) => self
                .italic
                .as_ref()
                .map_or((&self.regular, true), |f| (f, false)),
            (true, true) => self
                .bold_italic
                .as_ref()
                .map_or((&self.bold, true), |f| (f, false)),
        }
    }
}

/// The faces of a document: a sans set, and optionally a serif set. Text in the serif family
/// uses the sans set when there is no serif set.
#[derive(Clone, Debug)]
pub struct Fonts<'a> {
    sans: FaceSet<'a>,
    serif: Option<FaceSet<'a>>,
}

/// Width of one character: advance and units per em, and whether it is a substitute.
pub(crate) struct Advance {
    pub(crate) units: i64,
    pub(crate) per_em: i64,
    pub(crate) substituted: bool,
}

impl<'a> Fonts<'a> {
    /// Helvetica with its bold, oblique and bold oblique faces (nothing embedded).
    #[must_use]
    pub fn std14() -> Self {
        Self {
            sans: FaceSet::std14(),
            serif: None,
        }
    }

    /// The bundled serif: the four Tinos faces for both families, the metric-compatible stand-in
    /// for Times New Roman. A PDF embeds these faces; a DOCX document names
    /// [`tinos::SUBSTITUTE_FOR`] instead (see `tool-folio-fonts-tinos`). The embedding permission
    /// of every face is checked (`fsType`, subsetting included).
    ///
    /// # Errors
    /// The font parser's error if a bundled face does not parse within `limits`, or
    /// `Unsupported` if its licence flags forbid embedding.
    pub fn tinos(limits: &Limits) -> Result<Fonts<'static>> {
        Ok(Fonts {
            sans: FaceSet::tinos(limits)?,
            serif: None,
        })
    }

    /// Helvetica for the sans family and the bundled Tinos for the serif family: what a document
    /// whose roles choose both families needs. Faces that no text uses are not written to a PDF.
    ///
    /// # Errors
    /// As [`Fonts::tinos`].
    pub fn std14_with_tinos(limits: &Limits) -> Result<Fonts<'static>> {
        Ok(Fonts {
            sans: FaceSet::std14(),
            serif: Some(FaceSet::tinos(limits)?),
        })
    }

    /// Any two faces; no italic (see [`FaceSet::new`]).
    #[must_use]
    pub fn new(regular: Face<'a>, bold: Face<'a>) -> Self {
        Self {
            sans: FaceSet::new(regular, bold),
            serif: None,
        }
    }

    /// A sans set and a serif set.
    #[must_use]
    pub fn from_sets(sans: FaceSet<'a>, serif: FaceSet<'a>) -> Self {
        Self {
            sans,
            serif: Some(serif),
        }
    }

    /// The face used for `slot`: the exact face when the set has it, else the fallback of
    /// [`FaceSet::new`].
    #[must_use]
    pub fn face(&self, slot: FontSlot) -> &Face<'a> {
        self.pick(slot).0
    }

    /// True when `slot` has no face of its own and [`Fonts::face`] returns a fallback.
    #[must_use]
    pub fn is_fallback(&self, slot: FontSlot) -> bool {
        self.pick(slot).1
    }

    fn pick(&self, slot: FontSlot) -> (&Face<'a>, bool) {
        let set = match slot.family {
            Family::Sans => &self.sans,
            Family::Serif => self.serif.as_ref().unwrap_or(&self.sans),
        };
        set.pick(slot.bold, slot.italic)
    }

    /// Width of `c` in `slot` at `size`, rounded to whole EMU.
    pub(crate) fn width(
        &self,
        slot: FontSlot,
        c: char,
        size: Emu,
        policy: MissingGlyph,
    ) -> Result<(Emu, bool)> {
        let a = self.face(slot).advance(c, policy)?;
        Ok((
            Emu::from_ratio(a.units, size.raw(), a.per_em)?,
            a.substituted,
        ))
    }

    /// Ascent and descent of `slot` at `size`.
    pub(crate) fn extents(&self, slot: FontSlot, size: Emu) -> Result<(Emu, Emu)> {
        let (asc, desc, per_em) = self.face(slot).extents()?;
        Ok((
            Emu::from_ratio(asc, size.raw(), per_em)?,
            Emu::from_ratio(desc, size.raw(), per_em)?,
        ))
    }

    /// True when `slot` can draw `c` without substitution.
    pub(crate) fn has(&self, slot: FontSlot, c: char) -> bool {
        self.face(slot).has(c)
    }
}

impl Face<'_> {
    fn advance(&self, c: char, policy: MissingGlyph) -> Result<Advance> {
        match self {
            Self::Std14(f) => match (f.width(c), policy) {
                (Some(w), _) => Ok(Advance::exact(i64::from(w), 1000)),
                (None, MissingGlyph::Notdef) => {
                    Ok(Advance::substitute(i64::from(f.advance(c)), 1000))
                }
                (None, MissingGlyph::Reject) => Err(missing()),
            },
            Self::TrueType(f) => {
                let per_em = i64::from(f.units_per_em());
                match (f.glyph_for(c), policy) {
                    (Some(g), _) => Ok(Advance::exact(i64::from(f.advance(g)?), per_em)),
                    (None, MissingGlyph::Notdef) => {
                        Ok(Advance::substitute(i64::from(f.advance(0)?), per_em))
                    }
                    (None, MissingGlyph::Reject) => Err(missing()),
                }
            }
        }
    }

    /// Ascent, descent (positive) and units per em.
    fn extents(&self) -> Result<(i64, i64, i64)> {
        match self {
            Self::Std14(_) => Ok((STD_ASCENT, STD_DESCENT, 1000)),
            Self::TrueType(f) => {
                let per_em = i64::from(f.units_per_em());
                if per_em == 0 {
                    return Err(FolioError::Malformed("font has zero units per em"));
                }
                let asc = i64::from(f.ascent()).max(0);
                let desc = i64::from(f.descent()).abs();
                Ok((asc, desc, per_em))
            }
        }
    }

    fn has(&self, c: char) -> bool {
        match self {
            Self::Std14(f) => f.width(c).is_some(),
            Self::TrueType(f) => f.glyph_for(c).is_some(),
        }
    }
}

impl Advance {
    fn exact(units: i64, per_em: i64) -> Self {
        Self {
            units,
            per_em,
            substituted: false,
        }
    }
    fn substitute(units: i64, per_em: i64) -> Self {
        Self {
            units,
            per_em,
            substituted: true,
        }
    }
}

fn missing() -> FolioError {
    FolioError::Unsupported("character not in font")
}

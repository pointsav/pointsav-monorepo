// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The `PageTree`: pages of positioned draw items, link annotations and named destinations.
//!
//! Coordinates in a finished tree use the PDF convention (origin at the bottom-left corner of
//! the page, y upwards, [`Emu`]), so a backend can pass them to a content stream unchanged. A
//! text item's `(x, y)` is its baseline origin; a rectangle's is its lower-left corner.

use tool_folio_core::{Emu, Ink, Result};
use tool_folio_ir::{Align, ImageFormat, Margins};

/// Which part of a section a node belongs to (the second component of a [`NodeId`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Area {
    /// The section's `blocks`.
    Body = 0,
    /// The section's `header`.
    Header = 1,
    /// The section's `footer`.
    Footer = 2,
}

/// A stable index path into the IR: `[section, area, block, ...]`. The next components depend
/// on the block: an inline index for a paragraph or heading, an item then an inline index for a
/// list, a row then a cell index for a table. Every prefix names an ancestor (the table is
/// `[s, a, b]` and its row `[s, a, b, r]`), so a tagged-PDF writer can rebuild the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId {
    path: [u32; 5],
    len: u8,
}

fn index(i: usize) -> u32 {
    u32::try_from(i).unwrap_or(u32::MAX)
}

impl NodeId {
    /// The block at `block` in `area` of section `section`.
    #[must_use]
    pub fn block(section: usize, area: Area, block: usize) -> Self {
        Self {
            path: [index(section), area as u32, index(block), 0, 0],
            len: 3,
        }
    }

    /// The child at `i`. A node already five components deep is returned unchanged.
    #[must_use]
    pub fn child(self, i: usize) -> Self {
        let mut n = self;
        if let Some(slot) = n.path.get_mut(usize::from(n.len)) {
            *slot = index(i);
            n.len = n.len.saturating_add(1);
        }
        n
    }

    /// The path components.
    #[must_use]
    pub fn path(&self) -> &[u32] {
        self.path.get(..usize::from(self.len)).unwrap_or(&[])
    }

    /// The parent node, or `None` for a block.
    #[must_use]
    pub fn parent(&self) -> Option<Self> {
        (self.len > 3).then(|| Self {
            path: self.path,
            len: self.len.saturating_sub(1),
        })
    }
}

/// The structure role of an item or node, for tagged PDF.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StructRole {
    /// Body text of a paragraph.
    Paragraph,
    /// A heading of the given level, 1 to 6.
    Heading(u8),
    /// A list item (its marker and its text).
    ListItem,
    /// A table: the role of the `[s, a, b]` node.
    Table,
    /// A table row: the role of the `[s, a, b, r]` node.
    TableRow,
    /// A table cell (its text).
    TableCell,
    /// Content of a section header.
    Header,
    /// Content of a section footer.
    Footer,
    /// A hyperlink (its text).
    Link,
    /// A figure: an image with alternative text.
    Figure,
    /// Decoration outside the logical structure (cell borders, highlight rectangles, decorative
    /// images).
    Artifact,
}

/// A font family: the sans faces a `Fonts` is built on, or its serif faces. A `Fonts` that has
/// no serif faces draws serif text with the sans ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Family {
    /// The default faces (standard-14 Helvetica unless the caller chose others).
    #[default]
    Sans,
    /// The serif faces (the bundled Tinos, which a DOCX document names Times New Roman).
    Serif,
}

/// Which face an item uses: a family and a weight and slant. The backend maps it to its own font
/// handle; a `Fonts` without the exact face falls back (see [`crate::Fonts::face`]).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FontSlot {
    /// The family.
    pub family: Family,
    /// The bold weight.
    pub bold: bool,
    /// The italic (oblique) slant.
    pub italic: bool,
}

/// `Regular`, `Bold`, `Italic` and `BoldItalic` for the sans faces (the names the dump used before
/// there were more), with `Serif` in front for the serif ones.
impl core::fmt::Debug for FontSlot {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let family = match self.family {
            Family::Sans => "",
            Family::Serif => "Serif",
        };
        let face = match (self.bold, self.italic) {
            (false, false) => "Regular",
            (true, false) => "Bold",
            (false, true) => "Italic",
            (true, true) => "BoldItalic",
        };
        write!(f, "{family}{face}")
    }
}

impl FontSlot {
    /// The same family, upright and regular weight.
    #[must_use]
    pub const fn upright(self) -> Self {
        Self {
            family: self.family,
            bold: false,
            italic: false,
        }
    }

    /// Regular sans.
    pub const REGULAR: Self = Self::sans(false, false);
    /// Bold sans.
    pub const BOLD: Self = Self::sans(true, false);
    /// Italic sans.
    pub const ITALIC: Self = Self::sans(false, true);
    /// Bold italic sans.
    pub const BOLD_ITALIC: Self = Self::sans(true, true);

    /// A sans slot.
    #[must_use]
    pub const fn sans(bold: bool, italic: bool) -> Self {
        Self {
            family: Family::Sans,
            bold,
            italic,
        }
    }

    /// All eight slots in a fixed order: the four sans slots, then the four serif ones.
    pub const ALL: [Self; 8] = [
        Self::sans(false, false),
        Self::sans(true, false),
        Self::sans(false, true),
        Self::sans(true, true),
        Self::serif(false, false),
        Self::serif(true, false),
        Self::serif(false, true),
        Self::serif(true, true),
    ];

    /// A serif slot.
    #[must_use]
    pub const fn serif(bold: bool, italic: bool) -> Self {
        Self {
            family: Family::Serif,
            bold,
            italic,
        }
    }
}

/// A run of text on one baseline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextItem {
    /// The face.
    pub font: FontSlot,
    /// Font size.
    pub size: Emu,
    /// Fill colour.
    pub ink: Ink,
    /// Advance width of `text` as laid out.
    pub width: Emu,
    /// Height of the em box above the baseline.
    pub ascent: Emu,
    /// Depth of the em box below the baseline.
    pub descent: Emu,
    /// The characters to show; trailing spaces and line terminators are not included.
    pub text: String,
    /// True when the line this item ends was broken at a space or line terminator that is not
    /// drawn. Text of consecutive lines is joined with one space only then; a line broken inside
    /// a word, after a hyphen or in a long address is joined with none.
    pub space_after: bool,
}

/// A filled and/or stroked rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RectItem {
    /// Width.
    pub w: Emu,
    /// Height.
    pub h: Emu,
    /// Fill colour, if filled.
    pub fill: Option<Ink>,
    /// Stroke colour and width, if stroked.
    pub stroke: Option<(Ink, Emu)>,
}

/// A horizontal rule: a stroked line segment from the item's position to the right by `w`,
/// centred on the item's `y`. Always an artifact in tagged output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineItem {
    /// Length.
    pub w: Emu,
    /// Stroke width.
    pub weight: Emu,
    /// Stroke colour.
    pub ink: Ink,
}

/// An image drawn at the item's position (its lower-left corner).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageItem {
    /// Index into [`PageTree::images`].
    pub source: usize,
    /// Drawn width.
    pub w: Emu,
    /// Drawn height.
    pub h: Emu,
    /// Alternative text (empty for a decorative image).
    pub alt: String,
}

/// What an item draws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemKind {
    /// Text.
    Text(TextItem),
    /// A rectangle.
    Rect(RectItem),
    /// An image.
    Image(ImageItem),
    /// A horizontal rule (a table rule or an underline).
    Line(LineItem),
}

/// One distinct image file of a document, shared by every item that draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageSource {
    /// SHA-256 of `data`.
    pub hash: [u8; 32],
    /// The encoding.
    pub format: ImageFormat,
    /// The file bytes.
    pub data: Vec<u8>,
}

/// One positioned draw item. Items are in paint order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// The IR node it came from.
    pub node: NodeId,
    /// Its structure role.
    pub role: StructRole,
    /// Horizontal position (see the module notes).
    pub x: Emu,
    /// Vertical position (see the module notes).
    pub y: Emu,
    /// What to draw.
    pub kind: ItemKind,
    /// True for an item of a table header row repeated on a continuation page, so tagged PDF
    /// can leave it out of the structure tree (it duplicates content shown earlier).
    pub repeated: bool,
}

/// A rectangle in page coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoxRect {
    /// Left edge.
    pub x: Emu,
    /// Bottom edge.
    pub y: Emu,
    /// Width.
    pub w: Emu,
    /// Height.
    pub h: Emu,
}

/// Where a link goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// An external address, exactly as written in the IR (the backend checks the scheme).
    Uri(String),
    /// A named destination of this tree.
    Named(String),
}

/// A link annotation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkAnnot {
    /// The IR node of the link text.
    pub node: NodeId,
    /// The clickable area.
    pub rect: BoxRect,
    /// The target.
    pub target: LinkTarget,
}

/// A named destination: a position on a page, at the top of the line holding the anchor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedDest {
    /// The anchor name.
    pub name: String,
    /// Zero-based page index.
    pub page: usize,
    /// Horizontal position.
    pub x: Emu,
    /// Vertical position, from the bottom page edge.
    pub y: Emu,
}

/// One laid-out page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    /// Page width.
    pub width: Emu,
    /// Page height.
    pub height: Emu,
    /// The uniform margin of the page setup. It is the margin on all four sides unless the section
    /// has its own per-side margins; [`Page::margins`] always says what was used.
    pub margin: Emu,
    /// The margin on each side; every item lies inside the margin box.
    pub margins: Margins,
    /// Zero-based index of the IR section.
    pub section: usize,
    /// The page number shown by a page field (restarts when the section asks for it).
    pub label: u32,
    /// Draw items in paint order.
    pub items: Vec<Item>,
    /// Link annotations.
    pub links: Vec<LinkAnnot>,
    /// The coloured band on the page edge (a printed tab edge, `Section::edge_band`) resolved to
    /// this page: the side chosen for its position in the file, in page coordinates. Not an item:
    /// it is a pure drawing outside the logical structure, painted under everything else.
    pub edge_band: Option<tool_folio_draw::FillRect>,
}

impl Page {
    /// The margin box (content area) in page coordinates.
    ///
    /// # Errors
    /// `Limit` on length overflow.
    pub fn content_box(&self) -> Result<BoxRect> {
        Ok(BoxRect {
            x: self.margins.left,
            y: self.margins.bottom,
            w: self.margins.text_width(self.width)?,
            h: self.margins.text_height(self.height)?,
        })
    }
}

/// The result of layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageTree {
    /// Pages in order.
    pub pages: Vec<Page>,
    /// Named destinations in document order, unique by name.
    pub dests: Vec<NamedDest>,
    /// Characters laid out with a substitute width because the font lacks them (always 0 under
    /// `MissingGlyph::Reject`, which fails instead).
    pub substituted: usize,
    /// The body blocks that were laid out, in document order, with their kind. Gives structure
    /// consumers (tagged PDF) what the item nodes alone cannot say: whether `[s, 0, b, x, y]` is a
    /// list item or a table cell, and which blocks are headings (also those made only of links).
    pub blocks: Vec<BlockInfo>,
    /// The distinct image files the items draw, in order of first use.
    pub images: Vec<ImageSource>,
    /// Text items drawn with a face other than the one asked for, because the `Fonts` has no
    /// italic face (italic falls back to upright, bold italic to bold).
    pub fallback_faces: usize,
}

/// What kind of IR block a body block was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockKind {
    /// A paragraph, or a field shown as a paragraph.
    Paragraph,
    /// A heading of the given level, 1 to 6.
    Heading(u8),
    /// A list. Items are `[s, 0, b, item]` (the marker text) and `[s, 0, b, item, inline]`.
    List {
        /// Numbered (true) or bulleted (false).
        ordered: bool,
    },
    /// A table. Row `r`, cell `c` is `[s, 0, b, r, c]`.
    Table(TableInfo),
    /// A table of contents. Entry `e` is `[s, 0, b, e]`.
    Toc,
    /// An image: one item with the block's node.
    Image,
}

/// The grid of a table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableInfo {
    /// Leading rows that are header rows.
    pub header_rows: u32,
    /// The column span of every cell, per row.
    pub spans: Vec<Vec<u32>>,
    /// Width of every column after resolving the table's column specs; empty when the table has
    /// none (the columns are then equal).
    pub widths: Vec<Emu>,
    /// The alignment each column asks for, as the table's column specs say; empty when the table
    /// has none. `None` follows the content.
    pub aligns: Vec<Option<Align>>,
}

/// A laid-out body block: its node (`[section, 0, block]`) and kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockInfo {
    /// The block's node.
    pub node: NodeId,
    /// What it was.
    pub kind: BlockKind,
}

impl Item {
    /// Move an item from fragment coordinates (origin at the top-left of the content box, y
    /// downwards, rectangles anchored at their top edge) to page coordinates.
    pub(crate) fn placed(&self, dx: Emu, dy: Emu, page_h: Emu) -> Result<Item> {
        let top = dy.checked_add(self.y)?;
        let y = match &self.kind {
            ItemKind::Text(_) | ItemKind::Line(_) => page_h.checked_sub(top)?,
            ItemKind::Rect(r) => page_h.checked_sub(top.checked_add(r.h)?)?,
            ItemKind::Image(i) => page_h.checked_sub(top.checked_add(i.h)?)?,
        };
        Ok(Item {
            x: dx.checked_add(self.x)?,
            y,
            ..self.clone()
        })
    }
}

impl LinkAnnot {
    /// As [`Item::placed`], for a link rectangle anchored at its top edge.
    pub(crate) fn placed(&self, dx: Emu, dy: Emu, page_h: Emu) -> Result<LinkAnnot> {
        let top = dy.checked_add(self.rect.y)?;
        Ok(LinkAnnot {
            node: self.node,
            rect: BoxRect {
                x: dx.checked_add(self.rect.x)?,
                y: page_h.checked_sub(top.checked_add(self.rect.h)?)?,
                w: self.rect.w,
                h: self.rect.h,
            },
            target: self.target.clone(),
        })
    }
}

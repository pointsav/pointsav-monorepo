// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The glue from a document to PDF bytes: layout, then one page of content per laid-out page
//! (task F5.5). Fonts are registered from the `Fonts` of the layout, so the faces that measured
//! the text are the faces that draw it.

use crate::content::{ArtifactKind, Content};
use crate::doc::PdfDoc;
use crate::image::ImageId;
use crate::nav::{validate_uri, Bookmark, Dest, Info, Link, LinkTarget, Rect};
use crate::pdfa::PdfA;
use crate::structure::{link_texts, Builder, Mark};
use crate::text::{FontId, TextPolicy};
use std::collections::BTreeMap;
use tool_folio_core::{Emu, FolioError, Ink, Limits, Result};
use tool_folio_font::MissingGlyph;
use tool_folio_ir::{Document, Meta};
use tool_folio_layout::{
    headings, layout, Face, FontSlot, Fonts, HeadingRef, ImageSource, ItemKind, LineItem,
    LinkAnnot, NodeId, Options, Page, PageTree, RectItem, TextItem, Theme,
};

/// Options for [`render_pdf`]. Nothing here is read from a clock or the environment.
#[derive(Clone, Debug)]
#[allow(clippy::struct_excessive_bools)] // one switch per output feature, as the callers set them
pub struct RenderOptions {
    /// Resource limits for layout and the writer.
    pub limits: Limits,
    /// What to do with a character the font cannot draw.
    pub missing_glyph: MissingGlyph,
    /// Creation date `YYYY-MM-DD`; the date of the document metadata when `None`.
    pub creation_date: Option<String>,
    /// Subject for the information dictionary.
    pub subject: Option<String>,
    /// Keywords for the information dictionary.
    pub keywords: Option<String>,
    /// Creating application; `tool-folio` when `None`.
    pub creator: Option<String>,
    /// Write the logical structure (tagged PDF): marked content, a structure tree, link
    /// annotations tied to it and the catalog entries assistive technology looks for. On by
    /// default; off gives a plain content stream with no tags at all.
    pub tagged: bool,
    /// Deflate (`/FlateDecode`) the colour and soft-mask planes the writer builds for images with
    /// alpha. On by default: those planes are raw pixels and otherwise dominate the file. Output
    /// bytes still depend only on the inputs.
    pub compress: bool,
    /// Deflate page content streams, embedded font programs and `ToUnicode` maps (each only when
    /// that makes it smaller). Off by default: content streams are small next to the fonts and
    /// images, tests and reviewers read them as plain text, and a stored stream can be audited
    /// without a decoder. Turn it on for the smallest file.
    pub compress_content: bool,
    /// Write PDF/A-2b or PDF/A-3b: XMP metadata, an sRGB output intent, a modify date and the print
    /// flag on links. `None` (the default) writes none of that and the bytes are unchanged. The
    /// document must then use embedded TrueType faces for all its text (a standard-14 face is
    /// `Unsupported` as soon as a page draws with it) and no `DeviceCMYK` colour, and its metadata
    /// must be text XML can carry; see `PdfDoc::set_pdfa`. This is not a conformance claim.
    pub pdfa: Option<PdfA>,
    /// Opt in to the PDF/UA checks the writer can make (default off). With `tagged` on, a missing
    /// title or language, a first heading that is not `H1`, a heading more than one level deeper
    /// than the one before, and a table without a header row are each `Invalid`; with `pdfa` also
    /// set, the XMP packet then carries the PDF/UA-1 identification (`pdfuaid:part` 1). Passing
    /// these checks is not PDF/UA conformance and no conformance is claimed.
    pub pdfua: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            limits: Limits::default(),
            missing_glyph: MissingGlyph::Reject,
            creation_date: None,
            subject: None,
            keywords: None,
            creator: None,
            tagged: true,
            compress: true,
            compress_content: false,
            pdfa: None,
            pdfua: false,
        }
    }
}

/// Lay out `doc` and write it as a PDF. Pages, text, rectangles, links, named destinations and
/// an outline built from the headings come from the laid-out tree; the information dictionary
/// comes from the document metadata and `opts`.
///
/// # Errors
/// Whatever layout reports, plus the writer's errors (a bad URI scheme in a link, a font that
/// forbids embedding, limits).
pub fn render_pdf(
    doc: &Document,
    fonts: &Fonts<'_>,
    theme: &Theme,
    opts: &RenderOptions,
) -> Result<Vec<u8>> {
    let lay = Options {
        limits: opts.limits,
        missing_glyph: opts.missing_glyph,
    };
    let tree = layout(doc, fonts, theme, &lay)?;
    render_tree(&tree, &doc.meta, fonts, opts)
}

/// Write an already laid-out tree as a PDF. `fonts` must be the faces the tree was laid out
/// with.
///
/// # Errors
/// The writer's errors; see [`render_pdf`].
pub fn render_tree(
    tree: &PageTree,
    meta: &Meta,
    fonts: &Fonts<'_>,
    opts: &RenderOptions,
) -> Result<Vec<u8>> {
    let mut pdf = PdfDoc::new(opts.limits);
    pdf.set_compression(opts.compress, opts.compress_content);
    pdf.set_info(info(meta, opts))?;
    pdf.set_pdfa(opts.pdfa, opts.pdfua);
    pdf.pdfa_metadata_check()?;
    let ids = Faces::register(&mut pdf, fonts)?;
    let policy = match opts.missing_glyph {
        MissingGlyph::Reject => TextPolicy::Reject,
        MissingGlyph::Notdef => TextPolicy::Substitute,
    };
    let mut images: BTreeMap<usize, ImageId> = BTreeMap::new();
    let mut tags = opts.tagged.then(|| Builder::new(tree));
    let texts = if opts.tagged {
        link_texts(tree)
    } else {
        BTreeMap::new()
    };
    for (pi, page) in tree.pages.iter().enumerate() {
        let content = draw_page(
            &mut pdf,
            &ids,
            (page, pi),
            policy,
            tags.as_mut(),
            (&tree.images, &mut images),
        )?;
        let links = page
            .links
            .iter()
            .map(|l| link(l, texts.get(&l.node).map(|t| contents(t, opts))))
            .collect();
        pdf.add_page(page.width, page.height, &content, links)?;
    }
    if let Some(b) = tags {
        pdf.set_structure(b.finish(tree))?;
    }
    for d in &tree.dests {
        let dest = Dest {
            page: d.page,
            x: d.x,
            y: d.y,
        };
        pdf.add_named_dest(&d.name, dest)?;
    }
    let max_title = opts.limits.max_name_bytes().saturating_mul(8);
    pdf.set_outline(outline(&headings(tree), max_title))?;
    let runs = label_runs(tree);
    if runs != [(0, 1)] {
        pdf.set_page_labels(runs)?;
    }
    pdf.build()
}

fn info(meta: &Meta, opts: &RenderOptions) -> Info {
    let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
    Info {
        title: some(&meta.title),
        author: some(&meta.author),
        subject: opts.subject.clone(),
        keywords: opts.keywords.clone(),
        creator: opts.creator.clone(),
        creation_date: opts.creation_date.clone().or_else(|| some(&meta.date)),
        lang: some(&meta.lang),
    }
}

/// The PDF font behind each slot (a slot whose face equals an earlier one shares its font).
struct Faces {
    ids: BTreeMap<FontSlot, FontId>,
}

/// Same face: equal standard fonts, or TrueType fonts with the same file bytes.
fn same(a: &Face<'_>, b: &Face<'_>) -> bool {
    match (a, b) {
        (Face::Std14(x), Face::Std14(y)) => x == y,
        (Face::TrueType(x), Face::TrueType(y)) => x.data() == y.data(),
        _ => false,
    }
}

fn add_face(pdf: &mut PdfDoc, face: &Face<'_>) -> Result<FontId> {
    match face {
        Face::Std14(f) => Ok(pdf.add_std14(*f)),
        Face::TrueType(f) => pdf.add_truetype(f.data().to_vec()),
    }
}

impl Faces {
    /// Register the face of every slot, in the order of `FontSlot::ALL` (regular and bold sans
    /// first, so a document that uses neither italic nor serif gets the font numbers it always had).
    fn register(pdf: &mut PdfDoc, fonts: &Fonts<'_>) -> Result<Self> {
        let mut ids: BTreeMap<FontSlot, FontId> = BTreeMap::new();
        let mut done: Vec<(&Face<'_>, FontId)> = Vec::new();
        for slot in FontSlot::ALL {
            let face = fonts.face(slot);
            let id = if let Some((_, id)) = done.iter().find(|(f, _)| same(f, face)) {
                *id
            } else {
                let id = add_face(pdf, face)?;
                done.push((face, id));
                id
            };
            ids.insert(slot, id);
        }
        Ok(Self { ids })
    }

    fn id(&self, slot: FontSlot) -> Result<FontId> {
        self.ids
            .get(&slot)
            .copied()
            .ok_or(FolioError::Invalid("text item uses an unregistered font"))
    }
}

/// The `/Contents` of a link: its text, cut at a character boundary to the length of a bookmark
/// title when PDF/A is on (the text of a long link is repeated for every line it wraps over, and a
/// PDF/A string holds at most 32767 bytes). Without PDF/A the text is written whole, as before.
fn contents(text: &str, opts: &RenderOptions) -> String {
    if opts.pdfa.is_none() {
        return text.to_string();
    }
    let max = opts.limits.max_name_bytes().saturating_mul(8);
    truncate(text, max).to_string()
}

fn link(l: &LinkAnnot, contents: Option<String>) -> Link {
    Link {
        contents,
        rect: Rect {
            x: l.rect.x,
            y: l.rect.y,
            w: l.rect.w,
            h: l.rect.h,
        },
        target: match &l.target {
            tool_folio_layout::LinkTarget::Uri(u) => LinkTarget::Uri(u.clone()),
            tool_folio_layout::LinkTarget::Named(n) => LinkTarget::Named(n.clone()),
        },
    }
}

/// The content stream of one page: items in paint order. With a structure builder every item is
/// wrapped in marked content: a tagged sequence for logical content, an artifact for the rest.
fn draw_page(
    pdf: &mut PdfDoc,
    ids: &Faces,
    (page, pi): (&Page, usize),
    policy: TextPolicy,
    mut tags: Option<&mut Builder<'_>>,
    (sources, images): (&[ImageSource], &mut BTreeMap<usize, ImageId>),
) -> Result<Content> {
    let mut c = Content::new();
    let mut fill: Option<Ink> = None;
    draw_band(&mut c, page, tags.is_some())?;
    for it in &page.items {
        // A rectangle with neither fill nor stroke draws nothing, so it gets no marked content either (an
        // empty artifact sequence would only be noise in the stream). Tagging still hears of it: a table
        // cell's rectangle is what makes sure an empty cell has a structure element.
        if matches!(&it.kind, ItemKind::Rect(r) if r.fill.is_none() && r.stroke.is_none()) {
            if let Some(b) = tags.as_deref_mut() {
                let _ = b.classify(it);
            }
            continue;
        }
        let marked = match tags.as_deref_mut() {
            Some(b) => match b.classify(it) {
                Mark::Artifact(kind) => {
                    c.begin_artifact(kind)?;
                    true
                }
                Mark::Tagged(owner, tag) => {
                    let mcid = c.begin_tagged(&tag)?;
                    b.content(owner, pi, mcid);
                    true
                }
            },
            None => false,
        };
        match &it.kind {
            ItemKind::Text(t) => {
                if fill != Some(t.ink) {
                    c.set_fill(t.ink)?;
                    fill = Some(t.ink);
                }
                draw_text(pdf, &mut c, ids, t, (it.x, it.y), policy)?;
            }
            ItemKind::Rect(r) => draw_rect(&mut c, r, (it.x, it.y))?,
            ItemKind::Line(l) => draw_line(&mut c, l, (it.x, it.y))?,
            ItemKind::Image(im) => {
                let id = if let Some(id) = images.get(&im.source) {
                    *id
                } else {
                    let src = sources.get(im.source).ok_or(FolioError::Invalid(
                        "item refers to an image the tree does not hold",
                    ))?;
                    let id = pdf.add_image(&src.data)?;
                    images.insert(im.source, id);
                    id
                };
                c.draw_image(id, (it.x, it.y), (im.w, im.h))?;
            }
        }
        if marked {
            c.end_marked()?;
        }
    }
    Ok(c)
}

/// The tab edge (REQ-176), painted first, under everything, as a plain artifact in tagged output so it
/// never enters the structure tree. A page without a band writes nothing.
fn draw_band(c: &mut Content, page: &Page, tagged: bool) -> Result<()> {
    let Some(band) = &page.edge_band else {
        return Ok(());
    };
    if tagged {
        c.begin_artifact(ArtifactKind::Plain)?;
    }
    c.fill_rect(band)?;
    if tagged {
        c.end_marked()?;
    }
    Ok(())
}

fn draw_text(
    pdf: &mut PdfDoc,
    c: &mut Content,
    ids: &Faces,
    t: &TextItem,
    (x, y): (Emu, Emu),
    policy: TextPolicy,
) -> Result<()> {
    let font = ids.id(t.font)?;
    let run = pdf.encode_text(font, &t.text, policy)?;
    c.text(t.size, x, y, &run)
}

/// A horizontal rule: a stroked segment from `(x, y)` to the right, in its own graphics state.
fn draw_line(c: &mut Content, l: &LineItem, (x, y): (Emu, Emu)) -> Result<()> {
    c.save()?;
    c.set_stroke(l.ink)?;
    c.set_line_width(l.weight)?;
    c.move_to(x, y)?;
    c.line_to(x.checked_add(l.w)?, y)?;
    c.stroke();
    c.restore()
}

/// A rectangle: filled, stroked, or both, inside its own graphics state.
fn draw_rect(c: &mut Content, r: &RectItem, (x, y): (Emu, Emu)) -> Result<()> {
    c.save()?;
    if let Some(f) = r.fill {
        c.set_fill(f)?;
    }
    if let Some((ink, w)) = r.stroke {
        c.set_stroke(ink)?;
        c.set_line_width(w)?;
    }
    c.rect((x, y), (r.w, r.h))?;
    match (r.fill.is_some(), r.stroke.is_some()) {
        (true, true) => c.fill_stroke(),
        (true, false) => c.fill(),
        _ => c.stroke(),
    }
    c.restore()
}

/// The page label runs of a tree: a new run starts where a page's label is not the previous
/// page's label plus one (a section that restarts numbering).
fn label_runs(tree: &PageTree) -> Vec<(usize, u32)> {
    let mut runs: Vec<(usize, u32)> = Vec::new();
    let mut prev: Option<u32> = None;
    for (i, p) in tree.pages.iter().enumerate() {
        if prev.is_none_or(|q| q.checked_add(1) != Some(p.label)) {
            runs.push((i, p.label));
        }
        prev = Some(p.label);
    }
    runs
}

/// `s` cut to at most `max` bytes at a character boundary.
fn truncate(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while end > 0 && !s.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    s.get(..end).unwrap_or("")
}

/// The bookmark tree of a heading list. A heading nests under the nearest earlier heading of a
/// lower level, so a skipped level (1 then 3) still nests, and a lower level (3 then 1) returns
/// to the top. Titles longer than `max_title` bytes are cut at a character boundary.
fn outline(hs: &[HeadingRef], max_title: usize) -> Vec<Bookmark> {
    let mut i = 0_usize;
    nest(hs, &mut i, 0, max_title)
}

fn nest(hs: &[HeadingRef], i: &mut usize, parent: u8, max_title: usize) -> Vec<Bookmark> {
    let mut out = Vec::new();
    while let Some(h) = hs.get(*i) {
        if h.level <= parent {
            break;
        }
        *i = i.saturating_add(1);
        let children = nest(hs, i, h.level, max_title);
        out.push(Bookmark {
            title: truncate(&h.title, max_title).to_string(),
            dest: Dest {
                page: h.page,
                x: h.x,
                y: h.y,
            },
            children,
        });
    }
    out
}

/// A link the writer would refuse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadLink {
    /// Zero-based page index.
    pub page: usize,
    /// The IR node of the link text.
    pub node: NodeId,
    /// The address as written.
    pub target: String,
    /// Why it is refused.
    pub reason: &'static str,
}

/// The external links of `tree` that [`render_tree`] would refuse (a scheme other than http,
/// https or mailto, a space or non-ASCII character, an address that is too long). A failed
/// render reports only the reason; call this to find the links.
#[must_use]
pub fn bad_links(tree: &PageTree) -> Vec<BadLink> {
    let mut out = Vec::new();
    for (pi, page) in tree.pages.iter().enumerate() {
        for l in &page.links {
            let tool_folio_layout::LinkTarget::Uri(u) = &l.target else {
                continue;
            };
            if let Err(e) = validate_uri(u) {
                let reason = match e {
                    FolioError::Invalid(m)
                    | FolioError::Limit(m)
                    | FolioError::Malformed(m)
                    | FolioError::Unsupported(m) => m,
                };
                out.push(BadLink {
                    page: pi,
                    node: l.node,
                    target: u.clone(),
                    reason,
                });
            }
        }
    }
    out
}

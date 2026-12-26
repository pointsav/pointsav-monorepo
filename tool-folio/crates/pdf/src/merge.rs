// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Merging PDF files this crate wrote into one document (task F6, PDF assembly).
//!
//! Each part is read back with the strict reader of the `reader` module, so only files written by
//! [`crate::PdfDoc::build`] (and so by [`crate::render_pdf`] and by [`merge_pdfs`] itself) are
//! accepted. The parts are joined in the order given:
//!
//! - Every object a part's pages need (content streams, fonts and their programs, images, link
//!   annotations, structure elements) is copied unchanged apart from its object number; stream
//!   data is copied byte for byte, so page content and embedded fonts are what the part had.
//!   Only objects reachable from the part's pages, structure tree and destinations are copied (an
//!   object nothing refers to is dropped), and a part holding an action other than a `GoTo` or a
//!   `URI` in a plain link annotation is refused (see the `scan` module).
//! - One page tree holds every page, in part order.
//! - The outline has one entry per part (its title, leading to the part's first page) with the
//!   part's own outline nested under it, in order.
//! - Named destinations keep working inside their part: each name gets the prefix `partN:` (N
//!   counted from 1) in the name tree and in the part's `GoTo` link actions, so equal names in two
//!   parts do not collide. Links to explicit positions follow their page.
//! - Page labels: a part's own runs are moved to its first page; a part without labels continues
//!   the plain page count from its first page. None are written when no part has any.
//! - Tagged parts: one `Document` element holds each part's former `Document` element, retagged
//!   `Part`; the parent tree is rebuilt with each part's keys moved past the previous parts'.
//!   Parts that mix tagged and untagged files are refused rather than merged with a partial
//!   structure.
//! - The information dictionary, `/Lang` and (for PDF/A) the XMP packet and the sRGB output intent
//!   are written anew from [`MergeOptions`]; nothing is read from the clock. The parts' own
//!   information dictionaries, XMP packets and output intents are dropped.
//!
//! Output is a pure function of the parts and the options: the same input gives the same bytes.

use crate::binder::{
    binder_outline, binder_structure, binder_viewer, dest_bytes, prepare_binder, BinderPart,
    BinderState, Plan,
};
use crate::doc::PdfDoc;
use crate::nav::Info;
use crate::objects::Objects;
use crate::pdfa::{pdfa_entries, PdfA};
use crate::reader::{
    decode_literal, get, get_ref, is_type, read, write_dict, write_val, Dict, Obj, Parsed, Val,
};
use crate::scan::{actions, reachable, refs_in};
use crate::stamp::stamp_page;
use crate::syntax::{literal_string, text_string};
use crate::trees::{write_tree, Entry, MAX_ARRAY};
use core::fmt::Write;
use std::collections::{BTreeMap, BTreeSet};
use tool_folio_core::{FolioError, Limits, Result};

/// One part of a merged document: the bookmark title of the part and the bytes of a PDF written by
/// this crate.
#[derive(Clone, Copy, Debug)]
pub struct MergePart<'a> {
    /// Title of the part's top-level bookmark.
    pub title: &'a str,
    /// The part, as [`crate::render_pdf`] or [`crate::PdfDoc::build`] wrote it.
    pub bytes: &'a [u8],
}

/// Options for [`merge_pdfs`]. Nothing here is read from a clock or the environment.
#[derive(Clone, Debug, Default)]
pub struct MergeOptions {
    /// Limits for reading the parts and writing the result.
    pub limits: Limits,
    /// The information dictionary of the merged file (title, author, creation date, language and
    /// so on), checked as `PdfDoc::set_info` checks it; the parts' own are not used.
    pub info: Info,
    /// Write PDF/A structure (XMP packet, sRGB output intent, modify date). Every part must then
    /// have been written as PDF/A.
    pub pdfa: Option<PdfA>,
    /// Make the PDF/UA checks the merge can make (every part tagged, a title and a language) and,
    /// with `pdfa`, write the PDF/UA-1 identification.
    pub pdfua: bool,
}

pub(crate) const NOT_OURS: FolioError =
    FolioError::Unsupported("PDF has an entry tool-folio-pdf does not write");
pub(crate) const FOREIGN_REF: FolioError =
    FolioError::Unsupported("a part refers to an object the merge does not carry");

/// Catalog keys the writer emits.
const CATALOG_KEYS: [&str; 14] = [
    "Type",
    "Pages",
    "Names",
    "PageLabels",
    "Lang",
    "Outlines",
    "PageMode",
    "MarkInfo",
    "StructTreeRoot",
    "ViewerPreferences",
    "Metadata",
    "OutputIntents",
    // Written by `assemble_binder` only; a merge reads them and writes neither.
    "OpenAction",
    "PageLayout",
];
/// Page keys the writer emits (nothing is inherited from the page tree), and `Rotate`, which only
/// a file made outside the writer carries (a value other than 0, 90, 180 and 270 is refused).
const PAGE_KEYS: [&str; 9] = [
    "Type",
    "Parent",
    "MediaBox",
    "Resources",
    "Contents",
    "Annots",
    "StructParents",
    "Tabs",
    "Rotate",
];
const OUTLINE_KEYS: [&str; 8] = [
    "Title", "Parent", "Prev", "Next", "First", "Last", "Count", "Dest",
];

fn only(d: &Dict, allowed: &[&str]) -> Result<()> {
    if d.iter()
        .all(|(k, _)| allowed.iter().any(|a| a.as_bytes() == k.as_slice()))
    {
        Ok(())
    } else {
        Err(NOT_OURS)
    }
}

fn refs(v: Option<&Val>) -> Result<Vec<usize>> {
    match v {
        Some(Val::Arr(a)) => a
            .iter()
            .map(|x| match x {
                Val::Ref(n) => Ok(*n),
                _ => Err(NOT_OURS),
            })
            .collect(),
        _ => Err(NOT_OURS),
    }
}

/// One bookmark read from a part (values as written).
pub(crate) struct Item {
    pub(crate) title: Val,
    pub(crate) dest: Val,
    pub(crate) kids: Vec<Item>,
}

/// A part's structure tree: its root, its `Document` element, the parent tree entries and the
/// next free key.
pub(crate) struct Tags {
    root: usize,
    pub(crate) doc: usize,
    nums: Vec<(i64, Val)>,
    pub(crate) next: i64,
}

/// A part read back and taken apart.
pub(crate) struct Part {
    pub(crate) p: Parsed,
    pub(crate) pages: Vec<usize>,
    /// Objects the merge writes anew instead of copying.
    pub(crate) skip: BTreeSet<usize>,
    /// Objects reachable from the pages, the structure tree and the destinations; the others are
    /// not copied.
    keep: BTreeSet<usize>,
    pub(crate) outline: Vec<Item>,
    pub(crate) dests: Vec<(Vec<u8>, Val)>,
    pub(crate) labels: Vec<(i64, Val)>,
    pub(crate) tags: Option<Tags>,
    pdfa: bool,
    /// Top edge of the first page.
    pub(crate) top: Val,
}

fn page_tree(
    p: &Parsed,
    node: usize,
    depth: usize,
    skip: &mut BTreeSet<usize>,
    pages: &mut Vec<usize>,
) -> Result<()> {
    if depth > 3 || !skip.insert(node) {
        return Err(FolioError::Malformed("page tree is not as written"));
    }
    let d = p.dict(node)?;
    if !is_type(d, "Pages") {
        return Err(NOT_OURS);
    }
    only(d, &["Type", "Kids", "Count", "Parent"])?;
    let before = pages.len();
    for k in refs(get(d, "Kids"))? {
        let kd = p.dict(k)?;
        if is_type(kd, "Pages") {
            page_tree(p, k, depth.saturating_add(1), skip, pages)?;
        } else if is_type(kd, "Page") && get_ref(kd, "Parent") == Some(node) {
            only(kd, &PAGE_KEYS)?;
            if get(kd, "Rotate").is_some_and(|r| !matches!(r, Val::Int(0 | 90 | 180 | 270))) {
                return Err(FolioError::Malformed("page rotation is not as written"));
            }
            pages.push(k);
        } else {
            return Err(FolioError::Malformed("page tree is not as written"));
        }
    }
    // Every node's /Count is the number of pages below it.
    let below = i64::try_from(pages.len().saturating_sub(before)).unwrap_or(-1);
    if get(d, "Count") != Some(&Val::Int(below)) {
        return Err(FolioError::Malformed("page count is not as written"));
    }
    Ok(())
}

fn outline_level(
    p: &Parsed,
    (first, parent): (usize, usize),
    depth: usize,
    skip: &mut BTreeSet<usize>,
) -> Result<Vec<Item>> {
    if depth > 256 {
        return Err(FolioError::Limit("outline depth"));
    }
    let mut out = Vec::new();
    let mut cur = Some(first);
    while let Some(id) = cur {
        if !skip.insert(id) {
            return Err(FolioError::Malformed("outline item used twice"));
        }
        let d = p.dict(id)?;
        only(d, &OUTLINE_KEYS)?;
        let (Some(title @ Val::Str(_)), Some(dest @ Val::Arr(_))) =
            (get(d, "Title"), get(d, "Dest"))
        else {
            return Err(NOT_OURS);
        };
        if get_ref(d, "Parent") != Some(parent) {
            return Err(FolioError::Malformed("outline item has the wrong parent"));
        }
        let kids = match get_ref(d, "First") {
            Some(f) => outline_level(p, (f, id), depth.saturating_add(1), skip)?,
            None => Vec::new(),
        };
        out.push(Item {
            title: title.clone(),
            dest: dest.clone(),
            kids,
        });
        cur = get_ref(d, "Next");
    }
    Ok(out)
}

fn outlines(p: &Parsed, cat: &Dict, skip: &mut BTreeSet<usize>) -> Result<Vec<Item>> {
    let Some(root) = get_ref(cat, "Outlines") else {
        return Ok(Vec::new());
    };
    if !skip.insert(root) {
        return Err(FolioError::Malformed("outline root used twice"));
    }
    let d = p.dict(root)?;
    only(d, &["Type", "First", "Last", "Count"])?;
    match get_ref(d, "First") {
        Some(first) => outline_level(p, (first, root), 1, skip),
        None => Ok(Vec::new()),
    }
}

/// The `(key, value)` pairs of a name or number tree (`key` is `Names` or `Nums`).
fn flat_tree(
    p: &Parsed,
    (node, key): (usize, &str),
    depth: usize,
    skip: &mut BTreeSet<usize>,
    out: &mut Vec<(Val, Val)>,
) -> Result<()> {
    if depth > 2 || !skip.insert(node) {
        return Err(FolioError::Malformed("tree is not as written"));
    }
    let d = p.dict(node)?;
    only(d, &["Kids", "Limits", key])?;
    if let Some(v) = get(d, key) {
        let Val::Arr(a) = v else {
            return Err(NOT_OURS);
        };
        if !a.len().is_multiple_of(2) {
            return Err(FolioError::Malformed("odd tree array"));
        }
        for pair in a.chunks(2) {
            if let [k, v] = pair {
                out.push((k.clone(), v.clone()));
            }
        }
    }
    if get(d, "Kids").is_some() {
        for k in refs(get(d, "Kids"))? {
            flat_tree(p, (k, key), depth.saturating_add(1), skip, out)?;
        }
    }
    Ok(())
}

fn names(p: &Parsed, cat: &Dict, skip: &mut BTreeSet<usize>) -> Result<Vec<(Vec<u8>, Val)>> {
    let Some(v) = get(cat, "Names") else {
        return Ok(Vec::new());
    };
    let Val::Dict(nd) = v else {
        return Err(NOT_OURS);
    };
    only(nd, &["Dests"])?;
    let root = get_ref(nd, "Dests").ok_or(NOT_OURS)?;
    let mut flat = Vec::new();
    flat_tree(p, (root, "Names"), 0, skip, &mut flat)?;
    flat.into_iter()
        .map(|(k, v)| match k {
            Val::Str(s) => Ok((decode_literal(&s)?, v)),
            _ => Err(NOT_OURS),
        })
        .collect()
}

fn int_pairs(flat: Vec<(Val, Val)>) -> Result<Vec<(i64, Val)>> {
    flat.into_iter()
        .map(|(k, v)| match k {
            Val::Int(i) if i >= 0 => Ok((i, v)),
            _ => Err(FolioError::Malformed("bad number tree key")),
        })
        .collect()
}

/// The page label runs of a part with `pages` pages: keys strictly ascending from 0 and below
/// `pages`, each value `<< /S /D /St n >>` with `n` at least 1 (what the writer emits).
fn labels(cat: &Dict, pages: usize) -> Result<Vec<(i64, Val)>> {
    let Some(v) = get(cat, "PageLabels") else {
        return Ok(Vec::new());
    };
    let Val::Dict(d) = v else {
        return Err(NOT_OURS);
    };
    only(d, &["Nums"])?;
    let Some(Val::Arr(a)) = get(d, "Nums") else {
        return Err(NOT_OURS);
    };
    if !a.len().is_multiple_of(2) {
        return Err(FolioError::Malformed("odd page label array"));
    }
    let pairs = int_pairs(
        a.chunks(2)
            .filter_map(|c| match c {
                [k, v] => Some((k.clone(), v.clone())),
                _ => None,
            })
            .collect(),
    )?;
    if pairs.first().is_some_and(|(i, _)| *i != 0) {
        return Err(FolioError::Malformed(
            "page labels do not start at the first page",
        ));
    }
    let last = i64::try_from(pages).unwrap_or(i64::MAX);
    let ordered = pairs
        .windows(2)
        .all(|w| matches!(w, [(a, _), (b, _)] if a < b));
    if !ordered || pairs.iter().any(|(i, _)| *i >= last) {
        return Err(FolioError::Malformed(
            "page label keys are not ascending within the part",
        ));
    }
    for (_, v) in &pairs {
        let ok = matches!(v, Val::Dict(d) if d.len() == 2
            && matches!(get(d, "S"), Some(Val::Name(n)) if n == b"D")
            && matches!(get(d, "St"), Some(Val::Int(n)) if *n >= 1));
        if !ok {
            return Err(FolioError::Malformed("page label is not as written"));
        }
    }
    Ok(pairs)
}

fn tags(p: &Parsed, cat: &Dict, skip: &mut BTreeSet<usize>) -> Result<Option<Tags>> {
    let Some(root) = get_ref(cat, "StructTreeRoot") else {
        return Ok(None);
    };
    if !skip.insert(root) {
        return Err(FolioError::Malformed("structure root used twice"));
    }
    let d = p.dict(root)?;
    if !is_type(d, "StructTreeRoot") {
        return Err(NOT_OURS);
    }
    only(d, &["Type", "K", "ParentTree", "ParentTreeNextKey"])?;
    let (Some(doc), Some(pt), Some(Val::Int(next))) = (
        get_ref(d, "K"),
        get_ref(d, "ParentTree"),
        get(d, "ParentTreeNextKey"),
    ) else {
        return Err(NOT_OURS);
    };
    let dd = p.dict(doc)?;
    if !is_type(dd, "StructElem") || get_ref(dd, "P") != Some(root) {
        return Err(FolioError::Malformed("structure tree is not as written"));
    }
    let mut flat = Vec::new();
    flat_tree(p, (pt, "Nums"), 0, skip, &mut flat)?;
    let nums = int_pairs(flat)?;
    if *next < 0 {
        return Err(FolioError::Malformed("negative parent tree next key"));
    }
    if nums.iter().any(|(k, _)| k >= next) {
        return Err(FolioError::Malformed("parent tree key past the next key"));
    }
    if !nums
        .windows(2)
        .all(|w| matches!(w, [(a, _), (b, _)] if a < b))
    {
        return Err(FolioError::Malformed("parent tree keys are not ascending"));
    }
    Ok(Some(Tags {
        root,
        doc,
        nums,
        next: *next,
    }))
}

/// Whether the part is PDF/A; its XMP packet and output profile are skipped.
fn pdfa_objects(cat: &Dict, skip: &mut BTreeSet<usize>) -> Result<bool> {
    match (get_ref(cat, "Metadata"), get(cat, "OutputIntents")) {
        (None, None) => Ok(false),
        (Some(m), Some(Val::Arr(intents))) => {
            skip.insert(m);
            for i in intents {
                let Val::Dict(d) = i else {
                    return Err(NOT_OURS);
                };
                skip.insert(get_ref(d, "DestOutputProfile").ok_or(NOT_OURS)?);
            }
            Ok(true)
        }
        _ => Err(NOT_OURS),
    }
}

/// Where the walk for the objects to keep starts: the pages, the structure tree (its `Document`
/// element and every value of the parent tree) and the targets of bookmarks and named destinations.
fn roots(
    pages: &[usize],
    (outline, dests): (&[Item], &[(Vec<u8>, Val)]),
    tags: Option<&Tags>,
) -> Vec<usize> {
    fn items(list: &[Item], out: &mut Vec<usize>) {
        for i in list {
            refs_in(&i.dest, out);
            items(&i.kids, out);
        }
    }
    let mut out = pages.to_vec();
    items(outline, &mut out);
    for (_, d) in dests {
        refs_in(d, &mut out);
    }
    if let Some(t) = tags {
        out.push(t.doc);
        for (_, v) in &t.nums {
            refs_in(v, &mut out);
        }
    }
    out
}

pub(crate) fn analyse(bytes: &[u8], limits: &Limits) -> Result<Part> {
    let p = read(bytes, limits)?;
    let cat = p.dict(p.root)?.clone();
    only(&cat, &CATALOG_KEYS)?;
    let mut skip = BTreeSet::from([p.root, p.info]);
    let tree = get_ref(&cat, "Pages").ok_or(NOT_OURS)?;
    let mut pages = Vec::new();
    page_tree(&p, tree, 0, &mut skip, &mut pages)?;
    let distinct: BTreeSet<&usize> = pages.iter().collect();
    let count = get(p.dict(tree)?, "Count");
    if pages.is_empty()
        || distinct.len() != pages.len()
        || count != Some(&Val::Int(i64::try_from(pages.len()).unwrap_or(-1)))
    {
        return Err(FolioError::Malformed("page tree is not as written"));
    }
    let first = pages.first().copied().ok_or(NOT_OURS)?;
    let top = match get(p.dict(first)?, "MediaBox") {
        Some(Val::Arr(b))
            if matches!(
                b.as_slice(),
                [
                    Val::Int(0),
                    Val::Int(0),
                    Val::Int(_) | Val::Real(_),
                    Val::Int(_) | Val::Real(_)
                ]
            ) =>
        {
            b.get(3).cloned().ok_or(NOT_OURS)?
        }
        _ => return Err(FolioError::Malformed("first page box is not as written")),
    };
    let outline = outlines(&p, &cat, &mut skip)?;
    let dests = names(&p, &cat, &mut skip)?;
    let labels = labels(&cat, pages.len())?;
    let tags = tags(&p, &cat, &mut skip)?;
    let pdfa = pdfa_objects(&cat, &mut skip)?;
    actions(&p, &pages)?;
    let keep = reachable(&p, roots(&pages, (&outline, &dests), tags.as_ref()), &skip)?;
    Ok(Part {
        p,
        pages,
        skip,
        keep,
        outline,
        dests,
        labels,
        tags,
        pdfa,
        top,
    })
}

pub(crate) fn remap(v: &Val, map: &BTreeMap<usize, usize>) -> Result<Val> {
    Ok(match v {
        Val::Ref(id) => Val::Ref(*map.get(id).ok_or(FOREIGN_REF)?),
        Val::Arr(a) => Val::Arr(a.iter().map(|x| remap(x, map)).collect::<Result<_>>()?),
        Val::Dict(d) => Val::Dict(
            d.iter()
                .map(|(k, x)| Ok((k.clone(), remap(x, map)?)))
                .collect::<Result<_>>()?,
        ),
        other => other.clone(),
    })
}

/// How the objects of one part are renumbered and rewritten.
struct Cx<'a> {
    map: &'a BTreeMap<usize, usize>,
    /// New parent node of each (old) page.
    parent_of: &'a BTreeMap<usize, usize>,
    prefix: Vec<u8>,
    key_offset: i64,
    tags: Option<&'a Tags>,
    doc_elem: usize,
    /// What a binder does to this part's objects (`None` for a plain merge).
    binder: Option<BinderPart<'a>>,
}

impl Cx<'_> {
    fn shift(&self, v: &Val) -> Result<Val> {
        match (v, self.tags) {
            (Val::Int(k), Some(t)) if (0..t.next).contains(k) => Ok(Val::Int(
                k.checked_add(self.key_offset)
                    .ok_or(FolioError::Limit("structure keys"))?,
            )),
            _ => Err(FolioError::Malformed(
                "structure key is not in the parent tree",
            )),
        }
    }

    /// A named destination of this part under its merged name.
    fn dest_name(&self, raw: &[u8]) -> Result<Vec<u8>> {
        let mut n = self.prefix.clone();
        n.extend_from_slice(&decode_literal(raw)?);
        Ok(n)
    }

    /// A `GoTo` action to a named destination, pointed at the merged name.
    fn goto(&self, v: &Val) -> Result<Val> {
        let Val::Dict(d) = v else {
            return remap(v, self.map);
        };
        if !matches!(get(d, "S"), Some(Val::Name(s)) if s == b"GoTo") {
            return remap(v, self.map);
        }
        let mut out = Vec::new();
        for (k, x) in d {
            let nx = match (k.as_slice(), x) {
                (b"D", Val::Str(raw)) => Val::Str(literal_string(&self.dest_name(raw)?)),
                _ => remap(x, self.map)?,
            };
            out.push((k.clone(), nx));
        }
        Ok(Val::Dict(out))
    }

    fn entry(&self, old: usize, ty: &[u8], (k, v): (&[u8], &Val)) -> Result<Val> {
        let root = self.tags.map(|t| t.root);
        let doc = self.tags.map(|t| t.doc);
        match (ty, k) {
            (b"Page", b"Parent") => Ok(Val::Ref(*self.parent_of.get(&old).ok_or(FOREIGN_REF)?)),
            (b"Page", b"StructParents") | (b"Annot", b"StructParent") => self.shift(v),
            (b"Annot", b"A") => self.goto(v),
            (b"StructElem", b"P") if root.is_some_and(|r| *v == Val::Ref(r)) => {
                Ok(Val::Ref(self.doc_elem))
            }
            (b"StructElem", b"P")
                if self
                    .binder
                    .as_ref()
                    .is_some_and(|b| b.dissolved.as_ref() == Some(v)) =>
            {
                Ok(Val::Ref(self.doc_elem))
            }
            (b"StructElem", b"S") if doc == Some(old) => Ok(Val::Name(b"Part".to_vec())),
            (b"StructElem", b"K") if doc == Some(old) => self.with_links(v),
            _ => remap(v, self.map),
        }
    }

    /// The kids of this part's `Document` element, then the binder's link elements.
    fn with_links(&self, v: &Val) -> Result<Val> {
        let Val::Arr(kids) = remap(v, self.map)? else {
            return Err(NOT_OURS);
        };
        let extra = self.binder.as_ref().map_or(&[][..], |b| b.link_kids);
        let mut all = kids;
        all.extend(extra.iter().map(|id| Val::Ref(*id)));
        Ok(Val::Arr(all))
    }

    /// The body of object `old`, renumbered.
    fn object(&self, old: usize, obj: &Obj) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        match &obj.val {
            Val::Dict(d) => {
                let ty = match get(d, "Type") {
                    Some(Val::Name(n)) => n.as_slice(),
                    _ => b"",
                };
                let mut nd = d
                    .iter()
                    .map(|(k, v)| Ok((k.clone(), self.entry(old, ty, (k, v))?)))
                    .collect::<Result<Dict>>()?;
                if let Some(stamp) = self.binder.as_ref().and_then(|b| b.stamps?.get(&old)) {
                    let form = self.binder.as_ref().map_or(0, |b| b.form);
                    stamp_page(&mut nd, stamp, form)?;
                }
                write_dict(&nd, obj.data.as_ref().map(Vec::len), &mut out);
            }
            v => write_val(&remap(v, self.map)?, &mut out),
        }
        if let Some(data) = &obj.data {
            out.extend_from_slice(b"\nstream\n");
            out.extend_from_slice(data);
            out.extend_from_slice(b"\nendstream");
        }
        Ok(out)
    }
}

/// Write one outline level; returns `(first, last, descendants including siblings)`.
pub(crate) fn write_outline(
    o: &mut Objects,
    items: &[Item],
    parent: usize,
) -> Result<(usize, usize, usize)> {
    let ids = items
        .iter()
        .map(|_| o.alloc())
        .collect::<Result<Vec<_>>>()?;
    let mut total = items.len();
    for (i, (b, id)) in items.iter().zip(&ids).enumerate() {
        let mut body = b"<< /Title ".to_vec();
        write_val(&b.title, &mut body);
        body.extend_from_slice(format!(" /Parent {parent} 0 R").as_bytes());
        if let Some(prev) = i.checked_sub(1).and_then(|k| ids.get(k)) {
            body.extend_from_slice(format!(" /Prev {prev} 0 R").as_bytes());
        }
        if let Some(next) = ids.get(i.saturating_add(1)) {
            body.extend_from_slice(format!(" /Next {next} 0 R").as_bytes());
        }
        if !b.kids.is_empty() {
            let (f, l, c) = write_outline(o, &b.kids, *id)?;
            total = total.saturating_add(c);
            body.extend_from_slice(format!(" /First {f} 0 R /Last {l} 0 R /Count {c}").as_bytes());
        }
        body.extend_from_slice(b" /Dest ");
        write_val(&b.dest, &mut body);
        body.extend_from_slice(b" >>");
        o.set(*id, body)?;
    }
    let (Some(first), Some(last)) = (ids.first(), ids.last()) else {
        return Err(FolioError::Invalid("empty outline level"));
    };
    Ok((*first, *last, total))
}

pub(crate) fn remap_items(items: &[Item], map: &BTreeMap<usize, usize>) -> Result<Vec<Item>> {
    items
        .iter()
        .map(|b| {
            Ok(Item {
                title: b.title.clone(),
                dest: remap(&b.dest, map)?,
                kids: remap_items(&b.kids, map)?,
            })
        })
        .collect()
}

pub(crate) fn count_items(items: &[Item]) -> usize {
    items
        .iter()
        .map(|b| count_items(&b.kids).saturating_add(1))
        .fold(0, usize::saturating_add)
}

/// The merged file under construction.
pub(crate) struct Merger<'a> {
    pub(crate) parts: &'a [Part],
    pub(crate) titles: Vec<&'a str>,
    pub(crate) opts: &'a MergeOptions,
    pub(crate) o: Objects,
    tree: usize,
    /// `(structure tree root, Document element)` when the parts are tagged.
    pub(crate) st: Option<(usize, usize)>,
    pub(crate) maps: Vec<BTreeMap<usize, usize>>,
    parent_of: Vec<BTreeMap<usize, usize>>,
    /// Index of each part's first page in the merged file.
    page_offsets: Vec<usize>,
    pub(crate) key_offsets: Vec<i64>,
    /// How a binder orders and adds to the parts; `None` for a plain merge.
    pub(crate) plan: Option<Plan>,
    /// What a binder made once the objects were numbered.
    pub(crate) bstate: Option<BinderState>,
}

impl Merger<'_> {
    pub(crate) fn new_pages(&self) -> Vec<usize> {
        if let Some(plan) = &self.plan {
            return plan
                .order
                .iter()
                .filter_map(|(p, i)| {
                    let id = self.parts.get(*p)?.pages.get(*i)?;
                    self.maps.get(*p)?.get(id).copied()
                })
                .collect();
        }
        self.parts
            .iter()
            .zip(&self.maps)
            .flat_map(|(p, m)| p.pages.iter().filter_map(|id| m.get(id).copied()))
            .collect()
    }

    /// Number everything: page tree nodes, then each part's kept objects in their old order.
    pub(crate) fn allocate(&mut self) -> Result<()> {
        let total: usize = self.parts.iter().map(|p| p.pages.len()).sum();
        if total >= self.opts.limits.max_zip_entries() {
            return Err(FolioError::Limit("page count"));
        }
        let mut groups = Vec::new();
        if total > MAX_ARRAY {
            for _ in 0..total.div_ceil(4096) {
                groups.push(self.o.alloc()?);
            }
        }
        let (mut at, mut key) = (0_usize, 0_i64);
        for (pi, part) in self.parts.iter().enumerate() {
            let mut map = BTreeMap::new();
            for old in 1..=part.p.objs.len() {
                if part.keep.contains(&old) && !part.skip.contains(&old) {
                    map.insert(old, self.o.alloc()?);
                }
            }
            let mut parents = BTreeMap::new();
            for (i, page) in part.pages.iter().enumerate() {
                let index = self
                    .plan
                    .as_ref()
                    .and_then(|plan| plan.pos.get(&(pi, i)).copied())
                    .unwrap_or_else(|| at.saturating_add(i));
                let g = index.checked_div(4096).unwrap_or(0);
                parents.insert(*page, groups.get(g).copied().unwrap_or(self.tree));
            }
            self.maps.push(map);
            self.parent_of.push(parents);
            self.page_offsets.push(at);
            self.key_offsets.push(key);
            at = at.saturating_add(part.pages.len());
            let next = part.tags.as_ref().map_or(0, |t| t.next);
            key = key
                .checked_add(next)
                .ok_or(FolioError::Limit("structure keys"))?;
        }
        self.write_page_tree(&groups)
    }

    /// A binder's extra objects (button, link elements), made once the objects are numbered.
    fn prepare(&mut self) -> Result<()> {
        if self.plan.is_some() {
            self.bstate = Some(prepare_binder(self)?);
        }
        Ok(())
    }

    /// The catalog entries a binder sets for the viewer (none for a plain merge).
    fn viewer(&self) -> String {
        self.bstate.as_ref().map_or_else(String::new, binder_viewer)
    }

    fn write_page_tree(&mut self, groups: &[usize]) -> Result<()> {
        let pages = self.new_pages();
        let mut kids = String::new();
        if groups.is_empty() {
            for p in &pages {
                write!(kids, "{p} 0 R ").ok();
            }
        } else {
            for (gid, chunk) in groups.iter().zip(pages.chunks(4096)) {
                write!(kids, "{gid} 0 R ").ok();
                let mut inner = String::new();
                for p in chunk {
                    write!(inner, "{p} 0 R ").ok();
                }
                let body = format!(
                    "<< /Type /Pages /Parent {} 0 R /Kids [{inner}] /Count {} >>",
                    self.tree,
                    chunk.len()
                );
                self.o.set(*gid, body.into_bytes())?;
            }
        }
        let body = format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", pages.len());
        self.o.set(self.tree, body.into_bytes())
    }

    pub(crate) fn copy_objects(&mut self) -> Result<()> {
        for (i, part) in self.parts.iter().enumerate() {
            let (Some(map), Some(parent_of), Some(key_offset)) = (
                self.maps.get(i),
                self.parent_of.get(i),
                self.key_offsets.get(i),
            ) else {
                return Err(FolioError::Invalid("merge plan out of step"));
            };
            let cx = Cx {
                map,
                parent_of,
                prefix: format!("part{}:", i.saturating_add(1)).into_bytes(),
                key_offset: *key_offset,
                tags: part.tags.as_ref(),
                doc_elem: self.st.map_or(0, |s| s.1),
                binder: self.bstate.as_ref().map(|b| b.part(i)),
            };
            for (old, new) in map {
                let body = cx.object(*old, part.p.obj(*old)?)?;
                self.o.set(*new, body)?;
            }
        }
        Ok(())
    }

    /// The outline: one entry per part, its own outline under it; a binder has its own shape.
    pub(crate) fn outline(&mut self) -> Result<String> {
        let top = if self.plan.is_some() {
            binder_outline(self)?
        } else {
            self.part_items()?
        };
        self.write_top(&top)
    }

    fn part_items(&self) -> Result<Vec<Item>> {
        let mut top = Vec::new();
        for (i, part) in self.parts.iter().enumerate() {
            let map = self
                .maps
                .get(i)
                .ok_or(FolioError::Invalid("merge plan out of step"))?;
            let first = part
                .pages
                .first()
                .and_then(|p| map.get(p))
                .ok_or(FOREIGN_REF)?;
            let title = self.titles.get(i).copied().unwrap_or_default();
            top.push(Item {
                title: Val::Str(text_string(title)),
                dest: Val::Arr(vec![
                    Val::Ref(*first),
                    Val::Name(b"XYZ".to_vec()),
                    Val::Int(0),
                    part.top.clone(),
                    Val::Null,
                ]),
                kids: remap_items(&part.outline, map)?,
            });
        }
        Ok(top)
    }

    /// Write the outline `top` and return the catalog entries that name it.
    pub(crate) fn write_top(&mut self, top: &[Item]) -> Result<String> {
        if count_items(top) >= self.opts.limits.max_cells() {
            return Err(FolioError::Limit("bookmark count"));
        }
        let root = self.o.alloc()?;
        let (first, last, count) = write_outline(&mut self.o, top, root)?;
        self.o.set(
            root,
            format!("<< /Type /Outlines /First {first} 0 R /Last {last} 0 R /Count {count} >>")
                .into_bytes(),
        )?;
        Ok(format!(" /Outlines {root} 0 R /PageMode /UseOutlines"))
    }

    /// The name tree of every part's destinations under their merged names. A binder may point a
    /// destination of its slip part at a page of another part (a slip-list row linked to a page).
    fn names(&mut self) -> Result<String> {
        let mut all: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
        for (i, part) in self.parts.iter().enumerate() {
            let map = self
                .maps
                .get(i)
                .ok_or(FolioError::Invalid("merge plan out of step"))?;
            for (name, dest) in &part.dests {
                let mut key = format!("part{}:", i.saturating_add(1)).into_bytes();
                key.extend_from_slice(name);
                let retarget = self.plan.as_ref().and_then(|p| p.retarget(i, name));
                let v = if let Some(at) = retarget {
                    dest_bytes(self, at)?
                } else {
                    let mut v = Vec::new();
                    write_val(&remap(dest, map)?, &mut v);
                    v
                };
                if all.insert(key, v).is_some() {
                    return Err(FolioError::Malformed("duplicate destination name"));
                }
            }
        }
        if all.is_empty() {
            return Ok(String::new());
        }
        let entries: Vec<Entry> = all
            .into_iter()
            .map(|(k, v)| {
                let lit = literal_string(&k);
                let body = [lit.as_slice(), b" ", &v, b" "].concat();
                (lit, body)
            })
            .collect();
        let id = write_tree(&mut self.o, "Names", &entries)?;
        Ok(format!(" /Names << /Dests {id} 0 R >>"))
    }

    /// `(part, merged index of its first page in the stretch)` of each stretch of consecutive
    /// pages of one part: a plain merge has one stretch per part, a binder one per slip sheet.
    fn stretches(&self) -> Vec<(usize, usize)> {
        let Some(plan) = &self.plan else {
            return self.page_offsets.iter().copied().enumerate().collect();
        };
        let mut out: Vec<(usize, usize)> = Vec::new();
        let mut prev: Option<(usize, usize)> = None;
        for (at, (part, page)) in plan.order.iter().enumerate() {
            let continues =
                prev.is_some_and(|(p, i)| p == *part && i.checked_add(1) == Some(*page));
            if !continues {
                out.push((*part, at));
            }
            prev = Some((*part, *page));
        }
        out
    }

    pub(crate) fn labels(&self) -> Result<String> {
        if self.parts.iter().all(|p| p.labels.is_empty()) {
            return Ok(String::new());
        }
        let mut nums = Vec::new();
        let mut runs = 0_usize;
        for (pi, off) in self.stretches() {
            let part = self.parts.get(pi).ok_or(FOREIGN_REF)?;
            let off = i64::try_from(off).map_err(|_| FolioError::Limit("page count"))?;
            if part.labels.is_empty() {
                let st = off.saturating_add(1);
                nums.extend_from_slice(format!("{off} << /S /D /St {st} >> ").as_bytes());
                runs = runs.saturating_add(1);
            }
            for (i, d) in &part.labels {
                nums.extend_from_slice(format!("{} ", i.saturating_add(off)).as_bytes());
                write_val(&remap(d, &BTreeMap::new())?, &mut nums);
                nums.push(b' ');
                runs = runs.saturating_add(1);
            }
        }
        if runs.saturating_mul(2) > MAX_ARRAY {
            return Err(FolioError::Limit("page label runs"));
        }
        Ok(format!(
            " /PageLabels << /Nums [{}] >>",
            String::from_utf8_lossy(&nums)
        ))
    }

    /// The structure tree root, the new `Document` element and the rebuilt parent tree.
    pub(crate) fn structure(&mut self) -> Result<String> {
        let Some((root, doc)) = self.st else {
            return Ok(String::new());
        };
        let mut kids = String::new();
        let mut entries: Vec<Entry> = Vec::new();
        for (i, part) in self.parts.iter().enumerate() {
            let (Some(t), Some(map), Some(off)) =
                (&part.tags, self.maps.get(i), self.key_offsets.get(i))
            else {
                return Err(FolioError::Invalid("merge plan out of step"));
            };
            // A binder lists its slip sheets between the parts, below.
            if self.plan.is_none() || i != 0 {
                write!(kids, "{} 0 R ", map.get(&t.doc).ok_or(FOREIGN_REF)?).ok();
            }
            let mut sorted: Vec<&(i64, Val)> = t.nums.iter().collect();
            sorted.sort_by_key(|(k, _)| *k);
            for (k, v) in sorted {
                let key = k
                    .checked_add(*off)
                    .ok_or(FolioError::Limit("structure keys"))?;
                let mut body = format!("{key} ").into_bytes();
                write_val(&remap(v, map)?, &mut body);
                body.push(b' ');
                entries.push((key.to_string().into_bytes(), body));
            }
        }
        let mut next: i64 = self
            .parts
            .iter()
            .filter_map(|p| p.tags.as_ref().map(|t| t.next))
            .fold(0, i64::saturating_add);
        if self.plan.is_some() {
            let (list, more) = binder_structure(self, &mut entries)?;
            kids = list;
            next = next.saturating_add(more);
        }
        let pt = write_tree(&mut self.o, "Nums", &entries)?;
        self.o.set(
            doc,
            format!("<< /Type /StructElem /S /Document /P {root} 0 R /K [{kids}] >>").into_bytes(),
        )?;
        self.o.set(
            root,
            format!(
                "<< /Type /StructTreeRoot /K {doc} 0 R /ParentTree {pt} 0 R /ParentTreeNextKey {next} >>"
            )
            .into_bytes(),
        )?;
        let mut extra = format!(" /MarkInfo << /Marked true >> /StructTreeRoot {root} 0 R");
        if self.opts.info.title.is_some() && self.plan.is_none() {
            extra.push_str(" /ViewerPreferences << /DisplayDocTitle true >>");
        }
        Ok(extra)
    }
}

pub(crate) fn check_parts(parts: &[MergePart<'_>], limits: &Limits) -> Result<()> {
    if parts.is_empty() {
        return Err(FolioError::Invalid("no parts to merge"));
    }
    if parts.len() >= limits.max_zip_entries() {
        return Err(FolioError::Limit("part count"));
    }
    // The parts are held in memory while they are read and copied, so their total size is bounded
    // by the same limit as one file's, before any of them is parsed.
    let total = parts
        .iter()
        .fold(0_usize, |n, p| n.saturating_add(p.bytes.len()));
    if total > limits.max_file_bytes() {
        return Err(FolioError::Limit("input PDF size"));
    }
    for p in parts {
        if p.title.is_empty() {
            return Err(FolioError::Invalid("empty part title"));
        }
        if p.title.len() > limits.max_name_bytes().saturating_mul(8) {
            return Err(FolioError::Limit("part title length"));
        }
    }
    Ok(())
}

/// Whether the merged file is tagged; refuses parts that cannot be merged under `opts`.
pub(crate) fn consistent(parts: &[Part], opts: &MergeOptions) -> Result<bool> {
    let tagged = parts.iter().filter(|p| p.tags.is_some()).count();
    if tagged != 0 && tagged != parts.len() {
        return Err(FolioError::Unsupported(
            "parts mix tagged and untagged PDF; render every part with the same tagging",
        ));
    }
    if opts.pdfa.is_some() && !parts.iter().all(|p| p.pdfa) {
        return Err(FolioError::Unsupported(
            "a PDF/A merge needs every part written as PDF/A",
        ));
    }
    if opts.pdfua {
        if tagged == 0 {
            return Err(FolioError::Invalid("PDF/UA needs tagged parts"));
        }
        if opts.info.title.as_deref().is_none_or(str::is_empty) {
            return Err(FolioError::Invalid("PDF/UA needs a document title"));
        }
        if opts.info.lang.is_none() {
            return Err(FolioError::Invalid("PDF/UA needs a document language"));
        }
    }
    Ok(tagged != 0)
}

/// Merge PDF files written by this crate into one, in the order given. See the module
/// documentation for what is carried over and how; the result is itself a file this function
/// accepts as a part.
///
/// # Errors
/// `Invalid` for no parts, an empty part title, bad information values (as `PdfDoc::set_info`) or
/// a PDF/UA merge without tagged parts, title or language; `Unsupported` for a part this crate did
/// not write (or in a layout it does not write), parts that mix tagged and untagged files, or a
/// PDF/A merge with a part that is not PDF/A; `Malformed` for a damaged, truncated or modified
/// part; `Limit` past the limits (file size, pages, bookmarks).
pub fn merge_pdfs(parts: &[MergePart<'_>], opts: &MergeOptions) -> Result<Vec<u8>> {
    let limits = &opts.limits;
    check_parts(parts, limits)?;
    let meta = start(opts)?;
    let read = parts
        .iter()
        .map(|m| analyse(m.bytes, limits))
        .collect::<Result<Vec<_>>>()?;
    let titles = parts.iter().map(|p| p.title).collect();
    assemble(&meta, (read, titles), opts, None)
}

/// The information dictionary holder for a merge: the options checked before any part is read.
pub(crate) fn start(opts: &MergeOptions) -> Result<PdfDoc> {
    let mut meta = PdfDoc::new(opts.limits);
    meta.set_info(opts.info.clone())?;
    meta.set_pdfa(opts.pdfa, opts.pdfua);
    meta.pdfa_metadata_check()?;
    Ok(meta)
}

/// Join the parts read, in the order of `plan` (the order given when there is none).
pub(crate) fn assemble(
    meta: &PdfDoc,
    (read, titles): (Vec<Part>, Vec<&str>),
    opts: &MergeOptions,
    plan: Option<Plan>,
) -> Result<Vec<u8>> {
    let limits = &opts.limits;
    let tagged = consistent(&read, opts)?;
    let mut o = Objects::default();
    let catalog = o.alloc()?;
    let tree = o.alloc()?;
    let info = o.alloc()?;
    let st = if tagged {
        Some((o.alloc()?, o.alloc()?))
    } else {
        None
    };
    let mut m = Merger {
        parts: &read,
        titles,
        opts,
        o,
        tree,
        st,
        maps: Vec::new(),
        parent_of: Vec::new(),
        page_offsets: Vec::new(),
        key_offsets: Vec::new(),
        plan,
        bstate: None,
    };
    m.allocate()?;
    m.prepare()?;
    m.copy_objects()?;
    let mut extra = m.names()?;
    extra.push_str(&m.labels()?);
    if let Some(lang) = &opts.info.lang {
        extra.push_str(" /Lang ");
        extra.push_str(&String::from_utf8_lossy(&text_string(lang)));
    }
    extra.push_str(&m.outline()?);
    extra.push_str(&m.structure()?);
    extra.push_str(&m.viewer());
    if let Some(level) = opts.pdfa {
        let ua = opts.pdfua && tagged;
        extra.push_str(&pdfa_entries(&mut m.o, &opts.info, level, ua, limits)?);
    }
    m.o.set(
        catalog,
        format!("<< /Type /Catalog /Pages {tree} 0 R{extra} >>").into_bytes(),
    )?;
    m.o.set(info, meta.info_dict()?)?;
    m.o.serialize(catalog, info, limits.max_file_bytes())
}

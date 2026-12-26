// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! What a part may carry besides its page tree, and which of its objects are kept.
//!
//! The trailer `/ID` of a part is a checksum, not authentication, so a file with a recomputed `/ID`
//! reaches the structure checks and is read like any other. Two rules keep such a file from
//! bringing live behaviour into a merge or a binder:
//!
//! - **Actions.** The writer's only actions are a `GoTo` to a named destination or an explicit
//!   destination and a `URI`, both inside the `/A` entry of a link annotation. A part with any other
//!   action dictionary (`JavaScript`, `Launch`, `SubmitForm`, `ImportData`, `GoToR`, `GoToE`,
//!   `Rendition`, `Movie`, `Sound`, ... or any dictionary with `/JS`, or an `/AA` entry), an
//!   annotation that is not a plain link, or a link whose `/A` is not one of those two shapes is
//!   refused (`Unsupported`), wherever in the file the action sits, referenced or not.
//! - **Reachability.** Only objects reachable from the pages a part keeps (and from its structure
//!   tree and parent tree) are copied; an object nothing refers to is dropped, so an unreferenced
//!   object of a forged part never reaches the output. The writer leaves no such object, so output
//!   for files it wrote is unchanged.

use crate::reader::{get, is_type, Dict, Parsed, Val};
use std::collections::BTreeSet;
use tool_folio_core::{FolioError, Result};

const ACTION: FolioError =
    FolioError::Unsupported("PDF has an action tool-folio-pdf does not write");

/// Action types a part never carries, refused wherever `/S` names one of them. (The positive rule
/// for link annotations is stricter; this also catches an action in a place nothing points to.)
const ACTION_KINDS: [&[u8]; 17] = [
    b"JavaScript",
    b"Launch",
    b"SubmitForm",
    b"ResetForm",
    b"ImportData",
    b"GoToR",
    b"GoToE",
    b"GoTo3DView",
    b"Rendition",
    b"Movie",
    b"Sound",
    b"Hide",
    b"Named",
    b"SetOCGState",
    b"Thread",
    b"Trans",
    b"RichMediaExecute",
];

/// The keys of a link annotation as the writer emits it.
const ANNOT_KEYS: [&str; 9] = [
    "Type",
    "Subtype",
    "Rect",
    "Border",
    "F",
    "Contents",
    "StructParent",
    "A",
    "Dest",
];

fn only(d: &Dict, allowed: &[&str]) -> bool {
    d.iter()
        .all(|(k, _)| allowed.iter().any(|a| a.as_bytes() == k.as_slice()))
}

/// Whether `v` is an action the writer writes: `<< /S /GoTo /D .. >>` or `<< /S /URI /URI (..) >>`.
fn action_ok(v: &Val) -> bool {
    matches!(v, Val::Dict(d) if action_dict_ok(d))
}

fn action_dict_ok(d: &Dict) -> bool {
    match get(d, "S") {
        Some(Val::Name(n)) if n == b"GoTo" => only(d, &["S", "D"]) && get(d, "D").is_some(),
        Some(Val::Name(n)) if n == b"URI" => {
            only(d, &["S", "URI"]) && matches!(get(d, "URI"), Some(Val::Str(_)))
        }
        _ => false,
    }
}

/// Whether `d` is a link annotation as the writer writes it.
fn link_ok(d: &Dict) -> bool {
    matches!(get(d, "Subtype"), Some(Val::Name(n)) if n == b"Link")
        && only(d, &ANNOT_KEYS)
        && get(d, "A").is_none_or(action_ok)
}

fn dict_ok(d: &Dict) -> Result<()> {
    if get(d, "JS").is_some() || get(d, "AA").is_some() {
        return Err(ACTION);
    }
    if let Some(Val::Name(n)) = get(d, "S") {
        if ACTION_KINDS.contains(&n.as_slice()) {
            return Err(ACTION);
        }
    }
    if (is_type(d, "Action") && !action_dict_ok(d)) || (is_type(d, "Annot") && !link_ok(d)) {
        return Err(ACTION);
    }
    Ok(())
}

fn value_ok(v: &Val) -> Result<()> {
    match v {
        Val::Dict(d) => {
            dict_ok(d)?;
            d.iter().try_for_each(|(_, x)| value_ok(x))
        }
        Val::Arr(a) => a.iter().try_for_each(value_ok),
        _ => Ok(()),
    }
}

/// Refuse a part that carries an action the writer does not write; see the module documentation.
/// `pages` are the part's page objects, whose `/Annots` entries must be plain links.
pub(crate) fn actions(p: &Parsed, pages: &[usize]) -> Result<()> {
    for obj in &p.objs {
        value_ok(&obj.val)?;
    }
    for page in pages {
        let Some(Val::Arr(annots)) = get(p.dict(*page)?, "Annots") else {
            continue;
        };
        for a in annots {
            let Val::Ref(id) = a else {
                return Err(ACTION);
            };
            if !link_ok(p.dict(*id)?) {
                return Err(ACTION);
            }
        }
    }
    Ok(())
}

/// Every object number `v` refers to.
pub(crate) fn refs_in(v: &Val, out: &mut Vec<usize>) {
    match v {
        Val::Ref(n) => out.push(*n),
        Val::Arr(a) => {
            for x in a {
                refs_in(x, out);
            }
        }
        Val::Dict(d) => {
            for (_, x) in d {
                refs_in(x, out);
            }
        }
        _ => {}
    }
}

/// The objects reachable from `roots` without passing through an object in `skip` (the objects the
/// merge writes anew). Each object is visited once, so the walk is bounded by the object count.
///
/// # Errors
/// `Malformed` for a reference to an object the file does not have.
pub(crate) fn reachable(
    p: &Parsed,
    roots: Vec<usize>,
    skip: &BTreeSet<usize>,
) -> Result<BTreeSet<usize>> {
    let mut seen = BTreeSet::new();
    let mut todo = roots;
    while let Some(id) = todo.pop() {
        if skip.contains(&id) || !seen.insert(id) {
            continue;
        }
        refs_in(&p.obj(id)?.val, &mut todo);
    }
    Ok(seen)
}

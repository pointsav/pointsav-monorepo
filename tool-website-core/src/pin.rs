// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! `pin`: copy a pack into a site's folder and write the `PROVENANCE` note.
//!
//! A file the site has edited is never overwritten. A file is overwritten only when the site's
//! copy is exactly what an earlier pin wrote. A file that already exists and was never pinned is
//! treated as the site's own and kept, and so is a file that exists but cannot be read as text
//! (binary content, no permission): only a file that is not there is written. A `PROVENANCE`
//! note that exists but cannot be read or parsed stops the pin, so a record of what was pinned
//! is never silently replaced. Every write stays inside the folder given.

use crate::pack::Pack;
use crate::prov::{self, seal_of, Entry, Prov, SiteSeal};
use std::fs;
use std::path::Path;
use tool_precedent_core::fence::hash;
use tool_precedent_core::tree::Root;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct PinReport {
    pub written: Vec<String>,
    pub unchanged: Vec<String>,
    /// Files the site has edited: kept, not overwritten.
    pub forked: Vec<String>,
    /// What the earlier note's SHA-256 said about the folder before this pin; `None` when there
    /// was no earlier note.
    pub earlier: Option<SiteSeal>,
}

/// The earlier note: `None` when there is none, an error when there is one that cannot be used.
fn read_note(dir: &Path) -> Result<Option<Prov>, String> {
    let path = dir.join(prov::FILE);
    match fs::read_to_string(&path) {
        Ok(t) => prov::parse(&t)
            .map(Some)
            .map_err(|e| format!("{}: {e}; fix or remove it first", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// What is in the site's folder under one name.
enum Site {
    Missing,
    Text(String),
    /// There, but not readable as text: the site's own, so kept.
    Unreadable,
}

fn read_site(path: &Path) -> Site {
    match fs::read_to_string(path) {
        Ok(t) => Site::Text(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Site::Missing,
        Err(_) => Site::Unreadable,
    }
}

/// What happens to one file.
enum Act {
    Write,
    Same,
    Keep,
}

fn decide(site: &Site, pack_text: &str, before: Option<&Prov>, name: &str) -> Act {
    let site = match site {
        Site::Missing => return Act::Write,
        Site::Unreadable => return Act::Keep,
        Site::Text(t) => t.as_str(),
    };
    if hash(site) == hash(pack_text) {
        return Act::Same;
    }
    let pinned_before = before
        .and_then(|p| p.entry(name))
        .is_some_and(|e| e.hash == hash(site));
    if pinned_before {
        Act::Write
    } else {
        Act::Keep
    }
}

/// Pin one file of `pack` into `into`: decide, write if allowed, and record the result.
fn pin_file(
    pack: &Pack,
    into: &Path,
    root: &Root,
    before: Option<&Prov>,
    (name, text): (&String, &String),
    (report, entries): (&mut PinReport, &mut Vec<Entry>),
) -> Result<(), String> {
    let site = read_site(&into.join(name));
    let new_entry = Entry {
        hash: hash(text),
        name: name.clone(),
        release: pack.release.clone(),
    };
    match decide(&site, text, before, name) {
        Act::Write => {
            root.write_atomic(name, text, None)
                .map_err(|e| format!("{name}: {e}"))?;
            report.written.push(name.clone());
            entries.push(new_entry);
        }
        Act::Same => {
            report.unchanged.push(name.clone());
            entries.push(new_entry);
        }
        Act::Keep => {
            report.forked.push(name.clone());
            let kept = before.and_then(|p| p.entry(name)).cloned();
            entries.push(kept.unwrap_or(Entry {
                release: "unpinned".into(),
                ..new_entry
            }));
        }
    }
    Ok(())
}

/// Pin `pack` into `into` (created if it does not exist).
///
/// # Errors
/// The folder cannot be made or written, or an earlier note carries a SHA-256 that the folder's
/// untouched files do not give (`sha256 mismatch`).
pub fn pin(pack: &Pack, into: &Path) -> Result<PinReport, String> {
    fs::create_dir_all(into).map_err(|e| format!("{}: {e}", into.display()))?;
    let root = Root::new(into).map_err(|e| e.to_string())?;
    let before = read_note(into)?;
    let mut report = PinReport::default();
    if let Some(note) = &before {
        let seal = seal_of(note, into);
        if seal == SiteSeal::Mismatch {
            return Err(format!(
                "sha256 mismatch: {} says {}, the files in the folder give another value; fix or remove it first",
                into.join(prov::FILE).display(),
                note.sha256.as_deref().unwrap_or_default()
            ));
        }
        report.earlier = Some(seal);
    }
    let mut entries = Vec::new();
    for (name, text) in &pack.files {
        pin_file(
            pack,
            into,
            &root,
            before.as_ref(),
            (name, text),
            (&mut report, &mut entries),
        )?;
    }
    let note = Prov {
        pack: pack.name.clone(),
        release: pack.release.clone(),
        tree: pack.tree(),
        source: pack.source.clone(),
        sha256: Some(pack.sha256()),
        entries,
    };
    root.write_atomic(prov::FILE, &note.render(), None)
        .map_err(|e| e.to_string())?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::scratch;

    fn pack(release: &str, a: &str, b: &str) -> Pack {
        Pack {
            name: "wiki".into(),
            release: release.into(),
            source: "test".into(),
            files: vec![("a.css".into(), a.into()), ("b.css".into(), b.into())],
        }
    }

    #[test]
    fn a_first_pin_writes_everything_and_a_second_changes_only_what_changed() {
        let d = scratch();
        let site = d.join("vendor/shell");
        let r = pin(&pack("r1", "a1\n", "b1\n"), &site).unwrap();
        assert_eq!((r.written.len(), r.forked.len()), (2, 0));
        let r = pin(&pack("r2", "a1\n", "b2\n"), &site).unwrap();
        assert_eq!(
            (r.unchanged.len(), r.written.len(), r.forked.len()),
            (1, 1, 0)
        );
        assert_eq!(fs::read_to_string(site.join("b.css")).unwrap(), "b2\n");
        let note = read_note(&site).unwrap().unwrap();
        assert_eq!(note.release, "r2");
        assert_eq!(note.entry("b.css").unwrap().release, "r2");
    }

    #[test]
    fn an_edited_file_is_reported_and_never_overwritten() {
        let d = scratch();
        let site = d.join("s");
        pin(&pack("r1", "a1\n", "b1\n"), &site).unwrap();
        fs::write(site.join("a.css"), "a-site-edit\n").unwrap();
        let r = pin(&pack("r2", "a2\n", "b2\n"), &site).unwrap();
        assert_eq!(r.forked, ["a.css"]);
        assert_eq!(r.written, ["b.css"]);
        assert_eq!(
            fs::read_to_string(site.join("a.css")).unwrap(),
            "a-site-edit\n"
        );
        let note = read_note(&site).unwrap().unwrap();
        assert_eq!(note.entry("a.css").unwrap().release, "r1");
        assert!(note.is_forked("a.css", "a-site-edit\n"));
        // pinning again keeps reporting it
        assert_eq!(
            pin(&pack("r2", "a2\n", "b2\n"), &site).unwrap().forked,
            ["a.css"]
        );
    }

    #[test]
    fn a_pin_writes_the_sha256_and_reads_an_old_note_without_one() {
        let d = scratch();
        let site = d.join("s");
        let r = pin(&pack("r1", "a1\n", "b1\n"), &site).unwrap();
        assert_eq!(r.earlier, None);
        let note = read_note(&site).unwrap().unwrap();
        assert_eq!(note.sha256, Some(pack("r1", "a1\n", "b1\n").sha256()));
        // an older note: the same note without its sha256 line
        let old = Prov {
            sha256: None,
            ..note
        };
        fs::write(site.join(prov::FILE), old.render()).unwrap();
        let r = pin(&pack("r2", "a2\n", "b2\n"), &site).unwrap();
        assert_eq!(r.earlier, Some(SiteSeal::Absent));
        assert_eq!(r.written.len(), 2);
        // the new note has one
        assert!(read_note(&site).unwrap().unwrap().sha256.is_some());
    }

    #[test]
    fn a_wrong_sha256_in_the_earlier_note_stops_the_pin_and_changes_nothing() {
        let d = scratch();
        let site = d.join("s");
        pin(&pack("r1", "a1\n", "b1\n"), &site).unwrap();
        let note = read_note(&site).unwrap().unwrap();
        let wrong = Prov {
            sha256: Some("0".repeat(64)),
            ..note
        };
        fs::write(site.join(prov::FILE), wrong.render()).unwrap();
        let e = pin(&pack("r2", "a2\n", "b2\n"), &site).unwrap_err();
        assert!(e.starts_with("sha256 mismatch"), "{e}");
        assert_eq!(fs::read_to_string(site.join("a.css")).unwrap(), "a1\n");
        assert_eq!(
            fs::read_to_string(site.join(prov::FILE)).unwrap(),
            wrong.render()
        );
    }

    #[test]
    fn an_edited_file_is_not_a_sha256_mismatch() {
        let d = scratch();
        let site = d.join("s");
        pin(&pack("r1", "a1\n", "b1\n"), &site).unwrap();
        fs::write(site.join("a.css"), "site\n").unwrap();
        let r = pin(&pack("r2", "a2\n", "b2\n"), &site).unwrap();
        assert_eq!(r.earlier, Some(SiteSeal::NotChecked));
        assert_eq!(r.forked, ["a.css"]);
    }

    #[test]
    fn a_file_the_site_already_had_is_kept_as_its_own() {
        let d = scratch();
        let site = d.join("s");
        fs::create_dir_all(&site).unwrap();
        fs::write(site.join("a.css"), "mine\n").unwrap();
        let r = pin(&pack("r1", "a1\n", "b1\n"), &site).unwrap();
        assert_eq!(
            (r.forked.as_slice(), r.written.as_slice()),
            (&["a.css".to_string()][..], &["b.css".to_string()][..])
        );
        assert_eq!(
            read_note(&site)
                .unwrap()
                .unwrap()
                .entry("a.css")
                .unwrap()
                .release,
            "unpinned"
        );
    }

    #[test]
    fn a_file_that_cannot_be_read_as_text_is_kept_not_overwritten() {
        let d = scratch();
        let site = d.join("s");
        pin(&pack("r1", "a1\n", "b1\n"), &site).unwrap();
        fs::write(site.join("a.css"), [0xff, 0xfe, b'x']).unwrap();
        let r = pin(&pack("r2", "a2\n", "b2\n"), &site).unwrap();
        assert_eq!(r.forked, ["a.css"]);
        assert_eq!(fs::read(site.join("a.css")).unwrap(), [0xff, 0xfe, b'x']);
    }

    #[test]
    fn a_provenance_note_that_cannot_be_parsed_stops_the_pin_and_is_left_alone() {
        let d = scratch();
        let site = d.join("s");
        pin(&pack("r1", "a1\n", "b1\n"), &site).unwrap();
        fs::write(site.join(prov::FILE), "garbage\n").unwrap();
        let e = pin(&pack("r2", "a2\n", "b2\n"), &site).unwrap_err();
        assert!(e.contains("fix or remove it"), "{e}");
        assert_eq!(
            fs::read_to_string(site.join(prov::FILE)).unwrap(),
            "garbage\n"
        );
        assert_eq!(fs::read_to_string(site.join("a.css")).unwrap(), "a1\n");
    }
}

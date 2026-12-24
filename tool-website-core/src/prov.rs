// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! The `PROVENANCE` note a pin leaves in a site's folder: which pack and release it came from, and
//! for each file the hash of the pack file the site's copy was based on, and that file's release.
//! A site file whose hash differs from its entry has been edited: it is forked.
//!
//! A note may also carry `pack_sha256:`, the SHA-256 of the pack's files at the pin (defined in
//! `pack::sha256_of`). It is optional: a note written before it existed is read as it always was.

use crate::pack::{is_sha256, sha256_of};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use tool_precedent_core::fence::hash;

/// The note's file name.
pub const FILE: &str = "PROVENANCE";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Hash of the pack file this copy was based on.
    pub hash: String,
    pub name: String,
    /// The release that file came from (`r1`), or `unpinned` for a file the site already had.
    pub release: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prov {
    pub pack: String,
    pub release: String,
    pub tree: String,
    pub source: String,
    /// SHA-256 of the pack's files at the pin; `None` in a note written before it existed.
    pub sha256: Option<String>,
    pub entries: Vec<Entry>,
}

/// What a note's SHA-256 says about the files now in a site's folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SiteSeal {
    /// The note has the line and the files in the folder give the same value.
    Verified,
    /// The note has no SHA-256 line (an older note).
    Absent,
    /// The note has the line, but the folder cannot be compared with it: a file is edited,
    /// missing, or from an earlier release than the note's.
    NotChecked,
    /// The note has the line, every file is as pinned by its FNV hash, and the SHA-256 differs.
    Mismatch,
}

impl Prov {
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = format!(
            "pack: {}\npack_release: {}\npack_tree: {}\nsource: {}\n",
            self.pack, self.release, self.tree, self.source
        );
        if let Some(h) = &self.sha256 {
            let _ = writeln!(out, "pack_sha256: {h}");
        }
        for e in &self.entries {
            let _ = writeln!(out, "{}  {}  {}", e.hash, e.name, e.release);
        }
        out
    }

    #[must_use]
    pub fn entry(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.name == name)
    }

    /// Is the site's text for `name` different from what it was pinned from?
    #[must_use]
    pub fn is_forked(&self, name: &str, site_text: &str) -> bool {
        self.entry(name).is_some_and(|e| e.hash != hash(site_text))
    }
}

/// Read a note.
///
/// # Errors
/// The text is not a well-formed note.
pub fn parse(text: &str) -> Result<Prov, String> {
    let mut lines = text.lines().peekable();
    let mut head = |key: &str| -> Result<String, String> {
        lines
            .next()
            .and_then(|l| l.strip_prefix(&format!("{key}: ")))
            .map(str::to_string)
            .ok_or_else(|| format!("PROVENANCE: expected `{key}: ...`"))
    };
    let (pack, release, tree, source) = (
        head("pack")?,
        head("pack_release")?,
        head("pack_tree")?,
        head("source")?,
    );
    let sha256 = match lines.next_if(|l| l.starts_with("pack_sha256: ")) {
        Some(l) => {
            let v = l.strip_prefix("pack_sha256: ").unwrap_or_default();
            if !is_sha256(v) {
                return Err("PROVENANCE: bad pack_sha256 line (want 64 lower-case hex)".into());
            }
            Some(v.to_string())
        }
        None => None,
    };
    let mut entries: Vec<Entry> = Vec::new();
    for line in lines {
        let parts: Vec<&str> = line.split("  ").collect();
        let [h, n, r] = parts.as_slice() else {
            return Err(format!("PROVENANCE: bad file line `{line}`"));
        };
        if !crate::pack::is_file_name(n) {
            return Err(format!(
                "PROVENANCE: `{n}` is not a plain file name (no folder part, not hidden)"
            ));
        }
        if entries.iter().any(|e| e.name == *n) {
            return Err(format!("PROVENANCE: `{n}` is listed twice"));
        }
        entries.push(Entry {
            hash: (*h).to_string(),
            name: (*n).to_string(),
            release: (*r).to_string(),
        });
    }
    Ok(Prov {
        pack,
        release,
        tree,
        source,
        sha256,
        entries,
    })
}

/// Compare a note's SHA-256 with the files now in `dir`. It can be checked only when every file
/// is there, is exactly as pinned (by its FNV hash) and came from the note's own release; then the
/// files are the pack's files and must give the note's value.
#[must_use]
pub fn seal_of(note: &Prov, dir: &Path) -> SiteSeal {
    let Some(want) = &note.sha256 else {
        return SiteSeal::Absent;
    };
    let mut texts: Vec<(String, String)> = Vec::new();
    for e in &note.entries {
        let Ok(t) = fs::read_to_string(dir.join(&e.name)) else {
            return SiteSeal::NotChecked;
        };
        if e.release != note.release || e.hash != hash(&t) {
            return SiteSeal::NotChecked;
        }
        texts.push((e.name.clone(), t));
    }
    if texts.is_empty() {
        return SiteSeal::NotChecked;
    }
    let files: Vec<(&str, &[u8])> = texts
        .iter()
        .map(|(n, t)| (n.as_str(), t.as_bytes()))
        .collect();
    if sha256_of(&files) == *want {
        SiteSeal::Verified
    } else {
        SiteSeal::Mismatch
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::scratch;

    #[test]
    fn a_note_round_trips_and_forks_are_found_by_hash() {
        let p = Prov {
            pack: "wiki".into(),
            release: "r2".into(),
            tree: "0123456789abcdef".into(),
            source: "somewhere".into(),
            sha256: None,
            entries: vec![Entry {
                hash: hash("a{}\n"),
                name: "app.css".into(),
                release: "r1".into(),
            }],
        };
        assert_eq!(parse(&p.render()).unwrap(), p);
        assert!(!p.is_forked("app.css", "a{}\n"));
        assert!(p.is_forked("app.css", "a{ }\n"));
        assert!(!p.is_forked("other.css", "x"));
        assert!(parse("pack: x\n").is_err());
    }

    fn pinned(dir: &Path, sha256: Option<String>) -> Prov {
        let files = [("a.css", "a{}\n"), ("b.css", "b{}\n")];
        for (n, t) in files {
            fs::write(dir.join(n), t).unwrap();
        }
        Prov {
            pack: "wiki".into(),
            release: "r1".into(),
            tree: "t".into(),
            source: "s".into(),
            sha256,
            entries: files
                .iter()
                .map(|(n, t)| Entry {
                    hash: hash(t),
                    name: (*n).into(),
                    release: "r1".into(),
                })
                .collect(),
        }
    }

    fn good_sha() -> String {
        sha256_of(&[("a.css", b"a{}\n"), ("b.css", b"b{}\n")])
    }

    #[test]
    fn a_note_with_a_sha256_round_trips_and_an_old_note_is_still_read() {
        let d = scratch();
        let p = pinned(&d, Some(good_sha()));
        assert!(p
            .render()
            .contains(&format!("pack_sha256: {}\n", good_sha())));
        assert_eq!(parse(&p.render()).unwrap(), p);
        let old = Prov { sha256: None, ..p };
        assert!(!old.render().contains("pack_sha256"));
        assert_eq!(parse(&old.render()).unwrap().sha256, None);
        let head = "pack: p\npack_release: r1\npack_tree: t\nsource: s\npack_sha256: ";
        assert!(parse(&format!("{head}xyz\n"))
            .unwrap_err()
            .contains("bad pack_sha256"));
    }

    #[test]
    fn the_sha256_of_a_clean_folder_is_verified_or_found_wrong() {
        let d = scratch();
        let p = pinned(&d, Some(good_sha()));
        assert_eq!(seal_of(&p, &d), SiteSeal::Verified);
        let wrong = Prov {
            sha256: Some("0".repeat(64)),
            ..p.clone()
        };
        assert_eq!(seal_of(&wrong, &d), SiteSeal::Mismatch);
        let old = Prov { sha256: None, ..p };
        assert_eq!(seal_of(&old, &d), SiteSeal::Absent);
    }

    #[test]
    fn a_folder_that_cannot_be_compared_is_not_checked_not_blamed() {
        let d = scratch();
        let p = pinned(&d, Some(good_sha()));
        fs::write(d.join("a.css"), "edited\n").unwrap();
        assert_eq!(seal_of(&p, &d), SiteSeal::NotChecked);
        fs::write(d.join("a.css"), "a{}\n").unwrap();
        let mut older = p.clone();
        older.entries[1].release = "r0".into();
        assert_eq!(seal_of(&older, &d), SiteSeal::NotChecked);
        let mut missing = p;
        missing.entries[0].name = "gone.css".into();
        assert_eq!(seal_of(&missing, &d), SiteSeal::NotChecked);
    }

    #[test]
    fn a_name_that_is_not_a_plain_file_name_or_is_listed_twice_is_refused() {
        let head = "pack: p\npack_release: r1\npack_tree: t\nsource: s\n";
        for bad in ["../x.css", "/etc/hostname", "sub/a.css", ".hidden", ""] {
            let e = parse(&format!("{head}0000  {bad}  r1\n")).unwrap_err();
            assert!(e.contains("not a plain file name"), "{bad}: {e}");
        }
        let e = parse(&format!("{head}0000  a.css  r1\n1111  a.css  r1\n")).unwrap_err();
        assert!(e.contains("twice"), "{e}");
        assert!(parse(&format!("{head}0000  a.css  r1\n1111  b.css  r2\n")).is_ok());
    }
}

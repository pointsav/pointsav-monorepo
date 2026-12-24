// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! `pins`: read the `PROVENANCE` note of each site folder and say which sites are behind the
//! core's release and how many of their files are forked. Counts only unless names are asked for.

use crate::pack::{release_number, Pack};
use crate::prov::{self, seal_of, Prov, SiteSeal};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

#[derive(Debug, PartialEq, Eq)]
pub enum State {
    Current,
    Behind,
    Ahead,
    OtherPack,
    Unreadable,
}

#[derive(Debug)]
pub struct Site {
    pub dir: String,
    pub state: State,
    pub release: String,
    pub forked: usize,
    pub missing: usize,
    /// What the note's SHA-256 says about the folder (and about the core, for the same release).
    pub seal: SiteSeal,
}

fn count_forks(note: &Prov, dir: &Path) -> (usize, usize) {
    let (mut forked, mut missing) = (0, 0);
    for e in &note.entries {
        match fs::read_to_string(dir.join(&e.name)) {
            Ok(t) if note.is_forked(&e.name, &t) => forked += 1,
            Ok(_) => {}
            Err(_) => missing += 1,
        }
    }
    (forked, missing)
}

/// Read one site folder against the core's pack.
#[must_use]
pub fn read_site(core: &Pack, dir: &Path) -> Site {
    let shown = dir.display().to_string();
    let note = fs::read_to_string(dir.join(prov::FILE))
        .ok()
        .and_then(|t| prov::parse(&t).ok());
    let Some(note) = note else {
        return Site {
            dir: shown,
            state: State::Unreadable,
            release: String::new(),
            forked: 0,
            missing: 0,
            seal: SiteSeal::Absent,
        };
    };
    let state = if note.pack == core.name {
        match (release_number(&note.release), release_number(&core.release)) {
            (Some(a), Some(b)) if a == b => State::Current,
            (Some(a), Some(b)) if a < b => State::Behind,
            (Some(_), Some(_)) => State::Ahead,
            _ => State::Unreadable,
        }
    } else {
        State::OtherPack
    };
    let (forked, missing) = count_forks(&note, dir);
    let mut seal = seal_of(&note, dir);
    let same_release_other_files = note.pack == core.name
        && note.release == core.release
        && note.sha256.as_ref().is_some_and(|h| *h != core.sha256());
    if same_release_other_files {
        seal = SiteSeal::Mismatch;
    }
    Site {
        dir: shown,
        state,
        release: note.release,
        forked,
        missing,
        seal,
    }
}

/// The read-out for a set of site folders.
#[must_use]
pub fn report(core: &Pack, dirs: &[&Path], names: bool) -> (String, bool) {
    let sites: Vec<Site> = dirs.iter().map(|d| read_site(core, d)).collect();
    let n = |s: &State| sites.iter().filter(|x| x.state == *s).count();
    let forked: usize = sites.iter().map(|s| s.forked).sum();
    let missing: usize = sites.iter().map(|s| s.missing).sum();
    let seals = |q: SiteSeal| sites.iter().filter(|x| x.seal == q).count();
    let mut out = format!(
        "core {} {}: {} site(s): {} current, {} behind, {} ahead, {} on another pack, {} unreadable; {} forked file(s), {} missing; sha256: {} verified, {} mismatch, {} no sha256, {} not checked\n",
        core.name,
        core.release,
        sites.len(),
        n(&State::Current),
        n(&State::Behind),
        n(&State::Ahead),
        n(&State::OtherPack),
        n(&State::Unreadable),
        forked,
        missing,
        seals(SiteSeal::Verified),
        seals(SiteSeal::Mismatch),
        seals(SiteSeal::Absent),
        seals(SiteSeal::NotChecked)
    );
    if names {
        for s in &sites {
            let _ = writeln!(
                out,
                "  {}  {:?} {}  forked {} missing {}  sha256 {:?}",
                s.dir, s.state, s.release, s.forked, s.missing, s.seal
            );
        }
    }
    let all_current = sites
        .iter()
        .all(|s| s.state == State::Current && s.missing == 0 && s.seal != SiteSeal::Mismatch);
    (out, all_current)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pin::pin;
    use crate::testutil::scratch;

    fn pack(release: &str, a: &str) -> Pack {
        Pack {
            name: "wiki".into(),
            release: release.into(),
            source: "t".into(),
            files: vec![("a.css".into(), a.into())],
        }
    }

    #[test]
    fn sites_behind_and_forked_are_counted_without_names() {
        let d = scratch();
        let (s1, s2, s3) = (d.join("s1"), d.join("s2"), d.join("s3"));
        for s in [&s1, &s2] {
            pin(&pack("r1", "a1\n"), s).unwrap();
        }
        pin(&pack("r2", "a2\n"), &s1).unwrap();
        fs::write(s2.join("a.css"), "edited\n").unwrap();
        let core = pack("r2", "a2\n");
        let dirs = [s1.as_path(), s2.as_path(), s3.as_path()];
        let (text, all_current) = report(&core, &dirs, false);
        assert!(
            text.contains(
                "1 current, 1 behind, 0 ahead, 0 on another pack, 1 unreadable; 1 forked file(s)"
            ),
            "{text}"
        );
        assert!(!text.contains("s1") && !all_current);
        assert!(report(&core, &dirs, true).0.contains("s2"));
        assert!(report(&core, &[s1.as_path()], false).1);
        // s1 is clean and its note has a sha256; s2 is edited, so not checked; s3 has no note
        assert!(
            text.contains("sha256: 1 verified, 0 mismatch, 1 no sha256, 1 not checked"),
            "{text}"
        );
    }

    #[test]
    fn a_wrong_sha256_in_a_note_is_counted_and_the_site_is_not_current() {
        let d = scratch();
        let s = d.join("s");
        pin(&pack("r1", "a1\n"), &s).unwrap();
        let core = pack("r1", "a1\n");
        assert!(report(&core, &[s.as_path()], false).1);
        let note = prov::parse(&fs::read_to_string(s.join(prov::FILE)).unwrap()).unwrap();
        let wrong = Prov {
            sha256: Some("0".repeat(64)),
            ..note
        };
        fs::write(s.join(prov::FILE), wrong.render()).unwrap();
        let (text, current) = report(&core, &[s.as_path()], true);
        assert!(!current);
        assert!(text.contains("0 verified, 1 mismatch"), "{text}");
        assert!(text.contains("Mismatch"), "{text}");
    }

    #[test]
    fn the_same_release_with_different_files_is_a_mismatch_even_when_the_site_is_edited() {
        let d = scratch();
        let s = d.join("s");
        pin(&pack("r1", "a1\n"), &s).unwrap();
        fs::write(s.join("a.css"), "edited\n").unwrap();
        let other_core = pack("r1", "different\n");
        let (text, current) = report(&other_core, &[s.as_path()], false);
        assert!(!current);
        assert!(text.contains("1 mismatch"), "{text}");
    }

    #[test]
    fn an_old_note_without_a_sha256_is_current_and_counted_as_no_sha256() {
        let d = scratch();
        let s = d.join("s");
        pin(&pack("r1", "a1\n"), &s).unwrap();
        let note = prov::parse(&fs::read_to_string(s.join(prov::FILE)).unwrap()).unwrap();
        fs::write(
            s.join(prov::FILE),
            Prov {
                sha256: None,
                ..note
            }
            .render(),
        )
        .unwrap();
        let (text, current) = report(&pack("r1", "a1\n"), &[s.as_path()], false);
        assert!(current, "{text}");
        assert!(
            text.contains("0 verified, 0 mismatch, 1 no sha256"),
            "{text}"
        );
    }
}

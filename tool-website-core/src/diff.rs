// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! `diff`: compare two folders byte for byte. Read-only.

use std::fs;
use std::path::Path;
use tool_precedent_core::tree::Root;
use tool_precedent_core::walk::{walk, Opts};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Diff {
    pub only_a: Vec<String>,
    pub only_b: Vec<String>,
    pub differ: Vec<String>,
    pub same: usize,
    /// Entries the walk skipped by rule in the first and the second folder (hidden folders, links,
    /// `target`, `node_modules`, `vendor-*`, entries that could not be read). They are not compared.
    pub skipped_a: usize,
    pub skipped_b: usize,
}

impl Diff {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.only_a.is_empty() && self.only_b.is_empty() && self.differ.is_empty()
    }
}

fn files(dir: &Path) -> Result<(Vec<String>, usize), String> {
    let root = Root::new(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    walk(&root, "", &Opts::default())
        .map(|w| (w.files, w.skipped.len()))
        .map_err(|e| e.to_string())
}

/// Compare every file under `a` with the same path under `b`. What the walk skips is counted in the
/// result and not compared, so a difference inside a hidden folder is not found.
///
/// # Errors
/// A folder cannot be read.
pub fn diff(a: &Path, b: &Path) -> Result<Diff, String> {
    let ((fa, skipped_a), (fb, skipped_b)) = (files(a)?, files(b)?);
    let mut d = Diff {
        skipped_a,
        skipped_b,
        ..Diff::default()
    };
    for f in &fa {
        if !fb.contains(f) {
            d.only_a.push(f.clone());
            continue;
        }
        let same = fs::read(a.join(f)).map_err(|e| format!("{f}: {e}"))?
            == fs::read(b.join(f)).map_err(|e| format!("{f}: {e}"))?;
        if same {
            d.same += 1;
        } else {
            d.differ.push(f.clone());
        }
    }
    d.only_b = fb.into_iter().filter(|f| !fa.contains(f)).collect();
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{put, scratch};

    #[test]
    fn two_folders_are_compared_byte_for_byte() {
        let d = scratch();
        for side in ["a", "b"] {
            put(&d, &format!("{side}/same.css"), "x\n");
            put(
                &d,
                &format!("{side}/edit.css"),
                if side == "a" { "1\n" } else { "2\n" },
            );
        }
        put(&d, "a/gone.css", "g\n");
        put(&d, "b/new.css", "n\n");
        let r = diff(&d.join("a"), &d.join("b")).unwrap();
        assert_eq!(
            (
                r.same,
                r.differ.as_slice(),
                r.only_a.as_slice(),
                r.only_b.as_slice()
            ),
            (
                1,
                &["edit.css".to_string()][..],
                &["gone.css".to_string()][..],
                &["new.css".to_string()][..]
            )
        );
        assert!(!r.is_empty());
        assert!(diff(&d.join("a"), &d.join("a")).unwrap().is_empty());
    }

    #[test]
    fn what_the_walk_skips_is_counted_not_hidden() {
        let d = scratch();
        for (side, text) in [("a", "1\n"), ("b", "2\n")] {
            put(&d, &format!("{side}/same.css"), "x\n");
            put(&d, &format!("{side}/.hidden/x.css"), text);
        }
        let r = diff(&d.join("a"), &d.join("b")).unwrap();
        assert!(r.is_empty(), "the compared files are the same");
        assert_eq!((r.same, r.skipped_a, r.skipped_b), (1, 1, 1));
    }
}

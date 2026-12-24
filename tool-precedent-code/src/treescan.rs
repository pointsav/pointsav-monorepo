// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! Read every Rust file in one tree and keep what the reports need. Read-only.
//!
//! A unit is the first folder under the root. Files directly in the root belong to no unit. The
//! shared walk already skips hidden folders, `target`, `node_modules`, `vendor-*` and symlinks;
//! this module also skips a nested `pointsav-monorepo/` (a clone's copy of the whole tree) and
//! generated files, and counts everything it skips.

use crate::items::{scan, FileScan};
use tool_precedent_core::tree::Root;
use tool_precedent_core::walk::{walk, Opts};

/// The folder name of a nested clone of the whole tree.
const NESTED: &str = "pointsav-monorepo";

#[derive(Debug)]
pub struct FileItems {
    pub unit: String,
    pub path: String,
    pub scan: FileScan,
}

#[derive(Debug, Default)]
pub struct Skips {
    /// Folders and links the shared walk skipped.
    pub walk: usize,
    pub nested_clone: usize,
    pub generated: usize,
    pub no_unit: usize,
    pub unreadable: usize,
}

#[derive(Debug, Default)]
pub struct TreeScan {
    pub files: Vec<FileItems>,
    pub skips: Skips,
}

/// A file is generated when one of its first five lines says so, or it sits in a `generated` folder.
fn is_generated(path: &str, src: &str) -> bool {
    if path.split('/').any(|c| c == "generated") {
        return true;
    }
    src.lines().take(5).any(|l| {
        let l = l.to_ascii_lowercase();
        l.contains("@generated") || l.contains("do not edit") || l.contains("code generated")
    })
}

/// Files under `tests/`, `benches/` and `examples/` are test code as a whole.
fn is_test_path(path: &str) -> bool {
    path.split('/')
        .any(|c| matches!(c, "tests" | "benches" | "examples"))
}

fn unit_of(path: &str) -> Option<String> {
    let mut parts = path.split('/');
    let first = parts.next()?;
    parts.next()?; // a file directly in the root has no unit
    Some(first.to_string())
}

/// Scan every `.rs` file under `root`.
///
/// # Errors
/// The walk itself failed (the root cannot be read).
pub fn scan_tree(root: &Root) -> Result<TreeScan, String> {
    let w = walk(
        root,
        "",
        &Opts {
            exts: &["rs"],
            keep: &[],
        },
    )
    .map_err(|e| e.to_string())?;
    let mut out = TreeScan::default();
    out.skips.walk = w.skipped.len();
    for path in w.files {
        if path.split('/').any(|c| c == NESTED) {
            out.skips.nested_clone += 1;
            continue;
        }
        let Some(unit) = unit_of(&path) else {
            out.skips.no_unit += 1;
            continue;
        };
        let Ok((src, _)) = root.read(&path) else {
            out.skips.unreadable += 1;
            continue;
        };
        if is_generated(&path, &src) {
            out.skips.generated += 1;
            continue;
        }
        let mut sc = scan(&src);
        if is_test_path(&path) {
            sc.items.iter_mut().for_each(|i| i.test = true);
        }
        out.files.push(FileItems {
            unit,
            path,
            scan: sc,
        });
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::missing_panics_doc)]
pub mod tests_support {
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    pub fn scratch() -> std::path::PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!(
            "tpcode-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&d).unwrap();
        d
    }

    pub fn put(d: &std::path::Path, rel: &str, text: &str) {
        let p = d.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::tests_support::{put, scratch};
    use super::*;
    use std::fs;

    #[test]
    fn units_skips_and_counts() {
        let d = scratch();
        put(&d, "svc-a/src/lib.rs", "fn a() {}\n");
        put(&d, "svc-b/src/gen.rs", "// @generated\nfn g() {}\n");
        put(&d, "svc-b/generated/x.rs", "fn x() {}\n");
        put(&d, "pointsav-monorepo/svc-c/src/lib.rs", "fn c() {}\n");
        put(&d, "vendor-x/src/lib.rs", "fn v() {}\n");
        put(&d, "top.rs", "fn t() {}\n");
        put(&d, "svc-a/README.md", "x");
        put(&d, "svc-a/tests/it.rs", "fn t() {}\n");
        let t = scan_tree(&Root::new(&d).unwrap()).unwrap();
        assert_eq!(t.files.len(), 2);
        assert_eq!(t.files[0].unit, "svc-a");
        assert_eq!(t.files[0].path, "svc-a/src/lib.rs");
        assert!(!t.files[0].scan.items[0].test);
        assert!(t.files[1].scan.items[0].test);
        let s = &t.skips;
        assert_eq!(
            (s.generated, s.nested_clone, s.no_unit, s.walk),
            (2, 1, 1, 1)
        );
        let _ = fs::remove_dir_all(d);
    }
}

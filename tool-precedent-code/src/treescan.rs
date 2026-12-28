// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! Read every Rust file in one tree and keep what the reports need. Read-only.
//!
//! A unit is the first folder under the root. Files directly in the root belong to no unit. The
//! shared walk already skips hidden folders, `target`, `node_modules`, `vendor-*` and symlinks;
//! this module also skips a nested `pointsav-monorepo/` (a clone's copy of the whole tree) and
//! generated files, and counts everything it skips.

use crate::items::{scan, FileScan};
use std::collections::BTreeMap;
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
    /// `#[cfg(test)] mod name;` declarations whose file is not in the scan (a `#[path]`, a file
    /// that does not exist, or one the walk skipped).
    pub test_mod_unresolved: usize,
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
    mark_test_modules(&mut out);
    Ok(out)
}

/// The files `#[cfg(test)] mod NAME;` in `path` can mean: the module folder is the declaring
/// file's own folder for `lib.rs`, `main.rs` and `mod.rs`, and a folder named after the file for
/// any other (`foo.rs` gives `foo/NAME.rs` and `foo/NAME/mod.rs`).
fn module_files(path: &str, name: &str) -> [String; 2] {
    let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
    let stem = file.strip_suffix(".rs").unwrap_or(file);
    let base = match (dir.is_empty(), matches!(stem, "lib" | "main" | "mod")) {
        (true, true) => String::new(),
        (false, true) => format!("{dir}/"),
        (true, false) => format!("{stem}/"),
        (false, false) => format!("{dir}/{stem}/"),
    };
    [format!("{base}{name}.rs"), format!("{base}{name}/mod.rs")]
}

/// Mark every file named by an out-of-line test module as test code, and count the names no file
/// was found for. A module of such a file that is itself out of line is not followed.
fn mark_test_modules(t: &mut TreeScan) {
    let index: BTreeMap<&str, usize> = t
        .files
        .iter()
        .enumerate()
        .map(|(k, f)| (f.path.as_str(), k))
        .collect();
    let mut hit: Vec<usize> = vec![];
    let mut unresolved = 0usize;
    for f in &t.files {
        for name in &f.scan.test_mods {
            let found = module_files(&f.path, name)
                .iter()
                .find_map(|c| index.get(c.as_str()).copied());
            match found {
                Some(k) => hit.push(k),
                None => unresolved += 1,
            }
        }
    }
    for k in hit {
        if let Some(f) = t.files.get_mut(k) {
            f.scan.items.iter_mut().for_each(|i| i.test = true);
        }
    }
    t.skips.test_mod_unresolved = unresolved;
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

    fn is_test(t: &TreeScan, path: &str) -> Vec<bool> {
        let f = t.files.iter().find(|f| f.path == path).unwrap();
        f.scan.items.iter().map(|i| i.test).collect()
    }

    #[test]
    fn an_out_of_line_test_module_makes_the_file_it_names_test_code() {
        let d = scratch();
        let decl = "#[cfg(test)]\nmod tests;\n#[cfg(test)]\nmod more;\nmod plain;\nfn p() {}\n";
        put(&d, "u-a/src/lib.rs", decl);
        put(&d, "u-a/src/tests.rs", "fn helper() {}\n");
        put(&d, "u-a/src/more/mod.rs", "fn helper2() {}\n");
        put(&d, "u-a/src/plain.rs", "fn other() {}\n");
        // a non-root file `foo.rs` names `foo/NAME.rs`
        put(&d, "u-a/src/foo.rs", "#[cfg(test)]\nmod t;\nfn q() {}\n");
        put(&d, "u-a/src/foo/t.rs", "fn helper3() {}\n");
        put(&d, "u-a/src/foo/t2.rs", "fn untouched() {}\n");
        // a declaration whose file is not there is counted
        put(&d, "u-b/src/lib.rs", "#[cfg(test)]\nmod gone;\nfn r() {}\n");
        let t = scan_tree(&Root::new(&d).unwrap()).unwrap();
        assert_eq!(is_test(&t, "u-a/src/lib.rs"), [false]);
        assert_eq!(is_test(&t, "u-a/src/tests.rs"), [true]);
        assert_eq!(is_test(&t, "u-a/src/more/mod.rs"), [true]);
        assert_eq!(is_test(&t, "u-a/src/foo/t.rs"), [true]);
        assert_eq!(is_test(&t, "u-a/src/foo/t2.rs"), [false]);
        assert_eq!(is_test(&t, "u-a/src/plain.rs"), [false]);
        assert_eq!(t.skips.test_mod_unresolved, 1);
        let _ = fs::remove_dir_all(d);
    }
}

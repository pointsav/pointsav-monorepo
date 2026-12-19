// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! `golden` gate: the IR dump of every corpus document that is dumped (`Entry::golden`), and the
//! layout dump of every such flow document (standard 14 faces, standard theme or the document's own), equal the files in
//! `assurance/golden/corpus/`. The older groups `assurance/golden/layout` and
//! `assurance/golden/tt` are compared by their own tests (`crates/layout/tests/golden.rs`,
//! `compat/typeset/tests/tt_corpus.rs`), which this gate does not repeat.
//!
//! Layout goldens use the standard 14 faces; the pinned PDFs use Tinos, so line breaks that
//! depend on Tinos widths, the edge band and resolved `PageRef` text are covered by the PDF
//! digests only.
//!
//! `--bless` rewrites the files from a fresh render. That re-baselines the goldens and needs
//! operator approval (`assurance/README.md`); review the diff first.

use crate::corpus::{entries, Entry};
use crate::util::{read_bytes, walk, Res, Verdict};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use tool_folio::{Body, Fonts, Theme};
use tool_folio_ir::dump;
use tool_folio_layout::{dump as layout_dump, layout, Options};

/// Directory of the corpus goldens.
pub(crate) fn dir(root: &Path) -> PathBuf {
    root.join("assurance/golden/corpus")
}

/// File name to expected content, for every corpus document.
pub(crate) fn expected(list: &[Entry]) -> Res<BTreeMap<String, String>> {
    let mut map = BTreeMap::new();
    for e in list.iter().filter(|e| e.golden) {
        map.insert(format!("{}.ir.txt", e.id), dump(&e.doc));
        if matches!(e.doc.body, Body::Flow(_)) {
            let theme = e.theme.clone().unwrap_or_else(Theme::standard);
            let tree = layout(&e.doc, &Fonts::std14(), &theme, &Options::default())
                .map_err(|err| format!("{}: layout: {err}", e.id))?;
            map.insert(format!("{}.layout.txt", e.id), layout_dump(&tree));
        }
    }
    Ok(map)
}

/// Differences between the expected files and the ones on disk (name to bytes).
pub(crate) fn compare(
    want: &BTreeMap<String, String>,
    have: &BTreeMap<String, Vec<u8>>,
) -> Vec<String> {
    let mut problems = Vec::new();
    for (name, text) in want {
        match have.get(name) {
            None => problems.push(format!("{name}: golden file missing")),
            Some(bytes) if bytes.as_slice() != text.as_bytes() => {
                problems.push(format!("{name}: differs from a fresh render"));
            }
            Some(_) => {}
        }
    }
    for name in have.keys().filter(|n| !want.contains_key(*n)) {
        problems.push(format!("{name}: golden file with no corpus document"));
    }
    problems
}

/// The files on disk, keyed by path relative to `d` with `/` separators, so that a file in a
/// subdirectory is a different key from a corpus file of the same name (and is reported as one
/// with no corpus document).
pub(crate) fn on_disk(d: &Path) -> Res<BTreeMap<String, Vec<u8>>> {
    let mut map = BTreeMap::new();
    for path in walk(d)? {
        let rel = path.strip_prefix(d).map_err(|e| e.to_string())?;
        let key: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        map.insert(key.join("/"), read_bytes(&path)?);
    }
    Ok(map)
}

/// Run the gate.
pub(crate) fn run(root: &Path, args: &[String]) -> Res<Verdict> {
    let want = expected(&entries())?;
    let d = dir(root);
    if args.iter().any(|a| a == "--bless") {
        fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        for (name, text) in &want {
            fs::write(d.join(name), text).map_err(|e| e.to_string())?;
        }
        eprintln!(
            "golden: {} files written. Re-baselining needs operator approval (assurance/README.md); review the diff.",
            want.len()
        );
        return Ok(Verdict::Pass(format!("{} files written", want.len())));
    }
    let problems = compare(&want, &on_disk(&d)?);
    if problems.is_empty() {
        return Ok(Verdict::Pass(format!(
            "{} corpus IR and layout dumps match fresh renders",
            want.len()
        )));
    }
    Ok(Verdict::Fail(problems))
}

#[cfg(test)]
mod tests {
    use super::{compare, dir, expected, on_disk, run};
    use crate::corpus::entries;
    use crate::util::{family_root, TempRoot, Verdict};
    use std::collections::BTreeMap;
    use std::fs;

    fn bless() -> Vec<String> {
        vec!["--bless".to_string()]
    }

    /// A changed, a missing and an extra golden file each fail the comparison; a fresh render
    /// of the corpus is the same twice.
    // REQ: FOLIO-REQ-189
    #[test]
    fn a_changed_missing_or_extra_golden_fails() {
        let want = expected(&entries()).unwrap();
        assert_eq!(want, expected(&entries()).unwrap());
        assert!(want.len() >= 10, "{}", want.len());
        let mut have: BTreeMap<String, Vec<u8>> = want
            .iter()
            .map(|(k, v)| (k.clone(), v.as_bytes().to_vec()))
            .collect();
        assert!(compare(&want, &have).is_empty());
        let first = want.keys().next().unwrap().clone();
        have.get_mut(&first).unwrap().push(b'x');
        assert_eq!(compare(&want, &have).len(), 1);
        have.remove(&first);
        assert!(compare(&want, &have)[0].contains("missing"));
        have.insert("zz.ir.txt".into(), Vec::new());
        assert!(compare(&want, &have)
            .iter()
            .any(|m| m.contains("no corpus document")));
    }

    /// The committed goldens equal a fresh render: drift is noticed by `cargo test --workspace`,
    /// not only by `cargo xtask golden`.
    // REQ: FOLIO-REQ-189
    #[test]
    fn the_committed_goldens_match_a_fresh_render() {
        let root = family_root().unwrap();
        let have = on_disk(&dir(&root)).unwrap();
        let want = expected(&entries()).unwrap();
        assert_eq!(compare(&want, &have), Vec::<String>::new());
        match run(&root, &[]).unwrap() {
            Verdict::Pass(_) => {}
            Verdict::Fail(p) => panic!("{p:?}"),
            Verdict::Na(m) => panic!("{m}"),
        }
    }

    /// A file of the same name in a subdirectory is not mistaken for the corpus file.
    // REQ: FOLIO-REQ-189
    #[test]
    fn a_same_named_file_in_a_subdirectory_is_extra() {
        let root = TempRoot::new("golden-sub");
        let d = dir(&root.0);
        fs::create_dir_all(d.join("old")).unwrap();
        let want = expected(&entries()).unwrap();
        let name = want.keys().next().unwrap().clone();
        fs::write(d.join("old").join(&name), "stale").unwrap();
        let have = on_disk(&d).unwrap();
        assert!(
            have.contains_key(&format!("old/{name}")),
            "{:?}",
            have.keys()
        );
        let p = compare(&want, &have);
        assert!(
            p.iter()
                .any(|m| m == &format!("{name}: golden file missing")),
            "{p:?}"
        );
        assert!(
            p.iter()
                .any(|m| m.starts_with("old/") && m.contains("no corpus document")),
            "{p:?}"
        );
    }

    /// `run` without `--bless` compares and writes nothing; `--bless` writes the corpus files
    /// and the next plain run passes; a corrupted file then fails.
    // REQ: FOLIO-REQ-189
    #[test]
    fn run_compares_and_blesses_only_when_asked() {
        let root = TempRoot::new("golden-run");
        let d = dir(&root.0);
        // No directory, no files: the plain run fails and creates nothing.
        match run(&root.0, &[]).unwrap() {
            Verdict::Fail(p) => assert!(p.iter().any(|m| m.contains("missing")), "{p:?}"),
            _ => panic!("a missing golden directory must fail"),
        }
        assert!(!d.exists(), "a plain run must not write");

        assert!(matches!(run(&root.0, &bless()), Ok(Verdict::Pass(_))));
        let written = on_disk(&d).unwrap();
        assert_eq!(written.len(), expected(&entries()).unwrap().len());
        assert!(matches!(run(&root.0, &[]), Ok(Verdict::Pass(_))));

        let name = written.keys().next().unwrap().clone();
        fs::write(d.join(&name), "changed").unwrap();
        match run(&root.0, &[]).unwrap() {
            Verdict::Fail(p) => assert!(p.iter().any(|m| m.contains(&name)), "{p:?}"),
            _ => panic!("a changed golden must fail"),
        }
        assert_eq!(fs::read_to_string(d.join(&name)).unwrap(), "changed");
    }
}

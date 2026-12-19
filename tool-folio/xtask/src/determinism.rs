// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! `determinism` gate: every (document, target) of the synthetic corpus renders twice in this
//! process to the same bytes, and the SHA-256 of those bytes is the one pinned in
//! `assurance/golden/determinism.tsv`. The same check run under a debug and a release build, and
//! on a second host, against the one table is what proves that the output does not depend on the
//! build profile or the machine (REQ-003).
//!
//! `--print` writes the table to standard output for re-baselining. Re-baselining changes the
//! pins and needs operator approval (`assurance/README.md`).

use crate::corpus::{render_all, Sample};
use crate::util::{read, Res, Verdict};
use std::path::{Path, PathBuf};
use tool_folio_codec::sha256_hex;

/// Table header line.
const HEADER: &str = "id\ttarget\tbytes\tsha256";

/// One row of the pinned table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pin {
    /// `id` and `target`, tab separated.
    pub(crate) key: String,
    /// Length of the output in bytes.
    pub(crate) bytes: String,
    /// Lowercase hexadecimal SHA-256.
    pub(crate) sha256: String,
}

/// Path of the pinned table.
pub(crate) fn table_path(root: &Path) -> PathBuf {
    root.join("assurance/golden/determinism.tsv")
}

/// The pins of freshly rendered samples.
pub(crate) fn pins_of(samples: &[Sample]) -> Vec<Pin> {
    samples
        .iter()
        .map(|s| Pin {
            key: format!("{}\t{}", s.id, s.target),
            bytes: s.bytes.len().to_string(),
            sha256: sha256_hex(&s.bytes),
        })
        .collect()
}

/// The table text of a set of pins.
pub(crate) fn format_table(pins: &[Pin]) -> String {
    let rows: Vec<String> = pins
        .iter()
        .map(|p| format!("{}\t{}\t{}\n", p.key, p.bytes, p.sha256))
        .collect();
    format!("{HEADER}\n{}", rows.concat())
}

/// Parse a table; a malformed line is an error naming it. Lines starting with `#` are comments
/// (the toolchain record) and are skipped.
pub(crate) fn parse_table(text: &str) -> Res<Vec<Pin>> {
    let mut lines = text.lines().filter(|l| !l.starts_with('#'));
    if lines.next() != Some(HEADER) {
        return Err(format!("table header is not `{HEADER}`"));
    }
    let mut pins = Vec::new();
    for (n, line) in lines.enumerate() {
        let cols: Vec<&str> = line.split('\t').collect();
        let [id, target, bytes, sha] = cols[..] else {
            return Err(format!(
                "table row {}: expected 4 columns",
                n.saturating_add(2)
            ));
        };
        pins.push(Pin {
            key: format!("{id}\t{target}"),
            bytes: bytes.to_string(),
            sha256: sha.to_string(),
        });
    }
    Ok(pins)
}

/// Differences between the pinned rows and the fresh ones: a changed row, a rendered row that is
/// not pinned, a pinned row that was not rendered, or a key pinned twice.
pub(crate) fn compare(pinned: &[Pin], fresh: &[Pin]) -> Vec<String> {
    let mut problems = Vec::new();
    for f in fresh {
        let shown = f.key.replace('\t', " ");
        let found: Vec<&Pin> = pinned.iter().filter(|p| p.key == f.key).collect();
        match found.as_slice() {
            [] => problems.push(format!("{shown}: rendered but not in the pinned table")),
            [p] if *p == f => {}
            [p] => problems.push(format!(
                "{shown}: pinned {} bytes {}, now {} bytes {}",
                p.bytes, p.sha256, f.bytes, f.sha256
            )),
            _ => problems.push(format!("{shown}: pinned more than once")),
        }
    }
    for p in pinned {
        if !fresh.iter().any(|f| f.key == p.key) {
            problems.push(format!(
                "{}: pinned but not rendered",
                p.key.replace('\t', " ")
            ));
        }
    }
    problems
}

/// Samples that differ between two renders of the corpus in this process.
pub(crate) fn repeat_problems(a: &[Sample], b: &[Sample]) -> Vec<String> {
    let mut problems = Vec::new();
    if a.len() != b.len() {
        problems.push("the two renders have different numbers of outputs".to_string());
    }
    for (x, y) in a.iter().zip(b.iter()) {
        if x.id != y.id || x.target != y.target || x.bytes != y.bytes {
            problems.push(format!("{} {}: two renders differ", x.id, x.target));
        }
    }
    problems
}

/// Build profile of this binary, for the message.
fn profile() -> &'static str {
    if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    }
}

/// Run the gate.
pub(crate) fn run(root: &Path, args: &[String]) -> Res<Verdict> {
    run_with(root, args, render_all)
}

/// Run the gate with `source` standing for one render of the whole corpus.
pub(crate) fn run_with(
    root: &Path,
    args: &[String],
    source: impl Fn() -> Res<Vec<Sample>>,
) -> Res<Verdict> {
    let first = source()?;
    let second = source()?;
    let mut problems = repeat_problems(&first, &second);
    let fresh = pins_of(&first);
    if args.iter().any(|a| a == "--print") {
        if !problems.is_empty() {
            return Err(format!(
                "refusing to print a table: the repeat check failed: {}",
                problems.join("; ")
            ));
        }
        print!("{}", format_table(&fresh));
        eprintln!(
            "determinism: table printed. Re-baselining assurance/golden/determinism.tsv changes the \
             pinned output and needs operator approval (assurance/README.md)."
        );
        return Ok(Verdict::Pass(format!("{} rows printed", fresh.len())));
    }
    let pinned = parse_table(&read(&table_path(root))?)?;
    problems.extend(compare(&pinned, &fresh));
    if problems.is_empty() {
        return Ok(Verdict::Pass(format!(
            "{} outputs rendered twice equal and match the pinned table; {} build{}",
            fresh.len(),
            profile(),
            profile_note()
        )));
    }
    Ok(Verdict::Fail(problems))
}

/// Said after a pass in a debug build: that run does not cover the release profile.
fn profile_note() -> &'static str {
    if cfg!(debug_assertions) {
        " (release profile not checked by this run: see assurance/README.md)"
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::{
        compare, format_table, parse_table, pins_of, repeat_problems, run_with, table_path,
    };
    use crate::corpus::{render_all, Sample};
    use crate::util::{family_root, read, TempRoot, Verdict};
    use std::cell::Cell;
    use std::fs;
    use std::path::Path;

    fn fake(a: &[u8], b: &[u8]) -> Vec<Sample> {
        let s = |id: &str, bytes: &[u8]| Sample {
            id: id.into(),
            target: "pdf",
            bytes: bytes.to_vec(),
        };
        vec![s("a", a), s("b", b)]
    }

    /// A scratch root holding a table for `samples`.
    fn root_with_table(samples: &[Sample]) -> TempRoot {
        let root = TempRoot::new("determinism");
        write_table(&root.0, &format_table(&pins_of(samples)));
        root
    }

    fn write_table(root: &Path, text: &str) {
        let path = table_path(root);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn fails(v: Verdict) -> Vec<String> {
        match v {
            Verdict::Fail(p) => p,
            Verdict::Pass(m) | Verdict::Na(m) => panic!("expected FAIL, got: {m}"),
        }
    }

    /// `run` passes on a matching table, fails on a corrupted one, and a missing table is an
    /// error, not a pass.
    // REQ: FOLIO-REQ-186
    // REQ: FOLIO-REQ-187
    #[test]
    fn run_compares_against_the_table() {
        let good = fake(b"one", b"two");
        let root = root_with_table(&good);
        let src = || Ok(fake(b"one", b"two"));
        assert!(matches!(run_with(&root.0, &[], src), Ok(Verdict::Pass(_))));

        let changed = || Ok(fake(b"one", b"three"));
        let p = fails(run_with(&root.0, &[], changed).unwrap());
        assert!(p.iter().any(|m| m.contains("pinned")), "{p:?}");

        let mut text = fs::read_to_string(table_path(&root.0)).unwrap();
        text = text.replacen("\t3\t", "\t4\t", 1);
        write_table(&root.0, &text);
        assert!(!fails(run_with(&root.0, &[], src).unwrap()).is_empty());

        let empty = TempRoot::new("determinism-empty");
        assert!(run_with(&empty.0, &[], src).is_err());
        write_table(&empty.0, "not a table\n");
        assert!(run_with(&empty.0, &[], src).is_err());
    }

    /// A render that differs from the previous one in the same run fails, even when the table
    /// matches the first render.
    // REQ: FOLIO-REQ-186
    #[test]
    fn run_fails_when_the_repeat_differs() {
        let root = root_with_table(&fake(b"one", b"two"));
        let n = Cell::new(0_u8);
        let flaky = || {
            n.set(n.get().saturating_add(1));
            Ok(if n.get() == 1 {
                fake(b"one", b"two")
            } else {
                fake(b"one", b"twO")
            })
        };
        let p = fails(run_with(&root.0, &[], flaky).unwrap());
        assert!(p.iter().any(|m| m.contains("two renders differ")), "{p:?}");
    }

    /// `--print` refuses when the repeat check failed, and never reads or writes the table.
    // REQ: FOLIO-REQ-186
    #[test]
    fn print_refuses_after_a_repeat_failure_and_does_not_write() {
        let root = TempRoot::new("determinism-print");
        let n = Cell::new(0_u8);
        let flaky = || {
            n.set(n.get().saturating_add(1));
            Ok(fake(b"one", if n.get() == 1 { b"x" } else { b"y" }))
        };
        let args = ["--print".to_string()];
        assert!(run_with(&root.0, &args, flaky).is_err());
        let steady = || Ok(fake(b"one", b"two"));
        assert!(matches!(
            run_with(&root.0, &args, steady),
            Ok(Verdict::Pass(_))
        ));
        assert!(!table_path(&root.0).exists(), "--print must not write");
    }

    /// A table with comment lines parses to the same pins.
    // REQ: FOLIO-REQ-187
    #[test]
    fn comment_lines_in_the_table_are_skipped() {
        let pins = pins_of(&fake(b"one", b"two"));
        let text = format_table(&pins);
        let with = format!("# toolchain: test\n{text}# another\n");
        assert_eq!(parse_table(&with).unwrap(), pins);
    }

    /// Two renders of the whole corpus in one process are byte-equal.
    // REQ: FOLIO-REQ-186
    #[test]
    fn two_renders_of_the_corpus_are_equal() {
        let a = render_all().unwrap();
        let b = render_all().unwrap();
        assert!(a.len() >= 26, "corpus too small: {}", a.len());
        assert_eq!(repeat_problems(&a, &b), Vec::<String>::new());
    }

    /// The output equals the pinned table. `cargo test --workspace` runs this in the debug and
    /// in the `--release` profile against the one table, which is the debug-equals-release proof.
    // REQ: FOLIO-REQ-187
    #[test]
    fn the_corpus_matches_the_pinned_table() {
        let root = family_root().unwrap();
        let pinned = parse_table(&read(&table_path(&root)).unwrap()).unwrap();
        let fresh = pins_of(&render_all().unwrap());
        assert_eq!(compare(&pinned, &fresh), Vec::<String>::new());
    }

    /// The corpus reaches every target and the PDF merge.
    // REQ: FOLIO-REQ-188
    #[test]
    fn the_corpus_covers_every_target() {
        let samples = render_all().unwrap();
        for t in ["pdf", "docx", "html", "xlsx", "csv", "pdf-merge"] {
            assert!(samples.iter().any(|s| s.target == t), "no {t} output");
        }
        assert!(samples.iter().all(|s| !s.bytes.is_empty()));
    }

    fn sample_pins() -> Vec<super::Pin> {
        let s = |id: &str, b: &[u8]| Sample {
            id: id.into(),
            target: "pdf",
            bytes: b.to_vec(),
        };
        pins_of(&[s("a", b"one"), s("b", b"two")])
    }

    /// A corrupted digest, a missing row and an extra row each make the comparison fail, and a
    /// table survives a format and parse round trip.
    // REQ: FOLIO-REQ-188
    #[test]
    fn a_corrupted_missing_or_extra_row_fails() {
        let good = sample_pins();
        assert!(compare(&good, &good).is_empty());
        let parsed = parse_table(&format_table(&good)).unwrap();
        assert_eq!(parsed, good);

        let mut corrupt = good.clone();
        corrupt[1].sha256.replace_range(0..1, "0");
        corrupt[1].sha256.replace_range(1..2, "0");
        corrupt[1].sha256.replace_range(2..3, "0");
        let r = compare(&corrupt, &good);
        assert_eq!(r.len(), 1, "{r:?}");
        assert!(r[0].contains("pinned"), "{r:?}");

        let missing = vec![good[0].clone()];
        let r = compare(&missing, &good);
        assert!(
            r.iter().any(|m| m.contains("not in the pinned table")),
            "{r:?}"
        );

        let mut extra = good.clone();
        extra.push(super::Pin {
            key: "c\tpdf".into(),
            bytes: "1".into(),
            sha256: "00".into(),
        });
        let r = compare(&extra, &good);
        assert!(
            r.iter().any(|m| m.contains("pinned but not rendered")),
            "{r:?}"
        );

        let mut twice = good.clone();
        twice.push(good[0].clone());
        assert!(compare(&twice, &good)
            .iter()
            .any(|m| m.contains("more than once")));
    }

    /// A malformed table is an error, never a pass.
    // REQ: FOLIO-REQ-188
    #[test]
    fn a_malformed_table_is_an_error() {
        assert!(parse_table("").is_err());
        assert!(parse_table("id\ttarget\tbytes\tsha256\nonly\ttwo\n").is_err());
        assert!(parse_table("wrong header\n").is_err());
    }

    /// Outputs that differ between two renders are reported.
    // REQ: FOLIO-REQ-186
    #[test]
    fn a_repeat_that_differs_is_reported() {
        let s = |b: &[u8]| Sample {
            id: "a".into(),
            target: "pdf",
            bytes: b.to_vec(),
        };
        assert!(repeat_problems(&[s(b"x")], &[s(b"x")]).is_empty());
        assert_eq!(repeat_problems(&[s(b"x")], &[s(b"y")]).len(), 1);
        assert_eq!(repeat_problems(&[s(b"x")], &[]).len(), 1);
    }
}

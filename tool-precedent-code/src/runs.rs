// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! Run records: what was run, against which source, with what result.
//!
//! `run` executes one of three fixed commands (`cargo test`, `cargo clippy`, `cargo fmt --check`)
//! in a unit's folder and writes one small file, `<id>.run`, in the archive's `code/` folder:
//! `key: value` lines in a fixed order. The file names the tool, the unit, a sha256 fingerprint of
//! every file the unit holds, the exit code, the test counts, a hash of the captured output, and a
//! hash of this program. `fresh` recomputes the fingerprint and says whether a passing record
//! exists for exactly that tree. So "the tests pass" can be recomputed instead of read from a
//! commit message, and a record for an older tree is reported as stale, not as a pass.
//!
//! Honest limit (SYS-ADR-07): a hand-written file in the right shape passes the shape check. A run
//! record shows consistency and that the tool executed the command; it does not show who ran it.
//! The fingerprint covers the unit's own files only, not the crates it depends on, and not the
//! toolchain or the environment.

use crate::sha256::sha256_hex;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::Command;
use tool_precedent_core::tree::Root;
use tool_precedent_core::walk::{walk, Opts};

/// The closed list of things `run` may execute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Test,
    Clippy,
    Fmt,
}

impl Tool {
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Tool::Test => "test",
            Tool::Clippy => "clippy",
            Tool::Fmt => "fmt",
        }
    }

    #[must_use]
    pub fn from_word(w: &str) -> Option<Self> {
        [Tool::Test, Tool::Clippy, Tool::Fmt]
            .into_iter()
            .find(|t| t.word() == w)
    }

    /// The arguments after `cargo`, for the package `pkg`. `fmt` only checks; nothing is rewritten.
    fn args(self, pkg: &str) -> Vec<String> {
        let own = |v: &[&str]| v.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        let mut a = match self {
            Tool::Test => own(&["test", "-p"]),
            Tool::Clippy => own(&["clippy", "-p"]),
            Tool::Fmt => own(&["fmt", "-p"]),
        };
        a.push(pkg.to_string());
        match self {
            Tool::Test => {}
            Tool::Clippy => a.extend(own(&["--all-targets", "--no-deps", "--", "-D", "warnings"])),
            Tool::Fmt => a.extend(own(&["--", "--check"])),
        }
        a
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub unit: String,
    pub tool: Tool,
    /// sha256 of the unit's files (see [`tree_fingerprint`]).
    pub tree: String,
    pub exit: i32,
    pub passed: u32,
    pub failed: u32,
    pub ignored: u32,
    /// sha256 of the captured output (standard output, then standard error).
    pub out_hash: String,
    /// sha256 of the `tool-precedent-code` binary that wrote the record.
    pub runner: String,
    pub date: String,
}

impl Run {
    /// First 16 hex of sha256 over every field, joined with `|`.
    #[must_use]
    pub fn id(&self) -> String {
        let text = format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.tool.word(),
            self.unit,
            self.tree,
            self.exit,
            self.passed,
            self.failed,
            self.ignored,
            self.out_hash,
            self.runner,
            self.date
        );
        sha256_hex(text.as_bytes()).chars().take(16).collect()
    }

    #[must_use]
    pub fn file_name(&self) -> String {
        format!("{}.run", self.id())
    }

    /// The file text: `key: value` lines in a fixed order.
    #[must_use]
    pub fn render(&self) -> String {
        let lines = [
            ("id", self.id()),
            ("tool", self.tool.word().to_string()),
            ("unit", self.unit.clone()),
            ("tree", self.tree.clone()),
            ("exit", self.exit.to_string()),
            ("passed", self.passed.to_string()),
            ("failed", self.failed.to_string()),
            ("ignored", self.ignored.to_string()),
            ("out_hash", self.out_hash.clone()),
            ("runner", self.runner.clone()),
            ("date", self.date.clone()),
        ];
        let mut out = String::new();
        for (k, v) in &lines {
            let _ = writeln!(out, "{k}: {v}");
        }
        out
    }

    /// A run passes when the command exited 0 and, for tests, none failed and at least one test
    /// ran: a run that executed no test shows nothing, so it does not count as a pass.
    #[must_use]
    pub fn ok(&self) -> bool {
        self.exit == 0 && self.failed == 0 && (self.tool != Tool::Test || self.passed > 0)
    }
}

/// A unit name a record can carry: lower-case letters, digits and hyphens, not empty. A name
/// outside this is refused when a run starts, because `parse` would drop its record later.
#[must_use]
pub fn valid_unit(u: &str) -> bool {
    !u.is_empty()
        && u.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

fn is_hex(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// Parse one run file; it must equal exactly what [`Run::render`] gives for the run it describes.
///
/// # Errors
/// The text is not exactly one well-formed run record.
pub fn parse(text: &str) -> Result<Run, String> {
    let mut m = std::collections::BTreeMap::new();
    for line in text.lines() {
        let (k, v) = line.split_once(": ").ok_or("a line is not `key: value`")?;
        if m.insert(k, v).is_some() {
            return Err(format!("{k} given twice"));
        }
    }
    let get = |k: &str| m.get(k).copied().unwrap_or_default();
    let num = |k: &str| {
        get(k)
            .parse::<u32>()
            .map_err(|_| format!("{k} is not a number"))
    };
    let run = Run {
        unit: get("unit").into(),
        tool: Tool::from_word(get("tool")).ok_or("unknown tool")?,
        tree: get("tree").into(),
        exit: get("exit").parse().map_err(|_| "exit is not a number")?,
        passed: num("passed")?,
        failed: num("failed")?,
        ignored: num("ignored")?,
        out_hash: get("out_hash").into(),
        runner: get("runner").into(),
        date: get("date").into(),
    };
    let valid = valid_unit(&run.unit)
        && is_hex(&run.tree, 64)
        && is_hex(&run.out_hash, 64)
        && is_hex(&run.runner, 64)
        && crate::rows::is_date(&run.date);
    if !valid {
        return Err("a field has the wrong shape".into());
    }
    if run.render() != text {
        return Err("not in the exact form of a run record (keys, order, id)".into());
    }
    Ok(run)
}

/// A sha256 over every file a unit holds: `path`, a NUL, the file's sha256, a newline, in path
/// order. The shared walk skips hidden folders (except `.cargo`, which can change what cargo
/// does, so its files are covered), `target`, `node_modules`, `vendor-*` and symlinks. What it
/// skipped is added to the text as `skipped`, a NUL and the path, so a new or removed hidden
/// folder, link or unreadable entry changes the fingerprint. The contents of skipped folders and
/// the targets of links are not covered: only their names are.
/// Returns the fingerprint and the number of files.
///
/// # Errors
/// The unit cannot be walked or a file cannot be read.
pub fn tree_fingerprint(root: &Root, unit: &str) -> Result<(String, usize), String> {
    let opts = Opts {
        keep: &[".cargo"],
        ..Opts::default()
    };
    let w = walk(root, unit, &opts).map_err(|e| e.to_string())?;
    let mut manifest = String::new();
    for path in &w.files {
        let p = root.resolve(path).map_err(|e| e.to_string())?;
        let bytes = fs::read(&p).map_err(|e| format!("{path}: {e}"))?;
        let _ = writeln!(manifest, "{path}\0{}", sha256_hex(&bytes));
    }
    for path in &w.skipped {
        let _ = writeln!(manifest, "skipped\0{path}");
    }
    Ok((sha256_hex(manifest.as_bytes()), w.files.len()))
}

/// Sum the `test result:` lines of `cargo test` output: passed, failed, ignored.
#[must_use]
pub fn count_tests(output: &str) -> (u32, u32, u32) {
    let (mut p, mut f, mut i) = (0u32, 0u32, 0u32);
    for line in output.lines().filter(|l| l.starts_with("test result:")) {
        for part in line.split(';') {
            let words: Vec<&str> = part.split_whitespace().collect();
            let n = words
                .iter()
                .rev()
                .skip(1)
                .find_map(|w| w.parse::<u32>().ok())
                .unwrap_or(0);
            if part.contains("passed") {
                p = p.saturating_add(n);
            } else if part.contains("failed") {
                f = f.saturating_add(n);
            } else if part.contains("ignored") {
                i = i.saturating_add(n);
            }
        }
    }
    (p, f, i)
}

/// Today's date in UTC, `YYYY-MM-DD`, from the system clock.
#[must_use]
pub fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    date_of_days(i64::try_from(secs / 86_400).unwrap_or(0))
}

/// Civil date from days since 1970-01-01 (proleptic Gregorian).
#[must_use]
pub fn date_of_days(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// The package name in `<unit>/Cargo.toml` (`name = "..."` under `[package]`).
fn package_name(root: &Root, unit: &str) -> Result<String, String> {
    let (text, _) = root
        .read(&format!("{unit}/Cargo.toml"))
        .map_err(|_| format!("{unit} has no Cargo.toml at its root"))?;
    let mut in_package = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_package = line == "[package]";
        } else if in_package {
            if let Some(rest) = line.strip_prefix("name") {
                let value = rest.trim_start().strip_prefix('=').unwrap_or_default();
                return Ok(value.trim().trim_matches('"').to_string());
            }
        }
    }
    Err(format!("{unit}/Cargo.toml has no package name"))
}

/// The sha256 of the running program, so a record says which build of this tool wrote it.
fn runner_hash() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let bytes = fs::read(&exe).map_err(|e| format!("{}: {e}", exe.display()))?;
    Ok(sha256_hex(&bytes))
}

/// Run `tool` in `unit` and make the record. The tree must be the same before and after.
///
/// # Errors
/// The unit has no package, the command could not start, the tree changed during the run, or the
/// program could not read itself.
pub fn execute(root: &Root, unit: &str, tool: Tool) -> Result<Run, String> {
    let pkg = package_name(root, unit)?;
    let (tree, _) = tree_fingerprint(root, unit)?;
    let dir = root.resolve(unit).map_err(|e| e.to_string())?;
    let out = Command::new("cargo")
        .args(tool.args(&pkg))
        .current_dir(&dir)
        .env("CARGO_TERM_COLOR", "never")
        .output()
        .map_err(|e| format!("cargo could not start: {e}"))?;
    let (after, _) = tree_fingerprint(root, unit)?;
    if after != tree {
        return Err(format!(
            "the files of {unit} changed while the command ran; no record written"
        ));
    }
    let mut all = out.stdout.clone();
    all.extend_from_slice(&out.stderr);
    let text = String::from_utf8_lossy(&out.stdout);
    let (passed, failed, ignored) = if tool == Tool::Test {
        count_tests(&text)
    } else {
        (0, 0, 0)
    };
    Ok(Run {
        unit: unit.to_string(),
        tool,
        tree,
        exit: out.status.code().unwrap_or(-1),
        passed,
        failed,
        ignored,
        out_hash: sha256_hex(&all),
        runner: runner_hash()?,
        date: today(),
    })
}

/// Every well-formed run record in `code_dir`, and the paths of files that are not.
///
/// # Errors
/// The folder cannot be walked.
pub fn load(code_dir: &Path) -> Result<(Vec<Run>, Vec<String>), String> {
    if !code_dir.exists() {
        return Ok((vec![], vec![]));
    }
    let root = Root::new(code_dir).map_err(|e| e.to_string())?;
    let w = walk(
        &root,
        "",
        &Opts {
            exts: &["run"],
            keep: &[],
        },
    )
    .map_err(|e| e.to_string())?;
    let (mut good, mut bad) = (vec![], vec![]);
    for path in w.files {
        let name = path.rsplit('/').next().unwrap_or_default().to_string();
        match root
            .read(&path)
            .map_err(|e| e.to_string())
            .and_then(|(t, _)| parse(&t))
        {
            Ok(r) if r.file_name() == name => good.push(r),
            _ => bad.push(path),
        }
    }
    Ok((good, bad))
}

/// What `fresh` found for one unit and tool.
#[derive(Debug, PartialEq, Eq)]
pub enum Fresh {
    /// A record for exactly this tree, and it passed.
    Pass(Run),
    /// A record for exactly this tree, and it did not pass.
    Fail(Run),
    /// Records exist for this unit and tool, but none for this tree.
    Stale { last_date: String },
    /// No record for this unit and tool.
    None,
}

/// Compare the unit's current tree with the records in `code_dir`.
///
/// # Errors
/// The tree cannot be fingerprinted or the folder cannot be read.
pub fn fresh(root: &Root, unit: &str, tool: Tool, code_dir: &Path) -> Result<Fresh, String> {
    let (tree, _) = tree_fingerprint(root, unit)?;
    let (runs, _) = load(code_dir)?;
    let mine: Vec<&Run> = runs
        .iter()
        .filter(|r| r.unit == unit && r.tool == tool)
        .collect();
    if let Some(r) = mine.iter().find(|r| r.tree == tree && r.ok()) {
        return Ok(Fresh::Pass((*r).clone()));
    }
    if let Some(r) = mine.iter().find(|r| r.tree == tree) {
        return Ok(Fresh::Fail((*r).clone()));
    }
    Ok(mine
        .iter()
        .map(|r| r.date.clone())
        .max()
        .map_or(Fresh::None, |last_date| Fresh::Stale { last_date }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::treescan::tests_support::{put, scratch};

    fn sample() -> Run {
        Run {
            unit: "u-a".into(),
            tool: Tool::Test,
            tree: "0".repeat(64),
            exit: 0,
            passed: 12,
            failed: 0,
            ignored: 1,
            out_hash: "1".repeat(64),
            runner: "2".repeat(64),
            date: "2026-12-03".into(),
        }
    }

    #[test]
    fn dates_come_out_right() {
        assert_eq!(date_of_days(0), "1970-01-01");
        assert_eq!(date_of_days(20_453), "2025-12-31");
        assert_eq!(date_of_days(19_791), "2024-03-09");
        assert_eq!(date_of_days(11_016), "2000-02-29");
    }

    #[test]
    fn counts_sum_the_test_result_lines() {
        let out = "running 3 tests\ntest result: ok. 3 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.01s\ntest result: FAILED. 4 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.1s\n";
        assert_eq!(count_tests(out), (7, 2, 1));
        assert_eq!(count_tests("nothing here"), (0, 0, 0));
    }

    #[test]
    fn a_record_round_trips_and_odd_forms_are_refused() {
        let r = sample();
        assert_eq!(parse(&r.render()).unwrap(), r);
        let good = r.render();
        for bad in [
            good.replace("passed: 12", "passed: 13"),
            good.replace("tool: test", "tool: bench"),
            good.replace("unit: u-a\n", ""),
            format!("{good}date: 2026-12-03\n"),
            good.replace("2026-12-03", "2026-12-3"),
        ] {
            assert!(parse(&bad).is_err(), "{bad}");
        }
        assert!(!Run {
            exit: 1,
            ..r.clone()
        }
        .ok());
        assert!(!Run { failed: 1, ..r }.ok());
    }

    #[test]
    fn the_fingerprint_follows_the_files_and_ignores_target() {
        let d = scratch();
        put(&d, "u-a/Cargo.toml", "[package]\nname = \"u-a\"\n");
        put(&d, "u-a/src/lib.rs", "fn a() {}\n");
        put(&d, "u-a/target/junk", "x");
        let root = Root::new(&d).unwrap();
        let (one, n) = tree_fingerprint(&root, "u-a").unwrap();
        assert_eq!(n, 2);
        put(&d, "u-a/target/junk", "changed");
        assert_eq!(tree_fingerprint(&root, "u-a").unwrap().0, one);
        put(&d, "u-a/src/lib.rs", "fn a() { }\n");
        assert_ne!(tree_fingerprint(&root, "u-a").unwrap().0, one);
        assert_eq!(package_name(&root, "u-a").unwrap(), "u-a");
        assert!(package_name(&root, "u-zz").is_err());
    }

    #[test]
    fn fresh_tells_pass_fail_stale_and_none_apart() {
        let d = scratch();
        put(&d, "u-a/Cargo.toml", "[package]\nname = \"u-a\"\n");
        put(&d, "u-a/src/lib.rs", "fn a() {}\n");
        let root = Root::new(&d).unwrap();
        let code = d.join("code");
        assert_eq!(fresh(&root, "u-a", Tool::Test, &code).unwrap(), Fresh::None);
        let (tree, _) = tree_fingerprint(&root, "u-a").unwrap();
        let mut r = sample();
        r.tree = tree;
        put(&d, &format!("code/{}", r.file_name()), &r.render());
        assert!(matches!(
            fresh(&root, "u-a", Tool::Test, &code).unwrap(),
            Fresh::Pass(_)
        ));
        assert_eq!(
            fresh(&root, "u-a", Tool::Clippy, &code).unwrap(),
            Fresh::None
        );
        put(&d, "u-a/src/lib.rs", "fn b() {}\n");
        assert_eq!(
            fresh(&root, "u-a", Tool::Test, &code).unwrap(),
            Fresh::Stale {
                last_date: "2026-12-03".into()
            }
        );
    }

    #[test]
    fn a_test_run_that_ran_no_test_is_not_a_pass_but_a_clean_clippy_run_is() {
        let none = Run {
            passed: 0,
            ..sample()
        };
        assert!(!none.ok());
        let clippy = Run {
            tool: Tool::Clippy,
            passed: 0,
            ..sample()
        };
        assert!(clippy.ok());
    }

    #[test]
    fn a_unit_name_a_record_cannot_carry_is_not_valid() {
        for good in ["u-a", "tool-x1", "a"] {
            assert!(valid_unit(good), "{good}");
        }
        for bad in ["", "a_b", "A", "u/a", "..", "u a"] {
            assert!(!valid_unit(bad), "{bad}");
        }
    }

    #[test]
    fn the_fingerprint_covers_cargo_config_and_the_names_of_what_the_walk_skipped() {
        let d = scratch();
        put(&d, "u-a/Cargo.toml", "[package]\nname = \"u-a\"\n");
        put(&d, "u-a/src/lib.rs", "fn a() {}\n");
        let root = Root::new(&d).unwrap();
        let (base, _) = tree_fingerprint(&root, "u-a").unwrap();
        put(&d, "u-a/.cargo/config.toml", "[build]\nrustflags = []\n");
        let (with_cfg, _) = tree_fingerprint(&root, "u-a").unwrap();
        assert_ne!(base, with_cfg);
        put(
            &d,
            "u-a/.cargo/config.toml",
            "[build]\nrustflags = [\"-C\", \"x\"]\n",
        );
        let (edited, _) = tree_fingerprint(&root, "u-a").unwrap();
        assert_ne!(with_cfg, edited);
        put(&d, "u-a/.hidden/x", "x");
        let (hidden, _) = tree_fingerprint(&root, "u-a").unwrap();
        assert_ne!(edited, hidden);
        put(&d, "u-a/vendor-x/y", "y");
        let (vendored, _) = tree_fingerprint(&root, "u-a").unwrap();
        assert_ne!(hidden, vendored);
    }
}

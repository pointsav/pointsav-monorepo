// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! `release`: record one step of a pack from its earlier release to the next.
//!
//! Two registers are written in a folder the person names, both append-only:
//! - `changes.csv`, the kernel's own change log (one row per file that was added, replaced or
//!   deleted; the two text columns hold the file's hash, never the file);
//! - `releases.csv`, one version row per release: instrument (the pack), version (the release), the release it came from, the
//!   tree hash, how many files, how many changed, the decision reference and the date.
//!
//! The version row is written last, so a release with a version row has all its change rows.
//! The version register is opened (and checked) before the first change row is written, so a
//! register that cannot be written refuses the release with nothing recorded. If a failure still
//! leaves change rows without a version row, the same command run again finds those rows, checks
//! they are exactly the ones this release would write, and adds only the version row. Rows that
//! differ are refused and the registers are left for a person to repair.
//! Nothing here says who approved: the decision reference is the person's own, as in the other
//! tool-precedent-* registers.

use crate::pack::{release_number, Pack};
use std::io::Write as _;
use std::path::Path;
use tool_precedent_core::changes::{append_change, read_changes, ChangeRow};
use tool_precedent_core::csv;

/// The change log's file name inside the registers folder.
pub const CHANGES: &str = "changes.csv";
/// The version register's file name inside the registers folder.
pub const RELEASES: &str = "releases.csv";
const HEADER: &str = "instrument,version,parent,tree,files,changed,decision_ref,date";

/// What one `release` wrote.
#[derive(Debug, PartialEq, Eq)]
pub struct Recorded {
    pub pack: String,
    pub release: String,
    pub parent: String,
    pub changes: Vec<ChangeRow>,
}

/// 12 to 24 lower-case hex characters.
#[must_use]
pub fn is_decision(s: &str) -> bool {
    (12..=24).contains(&s.len())
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// `YYYY-MM-DD` with a month 01 to 12 and a day 01 to 31.
#[must_use]
pub fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    let num = |a: usize, z: usize| s.get(a..z).and_then(|t| t.parse::<u32>().ok());
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
        && num(5, 7).is_some_and(|m| (1..=12).contains(&m))
        && num(8, 10).is_some_and(|d| (1..=31).contains(&d))
}

/// One row for each file that differs between the two releases, in file-name order.
#[must_use]
pub fn changes(base: &Pack, new: &Pack, decision: &str, date: &str) -> Vec<ChangeRow> {
    let mut names: Vec<&str> = base
        .files
        .iter()
        .chain(&new.files)
        .map(|(n, _)| n.as_str())
        .collect();
    names.sort_unstable();
    names.dedup();
    let row = |name: &str, old: Option<String>, now: Option<String>, tag: &str| ChangeRow {
        instrument: new.name.clone(),
        version: new.release.clone(),
        baseline: base.release.clone(),
        section: name.to_string(),
        baseline_text: old.unwrap_or_default(),
        new_text: now.unwrap_or_default(),
        tag: tag.to_string(),
        decision_ref: decision.to_string(),
        date: date.to_string(),
    };
    let mut out = Vec::new();
    for n in names {
        match (base.file_hash(n), new.file_hash(n)) {
            (Some(a), Some(b)) if a != b => out.push(row(n, Some(a), Some(b), "Replaced")),
            (None, Some(b)) => out.push(row(n, None, Some(b), "Added")),
            (Some(a), None) => out.push(row(n, Some(a), None, "Deleted")),
            _ => {}
        }
    }
    out
}

fn read_releases(path: &Path) -> Result<Vec<Vec<String>>, String> {
    let text = match csv::read_text(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let at = |e: String| format!("{}: {e}", path.display());
    let rows = csv::parse_records(&text).map_err(at)?;
    csv::check_first_is_header(&rows).map_err(at)?;
    csv::check_header(path, HEADER)?;
    let body = rows.get(1..).unwrap_or_default();
    csv::check_widths(body, "8", |n| n == 8).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(body.iter().map(|(_, r)| r.clone()).collect())
}

/// Refuse anything that would break the line of releases, before a byte is written.
fn check(base: &Pack, new: &Pack, rows: &[Vec<String>]) -> Result<(), String> {
    if base.name != new.name {
        return Err(format!("the packs differ: {} and {}", base.name, new.name));
    }
    let (b, n) = (release_number(&base.release), release_number(&new.release));
    if b.zip(n).is_none_or(|(b, n)| n != b + 1) {
        return Err(format!(
            "{} is not the release after {}: a release follows its parent by one",
            new.release, base.release
        ));
    }
    let mine: Vec<&Vec<String>> = rows.iter().filter(|r| r[0] == new.name).collect();
    if mine.iter().any(|r| r[1] == new.release) {
        return Err(format!("{} {} is already recorded", new.name, new.release));
    }
    let last = mine.iter().filter_map(|r| release_number(&r[1])).max();
    if last.is_some_and(|l| Some(l) != b) {
        return Err(format!(
            "the latest recorded release of {} is r{}, not {}: the line would fork or skip",
            new.name,
            last.unwrap_or(0),
            base.release
        ));
    }
    let recorded_base = mine.iter().find(|r| r[1] == base.release);
    if recorded_base.is_some_and(|r| r[3] != base.tree()) {
        return Err(format!(
            "this {} {} is not the one recorded earlier (its tree differs)",
            base.name, base.release
        ));
    }
    Ok(())
}

/// Whether the change rows for `new` are already written in full (a resumed record).
/// Rows that exist but differ from `list` are refused.
fn is_resume(new: &Pack, list: &[ChangeRow], dir: &Path) -> Result<bool, String> {
    let seen: Vec<ChangeRow> = read_changes(&dir.join(CHANGES))?
        .into_iter()
        .filter(|c| c.instrument == new.name && c.version == new.release)
        .collect();
    if seen.is_empty() {
        Ok(false)
    } else if seen == list {
        Ok(true)
    } else {
        Err(format!(
            "{} {} already has change rows that differ from this release; repair {} by hand",
            new.name, new.release, CHANGES
        ))
    }
}

/// Record the step from `base` to `new` in `dir`.
///
/// # Errors
/// The packs are not consecutive releases of one pack, nothing changed, the decision or date is
/// malformed, the release is already recorded, or a register cannot be read or written.
pub fn record(
    base: &Pack,
    new: &Pack,
    dir: &Path,
    decision: &str,
    date: &str,
) -> Result<Recorded, String> {
    if !is_decision(decision) {
        return Err("--decision must be 12 to 24 lower-case hex characters".into());
    }
    if !is_date(date) {
        return Err("--date must be YYYY-MM-DD".into());
    }
    let rows = read_releases(&dir.join(RELEASES))?;
    check(base, new, &rows)?;
    let list = changes(base, new, decision, date);
    if list.is_empty() {
        return Err("nothing changed between the two releases".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let resume = is_resume(new, &list, dir)?;
    let mut f = csv::open_for_append(&dir.join(RELEASES), HEADER)?;
    if !resume {
        for c in &list {
            append_change(&dir.join(CHANGES), c)?;
        }
    }
    let line = [
        csv::field(&new.name),
        new.release.clone(),
        base.release.clone(),
        new.tree(),
        new.files.len().to_string(),
        list.len().to_string(),
        decision.to_string(),
        date.to_string(),
    ];
    writeln!(f, "{}", line.join(",")).map_err(|e| e.to_string())?;
    Ok(Recorded {
        pack: new.name.clone(),
        release: new.release.clone(),
        parent: base.release.clone(),
        changes: list,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::from_dir;
    use crate::testutil::{put, scratch};
    use std::fmt::Write as _;
    use std::path::PathBuf;

    const D: &str = "0123456789ab";
    const DATE: &str = "2026-12-03";

    fn make(release: &str, files: &[(&str, &str)]) -> Pack {
        let d: PathBuf = scratch();
        let pack = Pack {
            name: "wiki".into(),
            release: release.into(),
            source: "test".into(),
            files: files
                .iter()
                .map(|(n, t)| ((*n).to_string(), (*t).to_string()))
                .collect(),
        };
        for (n, t) in files {
            put(&d, n, t);
        }
        put(&d, crate::pack::RELEASE, &pack.release_text());
        from_dir(&d).unwrap()
    }

    fn r1() -> Pack {
        make(
            "r1",
            &[("a.css", "a{}\n"), ("b.css", "b{}\n"), ("c.css", "c{}\n")],
        )
    }

    #[test]
    fn two_changed_files_give_two_change_rows_and_one_version_row() {
        let dir = scratch();
        let r2 = make(
            "r2",
            &[
                ("a.css", "a{x:1}\n"),
                ("b.css", "b{}\n"),
                ("c.css", "c{y:2}\n"),
            ],
        );
        let rec = record(&r1(), &r2, &dir, D, DATE).unwrap();
        assert_eq!(rec.changes.len(), 2);
        assert!(rec
            .changes
            .iter()
            .all(|c| c.tag == "Replaced" && c.baseline == "r1"));
        let rel = std::fs::read_to_string(dir.join(RELEASES)).unwrap();
        assert_eq!(rel.lines().count(), 2);
        assert!(rel.lines().nth(1).unwrap().starts_with("wiki,r2,r1,"));
        assert_eq!(read_changes(&dir.join(CHANGES)).unwrap().len(), 2);
    }

    #[test]
    fn a_base_pack_from_an_old_release_file_without_a_sha256_still_records() {
        let d = scratch();
        let old = "pack: wiki\nrelease: r1\nsource: test\n";
        let files = [("a.css", "a{}\n"), ("b.css", "b{}\n")];
        let mut text = String::from(old);
        for (n, t) in files {
            put(&d, n, t);
            let _ = writeln!(text, "{}  {n}", tool_precedent_core::fence::hash(t));
        }
        put(&d, crate::pack::RELEASE, &text);
        let (base, seal) = crate::pack::from_dir_sealed(&d).unwrap();
        assert_eq!(seal, crate::pack::Seal::Absent);
        let r2 = make("r2", &[("a.css", "a{x:1}\n"), ("b.css", "b{}\n")]);
        let dir = scratch();
        assert_eq!(record(&base, &r2, &dir, D, DATE).unwrap().changes.len(), 1);
    }

    #[test]
    fn a_new_pack_whose_sha256_is_wrong_never_reaches_record() {
        let d = scratch();
        put(&d, "a.css", "a{}\n");
        let good = make("r1", &[("a.css", "a{}\n")]).release_text();
        let bad = good.replace(&make("r1", &[("a.css", "a{}\n")]).sha256(), &"0".repeat(64));
        put(&d, crate::pack::RELEASE, &bad);
        assert!(crate::pack::from_dir_sealed(&d)
            .unwrap_err()
            .starts_with("sha256 mismatch"));
    }

    #[test]
    fn added_and_deleted_files_are_told_apart() {
        let dir = scratch();
        let r2 = make(
            "r2",
            &[("a.css", "a{}\n"), ("b.css", "b{}\n"), ("d.css", "d{}\n")],
        );
        let rec = record(&r1(), &r2, &dir, D, DATE).unwrap();
        let tags: Vec<(&str, &str)> = rec
            .changes
            .iter()
            .map(|c| (c.section.as_str(), c.tag.as_str()))
            .collect();
        assert_eq!(tags, vec![("c.css", "Deleted"), ("d.css", "Added")]);
    }

    #[test]
    fn a_release_is_recorded_once_and_the_line_cannot_skip_or_fork() {
        let dir = scratch();
        let r2 = make(
            "r2",
            &[
                ("a.css", "a{x:1}\n"),
                ("b.css", "b{}\n"),
                ("c.css", "c{}\n"),
            ],
        );
        record(&r1(), &r2, &dir, D, DATE).unwrap();
        let e = record(&r1(), &r2, &dir, D, DATE).unwrap_err();
        assert!(e.contains("already recorded"), "{e}");
        let r3 = make(
            "r3",
            &[
                ("a.css", "a{x:2}\n"),
                ("b.css", "b{}\n"),
                ("c.css", "c{}\n"),
            ],
        );
        assert!(record(&r1(), &r3, &dir, D, DATE)
            .unwrap_err()
            .contains("by one"));
        let r2b = make(
            "r2",
            &[
                ("a.css", "a{z:9}\n"),
                ("b.css", "b{}\n"),
                ("c.css", "c{}\n"),
            ],
        );
        let other = scratch();
        record(&r1(), &r2b, &other, D, DATE).unwrap();
        assert!(record(&r2b, &r3, &dir, D, DATE)
            .unwrap_err()
            .contains("tree differs"));
    }

    #[test]
    fn bad_input_writes_nothing() {
        let dir = scratch();
        let same = make(
            "r2",
            &[("a.css", "a{}\n"), ("b.css", "b{}\n"), ("c.css", "c{}\n")],
        );
        assert!(record(&r1(), &same, &dir, D, DATE)
            .unwrap_err()
            .contains("nothing changed"));
        let r2 = make("r2", &[("a.css", "a{x:1}\n")]);
        assert!(record(&r1(), &r2, &dir, "xyz", DATE).is_err());
        assert!(record(&r1(), &r2, &dir, D, "2026-13-01").is_err());
        assert!(!dir.join(CHANGES).exists() && !dir.join(RELEASES).exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_version_register_that_cannot_be_written_refuses_before_any_change_row() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch();
        let reg = dir.join(RELEASES);
        std::fs::write(&reg, format!("{HEADER}\n")).unwrap();
        std::fs::set_permissions(&reg, std::fs::Permissions::from_mode(0o444)).unwrap();
        let r2 = make("r2", &[("a.css", "a{x:1}\n"), ("b.css", "b{x:1}\n")]);
        let base = make("r1", &[("a.css", "a{}\n"), ("b.css", "b{}\n")]);
        let e = record(&base, &r2, &dir, D, DATE).unwrap_err();
        assert!(!e.is_empty());
        assert!(read_changes(&dir.join(CHANGES)).unwrap().is_empty());
        std::fs::set_permissions(&reg, std::fs::Permissions::from_mode(0o644)).unwrap();
        record(&base, &r2, &dir, D, DATE).unwrap();
        assert_eq!(read_changes(&dir.join(CHANGES)).unwrap().len(), 2);
    }

    #[test]
    fn change_rows_left_without_a_version_row_are_completed_not_duplicated() {
        let dir = scratch();
        let base = make("r1", &[("a.css", "a{}\n"), ("b.css", "b{}\n")]);
        let r2 = make("r2", &[("a.css", "a{x:1}\n"), ("b.css", "b{x:1}\n")]);
        let list = changes(&base, &r2, D, DATE);
        for c in &list {
            append_change(&dir.join(CHANGES), c).unwrap();
        }
        assert!(!dir.join(RELEASES).exists());
        record(&base, &r2, &dir, D, DATE).unwrap();
        assert_eq!(read_changes(&dir.join(CHANGES)).unwrap().len(), 2);
        let rel = std::fs::read_to_string(dir.join(RELEASES)).unwrap();
        assert_eq!(rel.lines().count(), 2);
    }

    #[test]
    fn change_rows_that_differ_from_this_release_are_refused_and_nothing_is_added() {
        let dir = scratch();
        let base = make("r1", &[("a.css", "a{}\n"), ("b.css", "b{}\n")]);
        let r2 = make("r2", &[("a.css", "a{x:1}\n"), ("b.css", "b{x:1}\n")]);
        let other = make("r2", &[("a.css", "a{z:9}\n"), ("b.css", "b{}\n")]);
        for c in &changes(&base, &other, D, DATE) {
            append_change(&dir.join(CHANGES), c).unwrap();
        }
        let e = record(&base, &r2, &dir, D, DATE).unwrap_err();
        assert!(e.contains("differ"), "{e}");
        assert!(!dir.join(RELEASES).exists());
        assert_eq!(read_changes(&dir.join(CHANGES)).unwrap().len(), 1);
    }

    #[test]
    fn the_checks_on_text_are_exact() {
        assert!(is_decision("0123456789ab") && !is_decision("0123456789A") && !is_decision("abc"));
        assert!(is_date("2026-12-03") && !is_date("2026-1-03") && !is_date("2026-00-10"));
    }
}

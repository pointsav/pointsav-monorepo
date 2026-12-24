// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! `rows propose`, `rows commit`, `rows check`.
//!
//! `propose` writes nothing to the tree. It saves the rows it would write in a proposal file
//! under `scratch/` and shows them. `commit` is the only command that writes rows. It does not
//! trust the proposal file: it recomputes the rows from the base and the current tree and refuses
//! unless they equal the file's rows exactly (so an edited, stale or foreign file is refused). It
//! creates new files only and never overwrites one. A person approves the `commit` command in the
//! session; the tool cannot tell a person from a model, and says so in its output.

use crate::copies::Opts;
use crate::review::review;
use crate::rows::{from_review, load, parse, Meta, Row};
use crate::treescan::TreeScan;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use tool_precedent_core::fence::hash;
use tool_precedent_core::tree::Root;

/// What every rows command works from.
pub struct Ctx<'a> {
    pub root: &'a Root,
    pub base: &'a TreeScan,
    pub now: &'a TreeScan,
    pub opts: Opts,
    pub near: f64,
}

/// First line of a proposal file; each row follows as its own file text, closed by a `---` line.
const PROPOSAL_HEADER: &str = "tool-precedent-code proposal";
const ROW_END: &str = "---";

/// The rows still to be recorded: the review's rows that no existing row covers.
fn wanted(c: &Ctx<'_>, m: &Meta) -> Result<Vec<Row>, String> {
    let existing = load(c.root)?.rows;
    let rows = from_review(&review(c.base, c.now, c.opts, c.near), m)?;
    Ok(rows
        .into_iter()
        .filter(|r| !existing.iter().any(|e| e.covers(r)))
        .collect())
}

/// Create a file that must not exist, inside `root`.
/// Remove rows this run just created, after a later row failed. Returns how many are left.
fn remove_made(root: &Root, made: &[String]) -> usize {
    made.iter()
        .filter(|rel| {
            root.resolve(rel)
                .map_or(true, |p| fs::remove_file(p).is_err())
        })
        .count()
}

/// The folders above `rel`, inside `root`, must be plain folders: a link anywhere on the path could
/// send a row into another unit. Checked before the folder is made (links already there) and again
/// after (the folder that now exists must be exactly the folder the path names).
fn refuse_links(root: &Root, rel: &str) -> Result<(), String> {
    let mut cur = root.base().to_path_buf();
    let parent = Path::new(rel).parent().unwrap_or_else(|| Path::new(""));
    for part in parent.components() {
        cur.push(part);
        if let Ok(m) = fs::symlink_metadata(&cur) {
            if m.file_type().is_symlink() {
                return Err(format!("{rel}: a folder on its path is a link; refused"));
            }
        }
    }
    Ok(())
}

fn recheck_parent(root: &Root, rel: &str, dir: &Path) -> Result<(), String> {
    let named = root
        .base()
        .join(Path::new(rel).parent().unwrap_or_else(|| Path::new("")));
    let found = fs::canonicalize(dir).map_err(|e| format!("{rel}: {e}"))?;
    if found == named {
        Ok(())
    } else {
        Err(format!(
            "{rel}: the folder made is not the folder the path names; refused"
        ))
    }
}

pub(crate) fn create_new(root: &Root, rel: &str, text: &str) -> Result<(), String> {
    let p = root.resolve(rel).map_err(|e| e.to_string())?;
    refuse_links(root, rel)?;
    if let Some(dir) = p.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("{rel}: {e}"))?;
        recheck_parent(root, rel, dir)?;
    }
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&p)
        .map_err(|e| format!("{rel}: {e}"))?;
    f.write_all(text.as_bytes())
        .map_err(|e| format!("{rel}: {e}"))
}

fn proposal_text(rows: &[Row]) -> String {
    let mut s = format!("{PROPOSAL_HEADER}\n");
    for r in rows {
        let _ = writeln!(s, "{}{ROW_END}", r.render());
    }
    s
}

/// Save a proposal and describe it. Writes nothing into the tree.
///
/// # Errors
/// A row cannot be made (for example a missing `--rule`), or the proposal file cannot be created.
pub fn propose(c: &Ctx<'_>, m: &Meta, scratch_root: &Path) -> Result<String, String> {
    let rows = wanted(c, m)?;
    if rows.is_empty() {
        return Ok("nothing to record: every decision is already covered by a row\n".into());
    }
    let text = proposal_text(&rows);
    let rel = format!("scratch/{}-precedent-code/{}.prop", m.date, hash(&text));
    let sroot = Root::new(scratch_root).map_err(|e| e.to_string())?;
    create_new(&sroot, &rel, &text)?;
    let mut out = format!(
        "proposed {} row(s); nothing written to the tree:\n",
        rows.len()
    );
    for r in &rows {
        let _ = writeln!(out, "  {}/{}  (n {})", r.folder(), r.file_name(), r.n);
        for line in r.render().lines() {
            let _ = writeln!(out, "      {line}");
        }
    }
    let _ = write!(out,
        "proposal file: {}/{rel}\nto write exactly these rows, a person approves: tool-precedent-code rows commit <that file> --base <base> --root <root>\nthe rows record what the code shows; the tool cannot tell who approved\n",
        scratch_root.display()
    );
    Ok(out)
}

fn read_proposal(path: &Path) -> Result<(Vec<Row>, Meta), String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    if hash(&text) != stem {
        return Err(
            "the proposal file was edited or renamed (its name is the hash of its content)".into(),
        );
    }
    let mut lines = text.lines();
    if lines.next() != Some(PROPOSAL_HEADER) {
        return Err("not a proposal file".into());
    }
    let body: Vec<&str> = lines.collect();
    let mut rows = vec![];
    for chunk in body.split(|l| *l == ROW_END) {
        if chunk.is_empty() {
            continue;
        }
        let unit = chunk
            .iter()
            .find_map(|l| l.strip_prefix("unit: "))
            .ok_or("a proposal row has no unit")?;
        rows.push(parse(unit, &format!("{}\n", chunk.join("\n")))?);
    }
    let first = rows.first().ok_or("the proposal holds no rows")?;
    let rule = rows.iter().find(|r| r.rule != 0).map(|r| r.rule);
    let m = Meta {
        decision: first.decision.clone(),
        initials: first.initials.clone(),
        date: first.date.clone(),
        rule,
    };
    Ok((rows, m))
}

/// Write the rows of a proposal, if and only if they are exactly what the trees now show.
///
/// # Errors
/// The file was edited, the trees changed, a row already exists, or a write failed.
pub fn commit(c: &Ctx<'_>, proposal: &Path) -> Result<String, String> {
    let (rows, m) = read_proposal(proposal)?;
    let now = wanted(c, &m)?;
    if now != rows {
        let have: BTreeSet<String> = rows.iter().map(Row::file_name).collect();
        let want: BTreeSet<String> = now.iter().map(Row::file_name).collect();
        return Err(format!(
            "refused: the trees no longer give this proposal ({} row(s) in the file only, {} row(s) now wanted only); propose again",
            have.difference(&want).count(),
            want.difference(&have).count()
        ));
    }
    for r in &rows {
        let rel = format!("{}/{}", r.folder(), r.file_name());
        if c.root.resolve(&rel).map_err(|e| e.to_string())?.exists() {
            return Err(format!(
                "refused: {rel} already exists; nothing was written"
            ));
        }
    }
    let mut made: Vec<String> = Vec::new();
    for r in &rows {
        let rel = format!("{}/{}", r.folder(), r.file_name());
        if let Err(e) = create_new(c.root, &rel, &r.render()) {
            let left = remove_made(c.root, &made);
            return Err(if left == 0 {
                format!(
                    "{e}; the {} row(s) already written were removed: nothing was written",
                    made.len()
                )
            } else {
                format!("{e}; {left} of the {} row(s) already written could not be removed: check the unit folders", made.len())
            });
        }
        made.push(rel);
    }
    let mut out = format!("wrote {} row(s):\n", rows.len());
    for r in &rows {
        let _ = writeln!(out, "  {}/{}", r.folder(), r.file_name());
        for line in r.render().lines() {
            let _ = writeln!(out, "      {line}");
        }
    }
    out.push_str(
        "the proposal file stays in scratch/ (flagged at 30 days)\nthese are records of what the code shows, not signatures\n",
    );
    Ok(out)
}

/// Check the rows under the root. With a base, also count decisions no row covers.
///
/// # Errors
/// The rows could not be read.
pub fn check(c: &Ctx<'_>, with_base: bool, names: bool) -> Result<(String, bool), String> {
    let l = load(c.root)?;
    let present: BTreeSet<(&str, &str)> = c
        .now
        .files
        .iter()
        .flat_map(|f| {
            f.scan
                .items
                .iter()
                .map(|i| (f.unit.as_str(), i.fp.as_str()))
        })
        .collect();
    let orphans = l
        .rows
        .iter()
        .filter(|r| !present.contains(&(r.unit.as_str(), r.item_fp.as_str())))
        .count();
    let superseded = l
        .rows
        .iter()
        .filter(|r| l.rows.iter().any(|o| o.n > r.n && o.covers(r)))
        .count();
    let mut out = format!(
        "rows: {} valid, {} malformed or misnamed, {} orphan (item not in its unit now), {} superseded by a higher count\n",
        l.rows.len(),
        l.bad.len(),
        orphans,
        superseded
    );
    let mut ok = l.bad.is_empty();
    if names {
        for b in &l.bad {
            let _ = writeln!(out, "  malformed: {b}");
        }
    }
    if with_base {
        let m = Meta {
            decision: "check".into(),
            initials: "XX".into(),
            date: "2000-01-01".into(),
            rule: Some(1),
        };
        let open = wanted(c, &m)?;
        let _ = writeln!(out, "decisions with no covering row: {}", open.len());
        ok &= open.is_empty();
        if names {
            for r in &open {
                let _ = writeln!(out, "  uncovered: {}/{}", r.folder(), r.kind.word());
            }
        }
    }
    Ok((out, ok))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::treescan::{
        scan_tree,
        tests_support::{put, scratch},
    };
    use std::path::PathBuf;

    fn func(name: &str) -> String {
        let mut s = format!("pub fn {name}(x: u32) -> u32 {{\n    let mut t = x;\n");
        for k in 0..14 {
            let _ = writeln!(s, "    t = t.wrapping_mul(31).wrapping_add({k});");
        }
        s.push_str("    t\n}\n");
        s
    }

    fn meta(rule: Option<u8>) -> Meta {
        Meta {
            decision: "00000000d0412".into(),
            initials: "JW".into(),
            date: "2026-12-01".into(),
            rule,
        }
    }

    struct Setup {
        base: PathBuf,
        root: PathBuf,
        scratch: PathBuf,
    }

    fn setup() -> Setup {
        let (base, root, sc) = (scratch(), scratch(), scratch());
        put(&base, "u-a/src/lib.rs", &func("run"));
        put(&root, "u-a/src/lib.rs", &func("run"));
        put(&root, "u-b/src/lib.rs", &func("run"));
        Setup {
            base,
            root,
            scratch: sc,
        }
    }

    fn with_ctx<T>(s: &Setup, f: impl FnOnce(&Ctx<'_>) -> T) -> T {
        let (b, n) = (
            scan_tree(&Root::new(&s.base).unwrap()).unwrap(),
            scan_tree(&Root::new(&s.root).unwrap()).unwrap(),
        );
        let root = Root::new(&s.root).unwrap();
        f(&Ctx {
            root: &root,
            base: &b,
            now: &n,
            opts: Opts::default(),
            near: 0.8,
        })
    }

    fn proposal_path(out: &str) -> PathBuf {
        let line = out
            .lines()
            .find(|l| l.starts_with("proposal file: "))
            .unwrap();
        PathBuf::from(line.trim_start_matches("proposal file: "))
    }

    #[test]
    fn propose_writes_nothing_to_the_tree_commit_writes_exactly_the_rows_once() {
        let s = setup();
        let out = with_ctx(&s, |c| propose(c, &meta(None), &s.scratch)).unwrap();
        assert!(out.contains("proposed 1 row(s); nothing written to the tree"));
        assert!(!s.root.join("u-b/precedent").exists());
        let p = proposal_path(&out);
        assert!(p.exists());
        let done = with_ctx(&s, |c| commit(c, &p)).unwrap();
        assert!(done.contains("wrote 1 row(s)"));
        let dir = s.root.join("u-b/precedent/code");
        let files: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        assert_eq!(files.len(), 1);
        let text = std::fs::read_to_string(files[0].as_ref().unwrap().path()).unwrap();
        assert!(text.starts_with("id: ") && !text.contains("run"));
        // Recorded now: a second proposal has nothing to record and the old one is refused.
        let again = with_ctx(&s, |c| propose(c, &meta(None), &s.scratch)).unwrap();
        assert!(again.contains("nothing to record"));
        assert!(with_ctx(&s, |c| commit(c, &p))
            .unwrap_err()
            .contains("refused"));
        let (report, ok) = with_ctx(&s, |c| check(c, true, false)).unwrap();
        assert!(ok, "{report}");
        assert!(report.contains("1 valid") && report.contains("with no covering row: 0"));
    }

    #[test]
    fn an_edited_or_renamed_proposal_and_a_changed_tree_are_refused() {
        let s = setup();
        let out = with_ctx(&s, |c| propose(c, &meta(None), &s.scratch)).unwrap();
        let p = proposal_path(&out);
        let text = std::fs::read_to_string(&p).unwrap();
        let edited = p.with_file_name("0000000000000000.prop");
        std::fs::write(&edited, &text).unwrap();
        assert!(with_ctx(&s, |c| commit(c, &edited))
            .unwrap_err()
            .contains("edited or renamed"));
        // A row the trees do not show cannot be added. (Initials and decision id are whatever the
        // person supplied: the tool cannot check them, so changing them is not a refusal case.)
        let first = text
            .split_inclusive("---\n")
            .next()
            .and_then(|c| c.split_once('\n'))
            .unwrap()
            .1
            .trim_end_matches("---\n");
        let mut other = parse("u-b", first).unwrap();
        other.item_fp = "fedcba9876543210".into();
        let forged = format!("{text}{}---\n", other.render());
        let fp = p.with_file_name(format!("{}.prop", hash(&forged)));
        std::fs::write(&fp, forged).unwrap();
        assert!(with_ctx(&s, |c| commit(c, &fp))
            .unwrap_err()
            .contains("no longer give"));
        put(&s.root, "u-c/src/lib.rs", &func("run"));
        assert!(with_ctx(&s, |c| commit(c, &p))
            .unwrap_err()
            .contains("no longer give"));
        assert!(!s.root.join("u-b/precedent").exists());
    }

    #[test]
    fn an_unsafe_block_needs_a_rule_and_a_higher_count_needs_a_new_row() {
        let s = setup();
        put(
            &s.root,
            "u-a/src/more.rs",
            "pub fn g() { unsafe { x() } }\n",
        );
        assert!(with_ctx(&s, |c| propose(c, &meta(None), &s.scratch))
            .unwrap_err()
            .contains("--rule"));
        let out = with_ctx(&s, |c| propose(c, &meta(Some(2)), &s.scratch)).unwrap();
        assert!(out.contains("proposed 2 row(s)"));
        let p = proposal_path(&out);
        with_ctx(&s, |c| commit(c, &p)).unwrap();
        // A second copy of the same body inside u-b raises its count to 2: a new decision.
        put(&s.root, "u-b/src/again.rs", &func("run"));
        let next = with_ctx(&s, |c| propose(c, &meta(Some(2)), &s.scratch)).unwrap();
        assert!(
            next.contains("proposed 1 row(s)") && next.contains("(n 2)"),
            "{next}"
        );
    }

    #[test]
    fn check_finds_malformed_files_and_orphans_and_never_deletes() {
        let s = setup();
        let out = with_ctx(&s, |c| propose(c, &meta(None), &s.scratch)).unwrap();
        with_ctx(&s, |c| commit(c, &proposal_path(&out))).unwrap();
        put(&s.root, "u-b/precedent/code/0000000000000000.row", "junk\n");
        let (r, ok) = with_ctx(&s, |c| check(c, false, true)).unwrap();
        assert!(
            !ok && r.contains("1 malformed") && r.contains("0000000000000000.row"),
            "{r}"
        );
        std::fs::write(s.root.join("u-b/src/lib.rs"), "pub fn other() {}\n").unwrap();
        let (r, _) = with_ctx(&s, |c| check(c, false, false)).unwrap();
        assert!(r.contains("1 orphan"), "{r}");
        assert!(s
            .root
            .join("u-b/precedent/code/0000000000000000.row")
            .exists());
    }

    #[test]
    fn an_unsafe_fn_needs_a_rule_like_a_block() {
        let s = setup();
        put(
            &s.root,
            "u-a/src/more.rs",
            "pub unsafe fn g(p: *const u8) -> u8 { *p }\n",
        );
        assert!(with_ctx(&s, |c| propose(c, &meta(None), &s.scratch))
            .unwrap_err()
            .contains("unsafe item"));
        let out = with_ctx(&s, |c| propose(c, &meta(Some(2)), &s.scratch)).unwrap();
        assert!(out.contains("proposed 2 row(s)"), "{out}");
        let p = proposal_path(&out);
        with_ctx(&s, |c| commit(c, &p)).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_row_removes_the_rows_already_written_in_this_commit() {
        use std::os::unix::fs::PermissionsExt;
        let s = setup();
        put(
            &s.root,
            "u-a/src/more.rs",
            "pub unsafe fn g(p: *const u8) -> u8 { *p }\n",
        );
        let out = with_ctx(&s, |c| propose(c, &meta(Some(2)), &s.scratch)).unwrap();
        let p = proposal_path(&out);
        let locked = s.root.join("u-b");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
        let e = with_ctx(&s, |c| commit(c, &p)).unwrap_err();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(e.contains("nothing was written"), "{e}");
        let left = |u: &str| {
            fs::read_dir(s.root.join(u).join("precedent/code")).map_or(0, Iterator::count)
        };
        assert_eq!((left("u-a"), left("u-b")), (0, 0));
        // with the folder open again the same proposal commits
        with_ctx(&s, |c| commit(c, &p)).unwrap();
        assert_eq!((left("u-a"), left("u-b")), (1, 1));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_on_the_row_path_is_refused_and_nothing_lands_in_the_other_unit() {
        let s = setup();
        let out = with_ctx(&s, |c| propose(c, &meta(None), &s.scratch)).unwrap();
        let p = proposal_path(&out);
        // the one row belongs to u-b; u-b's precedent folder is a link into u-a
        fs::create_dir_all(s.root.join("u-a/precedent")).unwrap();
        std::os::unix::fs::symlink(s.root.join("u-a/precedent"), s.root.join("u-b/precedent"))
            .unwrap();
        let e = with_ctx(&s, |c| commit(c, &p)).unwrap_err();
        assert!(e.contains("is a link"), "{e}");
        assert!(
            !s.root.join("u-a/precedent/code").exists(),
            "nothing was made in the other unit"
        );
    }

    #[test]
    fn propose_and_commit_print_every_full_row() {
        let s = setup();
        let out = with_ctx(&s, |c| propose(c, &meta(None), &s.scratch)).unwrap();
        for key in [
            "kind: copy",
            "unit: u-b",
            "from_unit: u-a",
            "approved_by: JW",
            "date: 2026-12-01",
        ] {
            assert!(out.contains(key), "propose output lacks `{key}`:\n{out}");
        }
        let p = proposal_path(&out);
        let done = with_ctx(&s, |c| commit(c, &p)).unwrap();
        for key in [
            "kind: copy",
            "unit: u-b",
            "from_unit: u-a",
            "decision_ref: 00000000d0412",
        ] {
            assert!(done.contains(key), "commit output lacks `{key}`:\n{done}");
        }
    }

    fn near_pair_setup(exact: bool) -> Setup {
        let (base, root, sc) = (scratch(), scratch(), scratch());
        put(
            &base,
            "u-c/src/lib.rs",
            "pub fn other() -> u8 {\n    1\n}\n",
        );
        put(
            &root,
            "u-c/src/lib.rs",
            "pub fn other() -> u8 {\n    1\n}\n",
        );
        let edited = if exact {
            func("run")
        } else {
            func("run").replace("wrapping_add(3)", "wrapping_add(300)")
        };
        put(&root, "u-a/src/lib.rs", &func("run"));
        put(&root, "u-b/src/lib.rs", &edited);
        Setup {
            base,
            root,
            scratch: sc,
        }
    }

    #[test]
    fn a_pair_of_new_copies_proposes_one_row_commits_it_and_check_finds_it_covered() {
        for exact in [false, true] {
            let s = near_pair_setup(exact);
            let out = with_ctx(&s, |c| propose(c, &meta(None), &s.scratch)).unwrap();
            assert!(out.contains("proposed 1 row(s)"), "exact {exact}: {out}");
            let (open, ok) = with_ctx(&s, |c| check(c, true, true)).unwrap();
            assert!(
                !ok && open.contains("decisions with no covering row: 1"),
                "{open}"
            );
            with_ctx(&s, |c| commit(c, &proposal_path(&out))).unwrap();
            let (report, ok) = with_ctx(&s, |c| check(c, true, false)).unwrap();
            assert!(
                ok && report.contains("1 valid") && report.contains("with no covering row: 0"),
                "exact {exact}: {report}"
            );
            // the row is in the later unit, names the earlier one, and the format is unchanged
            let text = std::fs::read_dir(s.root.join("u-b/precedent/code"))
                .unwrap()
                .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap())
                .next()
                .unwrap();
            assert!(
                text.contains("kind: copy\n") && text.contains("from_unit: u-a\n"),
                "{text}"
            );
            assert!(text.contains("twin: "));
            assert!(!s.root.join("u-a/precedent").exists());
        }
    }

    #[test]
    fn a_row_written_for_the_earlier_function_by_the_old_rule_stays_valid() {
        // The old rule gave both members a decision. The row of the later member is the one the
        // new rule still wants; the earlier member's row is an extra row that stays valid.
        let s = near_pair_setup(false);
        let b = with_ctx(&s, |c| review(c.base, c.now, c.opts, c.near));
        let later = b.decisions.first().unwrap().clone();
        let mut earlier = later.clone();
        earlier.to = later.from.clone().unwrap();
        earlier.from = Some(later.to.clone());
        earlier.fp = later.from_fp.clone();
        earlier.from_fp = later.fp.clone();
        let both = crate::review::Review {
            decisions: vec![earlier, later],
            ..crate::review::Review::default()
        };
        let rows = from_review(&both, &meta(None)).unwrap();
        assert_eq!(rows.len(), 2);
        for r in &rows {
            let rel = format!("{}/{}", r.folder(), r.file_name());
            create_new(&Root::new(&s.root).unwrap(), &rel, &r.render()).unwrap();
        }
        let (report, ok) = with_ctx(&s, |c| check(c, true, false)).unwrap();
        assert!(
            ok && report.contains("2 valid")
                && report.contains("0 malformed")
                && report.contains("with no covering row: 0"),
            "{report}"
        );
    }
}

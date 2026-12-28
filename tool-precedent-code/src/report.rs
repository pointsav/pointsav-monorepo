// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! The two reports. Counts only by default; unit names behind `--units`; function names and paths
//! behind `--names`.

use crate::copies::{groups, Group, Opts};
use crate::items::{Kind, UnsafeKind};
use crate::near::{near_report, NearStats, MAX_COMMON, MIN_SHINGLES};
use crate::review::{settings, DKind, Review};
use crate::treescan::{Skips, TreeScan};
use std::collections::BTreeMap;
use std::fmt::Write;

#[derive(Debug, Default, Clone, Copy)]
struct Tally {
    files: usize,
    fns: usize,
    blocks: usize,
    /// `unsafe` items other than blocks, in `UnsafeKind` order after `Block`.
    other: [usize; 5],
    unwraps: usize,
    panics: usize,
    over60: usize,
    recursive: usize,
}

fn tally(t: &TreeScan) -> BTreeMap<String, Tally> {
    let mut m: BTreeMap<String, Tally> = BTreeMap::new();
    for f in &t.files {
        let e = m.entry(f.unit.clone()).or_default();
        e.files += 1;
        for i in f.scan.items.iter().filter(|i| !i.test) {
            match i.kind {
                Kind::Unsafe(UnsafeKind::Block) => {
                    e.blocks += 1;
                    continue;
                }
                Kind::Unsafe(k) => {
                    if let Some(c) = e.other.get_mut((k as usize).saturating_sub(1)) {
                        *c += 1;
                    }
                    continue;
                }
                Kind::Fn => {}
            }
            e.fns += 1;
            e.unwraps += i.unwraps;
            e.panics += i.panics;
            e.over60 += usize::from(i.lines() > 60);
            e.recursive += usize::from(i.recursive);
        }
    }
    m
}

fn row(label: &str, t: &Tally) -> String {
    format!(
        "{label}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
        t.files,
        t.fns,
        t.blocks,
        t.unwraps,
        t.panics,
        t.over60,
        t.recursive,
        t.other[0],
        t.other[1],
        t.other[2],
        t.other[3],
        t.other[4]
    )
}

/// `unparsed` (braces never closed) and `unread` (left at a work cap, see `items::Limits`) are
/// counts over every file. The `unread` line appears only when something was left, so the report
/// of an ordinary tree is unchanged.
fn skip_lines(s: &Skips, (unparsed, unread): (usize, usize)) -> String {
    let mut out = format!(
        "skipped: {} folders or links by the walk, {} files in a nested clone, {} generated, {} outside any unit, {} unreadable\nunparsed (braces never closed): {unparsed}\n",
        s.walk, s.nested_clone, s.generated, s.no_unit, s.unreadable
    );
    if unread > 0 {
        let _ = writeln!(
            out,
            "unread at the work cap (hostile or huge file; counted, not read): {unread}"
        );
    }
    if s.test_mod_unresolved > 0 {
        let _ = writeln!(
            out,
            "out-of-line test modules whose file was not found: {}",
            s.test_mod_unresolved
        );
    }
    out
}

/// Counts over every file: braces never closed, and places left unread at a work cap.
fn scan_gaps(t: &TreeScan) -> (usize, usize) {
    (
        t.files.iter().map(|f| f.scan.unparsed).sum(),
        t.files.iter().map(|f| f.scan.skipped).sum(),
    )
}

/// The `items` report. Test code is left out of every count below.
#[must_use]
pub fn items_report(t: &TreeScan, units: bool) -> String {
    let m = tally(t);
    let mut total = Tally::default();
    for v in m.values() {
        total.files += v.files;
        total.fns += v.fns;
        total.blocks += v.blocks;
        for (a, b) in total.other.iter_mut().zip(v.other) {
            *a += b;
        }
        total.unwraps += v.unwraps;
        total.panics += v.panics;
        total.over60 += v.over60;
        total.recursive += v.recursive;
    }
    let mut out = String::from(
        "scope\tfiles\tfns\tunsafe_blocks\tunwrap_expect\tpanic_macros\tfns_over_60\trecursive\tunsafe_fns\tunsafe_impls\tunsafe_traits\textern_blocks\tunsafe_attrs\n",
    );
    if units {
        for (k, v) in &m {
            out.push_str(&row(k, v));
        }
    }
    out.push_str(&row(&format!("TOTAL ({} units)", m.len()), &total));
    let gaps = scan_gaps(t);
    out.push_str(&skip_lines(&t.skips, gaps));
    let unclassified: usize = t.files.iter().map(|f| f.scan.unsafe_unclassified).sum();
    let _ = writeln!(
        out,
        "unsafe not classified (counted, not read as an item): {unclassified}"
    );
    out
}

fn summary(gs: &[Group]) -> String {
    let members: usize = gs.iter().map(|g| g.members.len()).sum();
    let two = gs.iter().filter(|g| g.units().len() == 2).count();
    let mut pairs: BTreeMap<(String, String), usize> = BTreeMap::new();
    for g in gs {
        let u: Vec<String> = g.units().into_iter().map(str::to_string).collect();
        for (a, x) in u.iter().enumerate() {
            for y in u.iter().skip(a + 1) {
                *pairs.entry((x.clone(), y.clone())).or_default() += 1;
            }
        }
    }
    format!(
        "exact copy groups across units: {}\nfunctions in those groups: {members}\ngroups in exactly 2 units: {two}; in 3 or more: {}\nunit pairs sharing a copy: {}\n",
        gs.len(),
        gs.len() - two,
        pairs.len()
    )
}

fn names(gs: &[Group]) -> String {
    let mut out = String::new();
    for (n, g) in gs.iter().enumerate() {
        let _ = writeln!(
            out,
            "group {} ({} lines, {} functions)",
            n + 1,
            g.lines,
            g.members.len()
        );
        for m in &g.members {
            let _ = writeln!(out, "  {}:{}  {}", m.path, m.line, m.name);
        }
    }
    out
}

/// The `copies` report.
#[must_use]
pub fn copies_report(t: &TreeScan, o: Opts, list: bool, near: Option<f64>) -> String {
    let gs = groups(t, o);
    let mut out = summary(&gs);
    let ns = near.map(|th| {
        let (g, st) = near_report(t, o, th);
        (th, g, st)
    });
    if let Some((th, ng, _)) = &ns {
        let members: usize = ng.iter().map(|g| g.members.len()).sum();
        let _ = writeln!(
            out,
            "near copy groups across units (similarity at least {th}, not identical): {}\nfunctions in those groups: {members}",
            ng.len()
        );
    }
    let gaps = scan_gaps(t);
    let _ = writeln!(
        out,
        "rule: functions of at least {} lines; tests {}; identical bodies, different units",
        o.min_lines,
        if o.include_tests {
            "included"
        } else {
            "left out"
        }
    );
    out.push_str(&skip_lines(&t.skips, gaps));
    out.push_str(&copies_set_aside(t, o, near, ns.as_ref().map(|x| x.2)));
    if list {
        out.push_str(&names(&gs));
        if let Some((_, ng, _)) = &ns {
            out.push_str("near groups\n");
            out.push_str(&names(ng));
        }
    }
    out
}

/// The plain "set aside" block: counts only.
fn set_aside_block(small_label: &str, small: usize, near: Option<NearStats>) -> String {
    let mut out = format!("set aside (counted, not reported above):\n  {small_label}: {small}\n");
    match near {
        Some(n) => {
            let _ = writeln!(
                out,
                "  runs dropped as common (found in more than {MAX_COMMON} functions): {}\n  near pairs hidden by that: {}\n  near groups hidden or cut short by that: {}\n  functions with fewer than {MIN_SHINGLES} runs, too small to compare: {}",
                n.common_runs, n.hidden_pairs, n.hidden_groups, n.too_few_runs
            );
            if n.hidden_pairs > 0 {
                out.push_str(
                    "  the near-copy counts and decisions above leave out those hidden pairs: they are a floor, not the whole\n",
                );
            }
        }
        None => out.push_str("  near copies were not asked for (--near T): nothing compared\n"),
    }
    out
}

fn copies_set_aside(t: &TreeScan, o: Opts, near: Option<f64>, st: Option<NearStats>) -> String {
    let small = t
        .files
        .iter()
        .flat_map(|f| &f.scan.items)
        .filter(|i| i.kind == Kind::Fn && i.lines() < o.min_lines && (!i.test || o.include_tests))
        .count();
    let near_text = near.map_or_else(|| "off".to_string(), |n| n.to_string());
    let mut out = format!(
        "settings: line floor {} lines; near copies {near_text}; tests {}; a run found in more than {MAX_COMMON} functions is set aside as common; a function needs {MIN_SHINGLES} runs to be compared\n",
        o.min_lines,
        if o.include_tests { "included" } else { "left out" }
    );
    out.push_str(&set_aside_block(
        &format!("functions under {} lines (not compared)", o.min_lines),
        small,
        st,
    ));
    out
}

fn place(p: &(String, String, usize)) -> String {
    format!("{}:{}", p.1, p.2)
}

/// The lines of the `review` report for every kind of `unsafe` item but blocks, then the one for
/// a changed count of unclassified `unsafe` (only when there is one).
fn other_unsafe_lines(r: &Review) -> String {
    let mut out = String::new();
    for k in UnsafeKind::ALL.iter().skip(1) {
        let _ = writeln!(
            out,
            "  {} added: {}\n  {} removed: {}",
            k.label(),
            r.of(DKind::UnsafeAdded(*k)).len(),
            k.label(),
            r.removed.get(k).copied().unwrap_or(0)
        );
    }
    if r.unclassified_changed > 0 {
        let _ = writeln!(
            out,
            "  units where the count of unsafe not classified changed: {}",
            r.unclassified_changed
        );
    }
    out
}

/// The `review` report: counts by kind, and with `names` each decision on its own line.
#[must_use]
pub fn review_report(r: &Review, names: bool) -> String {
    let n = |k: DKind| r.of(k).len();
    let mut out = format!(
        "decisions for a person: {}\n  moved functions: {}\n  copied into another unit: {}\n  duplicated inside one unit: {}\n  new near copies of another unit's function: {}\n  unsafe blocks added: {}\n  unsafe blocks removed: {}\n",
        r.decisions(),
        n(DKind::Moved),
        n(DKind::Copied),
        n(DKind::Duplicated),
        n(DKind::Near),
        n(DKind::UnsafeAdded(UnsafeKind::Block)),
        r.removed.get(&UnsafeKind::Block).copied().unwrap_or(0),
    );
    out.push_str(&other_unsafe_lines(r));
    let _ = writeln!(
        out,
        "ordinary changed functions (no decision): {}",
        r.ordinary
    );
    out.push_str(&settings(r));
    out.push('\n');
    out.push_str(&set_aside_block(
        &format!(
            "new or changed functions under {} lines (counted here only, never a decision)",
            r.min_lines
        ),
        r.small,
        Some(r.near_stats),
    ));
    if names {
        for d in &r.decisions {
            let label = match d.kind {
                DKind::Moved => "moved",
                DKind::Copied => "copied",
                DKind::Duplicated => "duplicated",
                DKind::Near => "near",
                DKind::UnsafeAdded(k) => k.tag(),
            };
            let from = d
                .from
                .as_ref()
                .map_or(String::new(), |p| format!("{} -> ", place(p)));
            let _ = writeln!(out, "{label}  {}  {from}{}", d.name, place(&d.to));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::treescan::{
        scan_tree,
        tests_support::{put, scratch},
    };
    use tool_precedent_core::tree::Root;

    #[test]
    fn counts_leave_out_tests_and_hide_names_by_default() {
        let d = scratch();
        let big = "fn a() {\n    x.unwrap();\n}\n#[cfg(test)]\nmod t {\n    fn b() { y.unwrap(); }\n}\nfn c() { unsafe { z() } }\n";
        put(&d, "secret-unit/src/lib.rs", big);
        let t = scan_tree(&Root::new(&d).unwrap()).unwrap();
        let r = items_report(&t, false);
        assert!(r.contains("TOTAL (1 units)\t1\t2\t1\t1\t0\t0\t0"), "{r}");
        assert!(!r.contains("secret-unit"));
        assert!(items_report(&t, true).contains("secret-unit\t1\t2"));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn places_left_unread_at_a_work_cap_are_printed_and_a_clean_tree_prints_no_such_line() {
        let d = scratch();
        put(&d, "u-a/src/lib.rs", "fn a() {}\n");
        let mut t = scan_tree(&Root::new(&d).unwrap()).unwrap();
        assert!(!items_report(&t, false).contains("work cap"));
        t.files[0].scan.skipped = 3;
        let r = items_report(&t, false);
        assert!(r.contains("unread at the work cap"), "{r}");
        assert!(r.contains("counted, not read): 3\n"), "{r}");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn both_reports_print_the_settings_and_the_set_aside_block_and_keep_the_old_lines() {
        let (b, n) = (scratch(), scratch());
        put(&b, "u-a/src/lib.rs", "pub fn f() -> u8 {\n    1\n}\n");
        put(&n, "u-a/src/lib.rs", "pub fn g() -> u8 {\n    2\n}\n");
        let (bs, ns) = (
            scan_tree(&Root::new(&b).unwrap()).unwrap(),
            scan_tree(&Root::new(&n).unwrap()).unwrap(),
        );
        let text = review_report(
            &crate::review::review(&bs, &ns, Opts::default(), 0.8),
            false,
        );
        assert!(
            text.starts_with("decisions for a person: 0\n  moved functions: 0\n"),
            "{text}"
        );
        for want in [
            "ordinary changed functions (no decision): 0\n",
            "settings: line floor 10 lines; near copies at 0.8 or more; tests left out; a run found in more than 40 functions",
            "set aside (counted, not reported above):",
            "new or changed functions under 10 lines (counted here only, never a decision): 1",
            "runs dropped as common (found in more than 40 functions): 0",
            "near pairs hidden by that: 0",
            "near groups hidden or cut short by that: 0",
        ] {
            assert!(text.contains(want), "{want}\n{text}");
        }
        let c = copies_report(&ns, Opts::default(), false, Some(0.8));
        assert!(c.starts_with("exact copy groups across units: 0\n"), "{c}");
        assert!(
            c.contains("functions under 10 lines (not compared): 1"),
            "{c}"
        );
        assert!(
            c.contains("near copies 0.8;")
                && c.contains("near groups hidden or cut short by that: 0"),
            "{c}"
        );
        let plain = copies_report(&ns, Opts::default(), false, None);
        assert!(plain.contains("near copies were not asked for"), "{plain}");
        for d in [b, n] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn unresolved_test_modules_and_unclassified_changes_are_printed_only_when_there() {
        let d = scratch();
        put(&d, "u-a/src/lib.rs", "fn a() {}\n");
        let mut t = scan_tree(&Root::new(&d).unwrap()).unwrap();
        assert!(!items_report(&t, false).contains("test module"));
        t.skips.test_mod_unresolved = 2;
        let r = items_report(&t, false);
        assert!(
            r.contains("out-of-line test modules whose file was not found: 2\n"),
            "{r}"
        );
        let base = scan_tree(&Root::new(&d).unwrap()).unwrap();
        let mut rv = crate::review::review(&base, &base, Opts::default(), 0.8);
        assert!(!review_report(&rv, false).contains("not classified"));
        rv.unclassified_changed = 3;
        let text = review_report(&rv, false);
        assert!(text.contains("decisions for a person: 3\n"), "{text}");
        assert!(
            text.contains("  units where the count of unsafe not classified changed: 3\n"),
            "{text}"
        );
        let _ = std::fs::remove_dir_all(d);
    }
}

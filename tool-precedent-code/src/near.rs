// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! Near copies: functions in different units whose bodies are almost the same.
//!
//! Similarity is the overlap of the two functions' five-token shingles (shared divided by
//! the size of the union). A shingle found in more than [`MAX_COMMON`] functions is boilerplate
//! and is not used to find candidates, so the measure runs slightly low on very common code.
//! Pairs of identical bodies are the exact report's business and are not paired here. Pairs are
//! joined into groups, so a group can hold a function that is only close to one other member.
//!
//! The boilerplate rule is a cliff: when more than [`MAX_COMMON`] functions share one template,
//! every run of it is set aside and the template's near copies vanish. The rule is kept, but what
//! it sets aside is now counted ([`NearStats`]): the runs, the pairs and the groups that would
//! have been found without it. The counts come from an exact pass (prefix filtering over the
//! rarest runs), made only when at least one run was set aside.

use crate::copies::{Group, Member, Opts};
use crate::items::{Item, Kind};
use crate::treescan::TreeScan;
use std::collections::{BTreeSet, HashMap};

/// A shingle found in more functions than this is boilerplate.
pub const MAX_COMMON: usize = 40;
/// A function with fewer shingles than this is too small to compare.
pub const MIN_SHINGLES: usize = 8;

/// What the near-copy rules set aside, as counts. All zero means the rules hid nothing.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct NearStats {
    /// Distinct five-token runs found in more than [`MAX_COMMON`] candidate functions.
    pub common_runs: usize,
    /// Pairs of functions (different units, different bodies) that reach the threshold when
    /// those runs are counted, and do not reach it when they are set aside.
    pub hidden_pairs: usize,
    /// Groups of the exact pass that are not a group of the normal pass: a whole group hidden
    /// or a group cut short.
    pub hidden_groups: usize,
    /// Functions of at least the line floor with fewer than [`MIN_SHINGLES`] runs: too small to
    /// compare.
    pub too_few_runs: usize,
}

struct Cand<'a> {
    unit: &'a str,
    path: &'a str,
    item: &'a Item,
}

fn candidates(t: &TreeScan, o: Opts) -> Vec<Cand<'_>> {
    let mut v = vec![];
    for f in &t.files {
        for i in &f.scan.items {
            let keep = i.kind == Kind::Fn
                && i.lines() >= o.min_lines
                && (!i.test || o.include_tests)
                && i.shingles.len() >= MIN_SHINGLES;
            if keep {
                v.push(Cand {
                    unit: &f.unit,
                    path: &f.path,
                    item: i,
                });
            }
        }
    }
    v
}

fn find(parent: &mut [usize], mut x: usize) -> usize {
    while let Some(&p) = parent.get(x) {
        if p == x {
            break;
        }
        let gp = parent.get(p).copied().unwrap_or(p);
        if let Some(slot) = parent.get_mut(x) {
            *slot = gp;
        }
        x = gp;
    }
    x
}

fn run_index(c: &[Cand<'_>]) -> HashMap<u64, Vec<usize>> {
    let mut index: HashMap<u64, Vec<usize>> = HashMap::new();
    for (n, x) in c.iter().enumerate() {
        for &s in &x.item.shingles {
            index.entry(s).or_default().push(n);
        }
    }
    index
}

/// Whether two candidates may be paired at all: different units, different bodies.
fn pairable(x: &Cand<'_>, y: &Cand<'_>) -> bool {
    x.unit != y.unit && x.item.fp != y.item.fp
}

#[allow(clippy::cast_precision_loss)]
fn reaches(x: &Cand<'_>, y: &Cand<'_>, shared: usize, threshold: f64) -> bool {
    let union = x.item.shingles.len() + y.item.shingles.len() - shared;
    shared as f64 / union as f64 >= threshold
}

/// Pairs (low, high) of candidate indexes that are near copies at `threshold`, with the
/// boilerplate rule applied.
fn near_pairs(
    c: &[Cand<'_>],
    index: &HashMap<u64, Vec<usize>>,
    threshold: f64,
) -> Vec<(usize, usize)> {
    let mut pairs = vec![];
    for (i, x) in c.iter().enumerate() {
        let mut shared: HashMap<usize, usize> = HashMap::new();
        for s in &x.item.shingles {
            let hits = index.get(s).map_or(&[][..], Vec::as_slice);
            if hits.len() > MAX_COMMON {
                continue;
            }
            for &j in hits.iter().filter(|&&j| j > i) {
                *shared.entry(j).or_default() += 1;
            }
        }
        for (j, n) in shared {
            let Some(y) = c.get(j) else { continue };
            if pairable(x, y) && reaches(x, y, n, threshold) {
                pairs.push((i, j));
            }
        }
    }
    pairs.sort_unstable();
    pairs
}

/// How many of the rarest runs of a set of `len` runs must be searched so that no pair reaching
/// `threshold` is missed (prefix filtering; a pair at the threshold shares at least
/// `floor(threshold * len)` runs, so it shares one inside the first `len - that + 1`).
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn prefix_len(len: usize, threshold: f64) -> usize {
    let need = (threshold * len as f64 - 1e-9).floor().max(0.0) as usize;
    (len + 1).saturating_sub(need).clamp(1, len.max(1))
}

/// Every pair that reaches `threshold`, with no boilerplate rule: the exact answer.
fn exact_pairs(
    c: &[Cand<'_>],
    index: &HashMap<u64, Vec<usize>>,
    threshold: f64,
) -> Vec<(usize, usize)> {
    let freq = |s: &u64| index.get(s).map_or(0, Vec::len);
    let ordered: Vec<Vec<u64>> = c
        .iter()
        .map(|x| {
            let mut v = x.item.shingles.clone();
            v.sort_unstable_by_key(|s| (freq(s), *s));
            v
        })
        .collect();
    let mut prefixes: HashMap<u64, Vec<usize>> = HashMap::new();
    for (n, v) in ordered.iter().enumerate() {
        for s in v.iter().take(prefix_len(v.len(), threshold)) {
            prefixes.entry(*s).or_default().push(n);
        }
    }
    let mut pairs = vec![];
    for (i, x) in c.iter().enumerate() {
        let mut cand: BTreeSet<usize> = BTreeSet::new();
        for s in ordered
            .get(i)
            .into_iter()
            .flat_map(|v| v.iter().take(prefix_len(v.len(), threshold)))
        {
            cand.extend(prefixes.get(s).into_iter().flatten().filter(|&&j| j > i));
        }
        for j in cand {
            let Some(y) = c.get(j) else { continue };
            if pairable(x, y)
                && reaches(x, y, overlap(&x.item.shingles, &y.item.shingles), threshold)
            {
                pairs.push((i, j));
            }
        }
    }
    pairs.sort_unstable();
    pairs
}

/// Size of the overlap of two sorted, de-duplicated lists.
fn overlap(left: &[u64], right: &[u64]) -> usize {
    let (mut at_left, mut at_right, mut both) = (0, 0, 0);
    while let (Some(l), Some(r)) = (left.get(at_left), right.get(at_right)) {
        match l.cmp(r) {
            std::cmp::Ordering::Less => at_left += 1,
            std::cmp::Ordering::Greater => at_right += 1,
            std::cmp::Ordering::Equal => {
                both += 1;
                at_left += 1;
                at_right += 1;
            }
        }
    }
    both
}

/// Connected sets of two or more candidates, each sorted, joined by `pairs`.
fn components(len: usize, pairs: &[(usize, usize)]) -> Vec<Vec<usize>> {
    let mut parent: Vec<usize> = (0..len).collect();
    for &(a, b) in pairs {
        let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
        if let Some(slot) = parent.get_mut(rb.max(ra)) {
            *slot = rb.min(ra);
        }
    }
    let mut by: HashMap<usize, Vec<usize>> = HashMap::new();
    for n in 0..len {
        let r = find(&mut parent, n);
        by.entry(r).or_default().push(n);
    }
    by.into_values().filter(|m| m.len() >= 2).collect()
}

/// Groups of near copies across units, largest first. `threshold` is in (0, 1).
#[must_use]
pub fn near_groups(t: &TreeScan, o: Opts, threshold: f64) -> Vec<Group> {
    near_report(t, o, threshold).0
}

/// The same groups, and what the boilerplate rule and the size floor set aside.
#[must_use]
pub fn near_report(t: &TreeScan, o: Opts, threshold: f64) -> (Vec<Group>, NearStats) {
    let c = candidates(t, o);
    let index = run_index(&c);
    let pairs = near_pairs(&c, &index, threshold);
    let sets = components(c.len(), &pairs);
    let mut stats = NearStats {
        too_few_runs: too_few(t, o),
        common_runs: index.values().filter(|h| h.len() > MAX_COMMON).count(),
        ..NearStats::default()
    };
    if stats.common_runs > 0 {
        let all = exact_pairs(&c, &index, threshold);
        let kept: BTreeSet<(usize, usize)> = pairs.iter().copied().collect();
        stats.hidden_pairs = all.iter().filter(|p| !kept.contains(p)).count();
        let seen: BTreeSet<Vec<usize>> = sets
            .iter()
            .map(|m| {
                let mut m = m.clone();
                m.sort_unstable();
                m
            })
            .collect();
        stats.hidden_groups = components(c.len(), &all)
            .into_iter()
            .filter(|m| {
                let mut m = m.clone();
                m.sort_unstable();
                !seen.contains(&m)
            })
            .count();
    }
    let mut out: Vec<Group> = sets.iter().map(|m| to_group(&c, m)).collect();
    out.sort_by(|a, b| {
        b.members
            .len()
            .cmp(&a.members.len())
            .then(b.lines.cmp(&a.lines))
            .then_with(|| first(a).cmp(&first(b)))
    });
    (out, stats)
}

/// Functions that are long enough but have too few runs to be compared.
fn too_few(t: &TreeScan, o: Opts) -> usize {
    t.files
        .iter()
        .flat_map(|f| &f.scan.items)
        .filter(|i| {
            i.kind == Kind::Fn
                && i.lines() >= o.min_lines
                && (!i.test || o.include_tests)
                && i.shingles.len() < MIN_SHINGLES
        })
        .count()
}

fn first(g: &Group) -> (&str, usize) {
    g.members
        .first()
        .map_or(("", 0), |m| (m.path.as_str(), m.line))
}

fn to_group(c: &[Cand<'_>], idx: &[usize]) -> Group {
    let mut members: Vec<Member> = idx
        .iter()
        .filter_map(|&n| c.get(n))
        .map(|x| Member {
            unit: x.unit.to_string(),
            path: x.path.to_string(),
            name: x.item.name.clone(),
            line: x.item.line,
            fp: x.item.fp.clone(),
        })
        .collect();
    members.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    let lines = idx
        .iter()
        .filter_map(|&n| c.get(n))
        .map(|x| x.item.lines())
        .max()
        .unwrap_or(0);
    Group { lines, members }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::treescan::{
        scan_tree,
        tests_support::{put, scratch},
    };
    use std::fmt::Write;
    use tool_precedent_core::tree::Root;

    fn body(edit: Option<usize>) -> String {
        let mut s = String::from("pub fn run(x: u32) -> u32 {\n    let mut total = x;\n");
        for k in 0..16 {
            let add = if edit == Some(k) { 99 } else { k };
            let _ = writeln!(s, "    total = total.wrapping_mul(31).wrapping_add({add});");
        }
        s.push_str("    total\n}\n");
        s
    }

    #[test]
    fn one_edited_line_is_a_near_copy_and_unrelated_code_is_not() {
        let d = scratch();
        put(&d, "u-a/src/lib.rs", &body(None));
        put(&d, "u-b/src/lib.rs", &body(Some(7)));
        put(
            &d,
            "u-c/src/lib.rs",
            "pub fn other() {\n    println!(\"alpha\");\n    println!(\"bravo\");\n    println!(\"charlie\");\n    println!(\"delta\");\n    println!(\"echo\");\n    println!(\"foxtrot\");\n    println!(\"golf\");\n    println!(\"hotel\");\n    println!(\"india\");\n    println!(\"juliet\");\n}\n",
        );
        let t = scan_tree(&Root::new(&d).unwrap()).unwrap();
        let g = near_groups(&t, Opts::default(), 0.6);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].units().into_iter().collect::<Vec<_>>(), ["u-a", "u-b"]);
        assert!(near_groups(&t, Opts::default(), 0.99).is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn identical_bodies_and_same_unit_pairs_are_left_to_the_exact_report() {
        let d = scratch();
        put(&d, "u-a/src/one.rs", &body(None));
        put(&d, "u-b/src/two.rs", &body(None));
        put(&d, "u-c/src/one.rs", &body(Some(3)));
        put(&d, "u-c/src/two.rs", &body(Some(4)));
        let t = scan_tree(&Root::new(&d).unwrap()).unwrap();
        let g = near_groups(&t, Opts::default(), 0.6);
        // u-a and u-b are identical (no pair). Each is near to both u-c functions; u-c's two are
        // in one unit (no pair), but all four join through the cross-unit pairs.
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].members.len(), 4);
        let only_exact = scratch();
        put(&only_exact, "u-a/src/lib.rs", &body(None));
        put(&only_exact, "u-b/src/lib.rs", &body(None));
        let t = scan_tree(&Root::new(&only_exact).unwrap()).unwrap();
        assert!(near_groups(&t, Opts::default(), 0.6).is_empty());
        let _ = std::fs::remove_dir_all(d);
        let _ = std::fs::remove_dir_all(only_exact);
    }

    /// A template function in unit `u` whose line `edit` (0..8) is changed to `u`'s own number.
    fn template(u: usize, extra: usize) -> String {
        let mut s = String::from("pub fn main() {\n    let mut total: u64 = 0;\n");
        for k in 0..8 {
            let add = if k == u % 8 { 100 + u } else { k };
            let _ = writeln!(s, "    total = total.wrapping_mul(31).wrapping_add({add});");
        }
        for k in 0..extra {
            let _ = writeln!(s, "    total = total.wrapping_sub({});", 1000 + u * 7 + k);
        }
        s.push_str("}\n");
        s
    }

    fn many(n: usize, extra: impl Fn(usize) -> usize) -> std::path::PathBuf {
        let d = scratch();
        for u in 0..n {
            put(
                &d,
                &format!("unit-{u:03}/src/main.rs"),
                &template(u, extra(u)),
            );
        }
        d
    }

    #[test]
    fn the_cliff_is_counted_at_41_and_not_at_40() {
        for (n, cut) in [(2, false), (40, false), (41, true), (60, true)] {
            let d = many(n, |_| 0);
            let t = scan_tree(&Root::new(&d).unwrap()).unwrap();
            let (g, st) = near_report(&t, Opts::default(), 0.6);
            if cut {
                assert!(g.is_empty(), "n {n}");
                assert!(st.common_runs > 0, "n {n}");
                assert_eq!(st.hidden_pairs, n * (n - 1) / 2, "n {n}");
                assert_eq!(st.hidden_groups, 1, "n {n}");
            } else {
                assert_eq!((g.len(), g[0].members.len()), (1, n), "n {n}");
                assert_eq!(st, NearStats::default(), "n {n}");
            }
            let _ = std::fs::remove_dir_all(d);
        }
    }

    /// The exact pass (prefix filtering) must find every pair a plain all-pairs count finds.
    #[test]
    fn the_exact_pass_equals_a_plain_count_of_every_pair() {
        let d = many(45, |u| u % 5 * 3);
        let t = scan_tree(&Root::new(&d).unwrap()).unwrap();
        let c = candidates(&t, Opts::default());
        let index = run_index(&c);
        for th in [0.5, 0.65, 0.8, 0.9, 0.99] {
            let mut plain = vec![];
            for (i, x) in c.iter().enumerate() {
                for (j, y) in c.iter().enumerate().skip(i + 1) {
                    let shared = x
                        .item
                        .shingles
                        .iter()
                        .filter(|s| y.item.shingles.contains(s))
                        .count();
                    if pairable(x, y) && reaches(x, y, shared, th) {
                        plain.push((i, j));
                    }
                }
            }
            assert!(th > 0.6 || !plain.is_empty(), "the test needs real pairs");
            assert_eq!(exact_pairs(&c, &index, th), plain, "threshold {th}");
        }
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_function_with_too_few_runs_is_counted() {
        let d = scratch();
        // 10 lines, but only a few tokens: under MIN_SHINGLES runs.
        put(
            &d,
            "u-a/src/lib.rs",
            &format!("fn f() {{\n{}}}\n", "\n".repeat(9)),
        );
        let t = scan_tree(&Root::new(&d).unwrap()).unwrap();
        assert_eq!(near_report(&t, Opts::default(), 0.8).1.too_few_runs, 1);
        let _ = std::fs::remove_dir_all(d);
    }
}

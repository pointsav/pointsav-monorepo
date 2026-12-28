// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! The review of a change: what a person has to look at, and nothing else.
//!
//! Compares a base tree (a checkout of the earlier state) with the current tree and sorts the
//! changed items into the few kinds that need a decision: a function that moved, a function
//! copied into another unit, a function duplicated inside one unit, a new near copy of a function
//! in another unit, and an `unsafe` block added or removed. Every other changed function of at
//! least the line floor is an ordinary edit: it is counted and needs no row. A new or changed
//! function under the line floor is counted as set aside. Identity is the body fingerprint, so a
//! rename alone is not a change and a moved function is found by its body, not its name.
//!
//! One decision per group of copies. A new function is a decision unless it is the earliest member
//! (unit name, then path, then line) of a group made only of new functions; when any member of the
//! group exists in the base, every new member is a decision. So two new copies give one decision
//! and three give two. This holds for exact groups and for near groups.
//!
//! Read-only: it reads two trees and writes nothing. Git is not used; the caller supplies the
//! base checkout.

use crate::copies::Opts;
use crate::items::{Item, Kind, UnsafeKind};
use crate::near::{near_report, NearStats, MAX_COMMON, MIN_SHINGLES};
use crate::treescan::TreeScan;
use std::collections::{BTreeMap, BTreeSet};

/// A place an item lives: (unit, path, line).
pub type Place = (String, String, usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DKind {
    Moved,
    Copied,
    Duplicated,
    Near,
    UnsafeAdded(UnsafeKind),
}

/// One thing a person has to decide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub kind: DKind,
    /// Function name; for an `unsafe` block, the enclosing function. Never written to a row.
    pub name: String,
    /// Fingerprint of the item now (the key of an `unsafe` block includes its enclosing function).
    pub fp: String,
    /// Fingerprint of the source: the same as `fp` unless the copy is a near copy.
    pub from_fp: String,
    pub from: Option<Place>,
    pub to: Place,
    /// How many places in `to`'s unit now hold this body.
    pub count: usize,
}

#[derive(Debug, Default, PartialEq)]
pub struct Review {
    pub decisions: Vec<Decision>,
    /// Unsafe items removed (an identity whose count in a unit fell), all kinds.
    pub unsafe_removed: usize,
    /// The same, by kind.
    pub removed: BTreeMap<UnsafeKind, usize>,
    /// Units where the number of `unsafe` places this reader could not classify (for example an
    /// `unsafe fn $name` in a macro body) differs between the base and now. Each is something a
    /// person must look at, so it counts as a decision, but it has no row.
    pub unclassified_changed: usize,
    /// Changed functions that need no decision.
    pub ordinary: usize,
    /// New or changed functions under the line floor: set aside, never a decision.
    pub small: usize,
    /// What the near-copy rules set aside.
    pub near_stats: NearStats,
    /// The settings the review ran with.
    pub min_lines: usize,
    pub near: f64,
    pub include_tests: bool,
}

impl Review {
    #[must_use]
    pub fn decisions(&self) -> usize {
        self.decisions.len() + self.unsafe_removed + self.unclassified_changed
    }

    #[must_use]
    pub fn of(&self, kind: DKind) -> Vec<&Decision> {
        self.decisions.iter().filter(|d| d.kind == kind).collect()
    }
}

type Index = BTreeMap<String, Vec<(String, Place)>>;

fn counted(i: &Item, o: Opts) -> bool {
    !i.test || o.include_tests
}

fn index(t: &TreeScan, o: Opts, kind: Kind) -> Index {
    let mut m: Index = BTreeMap::new();
    for f in &t.files {
        for i in &f.scan.items {
            if i.kind == kind && i.lines() >= o.min_lines && counted(i, o) {
                m.entry(i.fp.clone())
                    .or_default()
                    .push((i.name.clone(), (f.unit.clone(), f.path.clone(), i.line)));
            }
        }
    }
    m
}

/// The places of one kind of `unsafe` item, by (unit, key): what is compared is how many of an
/// identity a unit holds, so a second copy is seen and a move into another unit is seen.
type UnsafeIndex = BTreeMap<(String, String), Vec<(String, Place)>>;

fn unsafe_index(t: &TreeScan, o: Opts, kind: UnsafeKind) -> UnsafeIndex {
    let mut m: UnsafeIndex = BTreeMap::new();
    for f in &t.files {
        for i in f.scan.items.iter().filter(|i| i.kind == Kind::Unsafe(kind)) {
            if counted(i, o) {
                m.entry((f.unit.clone(), i.fp.clone()))
                    .or_default()
                    .push((i.name.clone(), (f.unit.clone(), f.path.clone(), i.line)));
            }
        }
    }
    m
}

/// Unsafe items added (a unit now holds more of an identity than before) and removed (fewer).
fn unsafe_changes(base: &TreeScan, now: &TreeScan, o: Opts, r: &mut Review) {
    for kind in UnsafeKind::ALL {
        let (ub, un) = (unsafe_index(base, o, kind), unsafe_index(now, o, kind));
        for ((unit, fp), here) in &un {
            let before = ub.get(&(unit.clone(), fp.clone())).map_or(0, Vec::len);
            if here.len() > before {
                if let Some((name, to)) = here.first() {
                    r.decisions
                        .push(decision(DKind::UnsafeAdded(kind), name, fp, to, here));
                }
            }
        }
        let gone = ub
            .iter()
            .filter(|(k, v)| un.get(*k).map_or(0, Vec::len) < v.len())
            .count();
        r.unsafe_removed += gone;
        if gone > 0 {
            *r.removed.entry(kind).or_default() += gone;
        }
    }
}

/// The places of `now` that are new: each (unit, path) keeps as many as `old` held there (the
/// earliest lines first) and the rest are new, so a second identical function in a file that
/// already held one is a new place, as a copy in another file is.
fn added<'a>(old: &[(String, Place)], now: &'a [(String, Place)]) -> Vec<&'a Place> {
    let mut held: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    for (_, p) in old {
        *held.entry((p.0.as_str(), p.1.as_str())).or_default() += 1;
    }
    let mut places: Vec<&Place> = now.iter().map(|(_, p)| p).collect();
    places.sort();
    places.retain(|p| match held.get_mut(&(p.0.as_str(), p.1.as_str())) {
        Some(n) if *n > 0 => {
            *n -= 1;
            false
        }
        _ => true,
    });
    places
}

fn decision(kind: DKind, name: &str, fp: &str, to: &Place, now: &[(String, Place)]) -> Decision {
    Decision {
        kind,
        name: name.to_string(),
        fp: fp.to_string(),
        from_fp: fp.to_string(),
        from: None,
        to: to.clone(),
        count: now.iter().filter(|(_, p)| p.0 == to.0).count(),
    }
}

/// Sort the new places of one function body into moves and copies.
fn classify(fp: &str, old: &[(String, Place)], now: &[(String, Place)], r: &mut Review) {
    let name = now.first().map(|(n, _)| n.as_str()).unwrap_or_default();
    let has: BTreeSet<(&str, &str)> = now
        .iter()
        .map(|(_, p)| (p.0.as_str(), p.1.as_str()))
        .collect();
    let mut gone = old
        .iter()
        .filter(|(_, p)| !has.contains(&(p.0.as_str(), p.1.as_str())));
    for to in added(old, now) {
        let mut d = decision(DKind::Moved, name, fp, to, now);
        if let Some((_, from)) = gone.next() {
            d.from = Some(from.clone());
        } else if let Some((_, from)) = old.iter().find(|(_, p)| p.0 != to.0) {
            d.kind = DKind::Copied;
            d.from = Some(from.clone());
        } else {
            d.kind = DKind::Duplicated;
            d.from = old.first().map(|(_, p)| p.clone());
        }
        r.decisions.push(d);
    }
}

/// A body that is not in the base at all, found in one or more places. The earliest place
/// (unit, path, line) is the source and is not a decision; each later place is a copy of it,
/// into another unit or inside the same unit.
fn new_body(fp: &str, here: &[(String, Place)], r: &mut Review) {
    let mut sorted: Vec<&(String, Place)> = here.iter().collect();
    sorted.sort_by(|a, b| a.1.cmp(&b.1));
    let Some((_, src)) = sorted.first() else {
        return;
    };
    r.ordinary += 1;
    for (name, to) in sorted.iter().skip(1).map(|x| (&x.0, &x.1)) {
        let mut d = decision(DKind::Copied, name, fp, to, here);
        if to.0 == src.0 {
            d.kind = DKind::Duplicated;
        }
        d.from = Some(src.clone());
        r.decisions.push(d);
    }
}

/// Fingerprints of the counted functions under the line floor, one per function.
fn small_fps(t: &TreeScan, o: Opts) -> Vec<&str> {
    t.files
        .iter()
        .flat_map(|f| &f.scan.items)
        .filter(|i| i.kind == Kind::Fn && i.lines() < o.min_lines && counted(i, o))
        .map(|i| i.fp.as_str())
        .collect()
}

/// Count the functions under the line floor whose body is not among the base's small functions.
fn small_new(base: &TreeScan, now: &TreeScan, o: Opts) -> usize {
    let had: BTreeSet<&str> = small_fps(base, o).into_iter().collect();
    small_fps(now, o)
        .into_iter()
        .filter(|fp| !had.contains(fp))
        .count()
}

/// Compare `base` with `now`.
#[must_use]
pub fn review(base: &TreeScan, now: &TreeScan, o: Opts, near: f64) -> Review {
    let (old, cur) = (index(base, o, Kind::Fn), index(now, o, Kind::Fn));
    let mut r = Review {
        small: small_new(base, now, o),
        min_lines: o.min_lines,
        near,
        include_tests: o.include_tests,
        ..Review::default()
    };
    for (fp, here) in &cur {
        match old.get(fp) {
            Some(before) => classify(fp, before, here, &mut r),
            None => new_body(fp, here, &mut r),
        }
    }
    near_new(now, o, near, &old, &mut r);
    unsafe_changes(base, now, o, &mut r);
    r.unclassified_changed = unclassified_changed(base, now);
    r
}

/// `unsafe` this reader could not classify, per unit.
fn unclassified_by_unit(t: &TreeScan) -> BTreeMap<&str, usize> {
    let mut m: BTreeMap<&str, usize> = BTreeMap::new();
    for f in &t.files {
        *m.entry(f.unit.as_str()).or_default() += f.scan.unsafe_unclassified;
    }
    m
}

/// How many units hold a different number of unclassified `unsafe` places than in the base.
fn unclassified_changed(base: &TreeScan, now: &TreeScan) -> usize {
    let (b, n) = (unclassified_by_unit(base), unclassified_by_unit(now));
    let units: BTreeSet<&str> = b.keys().chain(n.keys()).copied().collect();
    units
        .into_iter()
        .filter(|u| b.get(u).copied().unwrap_or(0) != n.get(u).copied().unwrap_or(0))
        .count()
}

/// New functions (body not in the base) in a near-copy group that spans two units. A group made
/// only of new functions keeps its earliest member out of the decisions; a group with a member in
/// the base makes every new member a decision. A function that already has a decision from the
/// exact pass is not counted twice. Decisions leave the `ordinary` count.
fn near_new(now: &TreeScan, o: Opts, near: f64, old: &Index, r: &mut Review) {
    let (groups, stats) = near_report(now, o, near);
    r.near_stats = stats;
    let place = |m: &crate::copies::Member| (m.unit.clone(), m.path.clone(), m.line);
    let decided: BTreeSet<Place> = r.decisions.iter().map(|d| d.to.clone()).collect();
    for g in groups {
        let all_new = g.members.iter().all(|m| !old.contains_key(&m.fp));
        let earliest = g.members.iter().map(place).min();
        for m in g.members.iter().filter(|m| !old.contains_key(&m.fp)) {
            let to = place(m);
            if decided.contains(&to) || (all_new && Some(&to) == earliest.as_ref()) {
                continue;
            }
            let Some(src) = g.members.iter().find(|x| x.unit != m.unit) else {
                continue;
            };
            r.decisions.push(Decision {
                kind: DKind::Near,
                name: m.name.clone(),
                fp: m.fp.clone(),
                from_fp: src.fp.clone(),
                from: Some(place(src)),
                to,
                count: 1,
            });
            r.ordinary = r.ordinary.saturating_sub(1);
        }
    }
}

/// The settings a review ran with, for the report.
#[must_use]
pub fn settings(r: &Review) -> String {
    format!(
        "settings: line floor {} lines; near copies at {} or more; tests {}; a run found in more than {MAX_COMMON} functions is set aside as common; a function needs {MIN_SHINGLES} runs to be compared",
        r.min_lines,
        r.near,
        if r.include_tests { "included" } else { "left out" }
    )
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

    fn body(name: &str, tweak: u32) -> String {
        let mut s = format!("pub fn {name}(x: u32) -> u32 {{\n    let mut t = x;\n");
        for k in 0..14 {
            let _ = writeln!(s, "    t = t.wrapping_mul(31).wrapping_add({});", k + tweak);
        }
        s.push_str("    t\n}\n");
        s
    }

    fn scan(d: &std::path::Path) -> TreeScan {
        scan_tree(&Root::new(d).unwrap()).unwrap()
    }

    fn run(base: &std::path::Path, now: &std::path::Path) -> Review {
        review(&scan(base), &scan(now), Opts::default(), 0.8)
    }

    #[test]
    fn a_function_moved_to_another_file_is_a_move_and_a_rename_alone_is_nothing() {
        let (b, n) = (scratch(), scratch());
        put(&b, "u-a/src/old.rs", &body("run", 0));
        put(&n, "u-a/src/new.rs", &body("run", 0));
        let r = run(&b, &n);
        assert_eq!((r.of(DKind::Moved).len(), r.decisions()), (1, 1));
        let (b2, n2) = (scratch(), scratch());
        put(&b2, "u-a/src/lib.rs", &body("run", 0));
        put(&n2, "u-a/src/lib.rs", &body("renamed", 0));
        assert_eq!(run(&b2, &n2).decisions(), 0);
        for d in [b, n, b2, n2] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn a_copy_into_another_unit_and_one_inside_the_same_unit_are_told_apart() {
        let (b, n) = (scratch(), scratch());
        put(&b, "u-a/src/lib.rs", &body("run", 0));
        put(&n, "u-a/src/lib.rs", &body("run", 0));
        put(&n, "u-b/src/lib.rs", &body("run", 0));
        put(&n, "u-a/src/again.rs", &body("run", 0));
        let r = run(&b, &n);
        assert_eq!(
            (
                r.of(DKind::Copied).len(),
                r.of(DKind::Duplicated).len(),
                r.of(DKind::Moved).len()
            ),
            (1, 1, 0)
        );
        for d in [b, n] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn an_edit_is_ordinary_but_an_edited_copy_of_another_unit_is_a_near_copy_decision() {
        let (b, n) = (scratch(), scratch());
        put(&b, "u-a/src/lib.rs", &body("run", 0));
        put(&n, "u-a/src/lib.rs", &body("run", 1));
        let r = run(&b, &n);
        assert_eq!((r.ordinary, r.decisions()), (1, 0));
        let (b2, n2) = (scratch(), scratch());
        put(&b2, "u-a/src/lib.rs", &body("run", 0));
        put(&n2, "u-a/src/lib.rs", &body("run", 0));
        let mut edited = body("run", 0).replace("wrapping_add(3)", "wrapping_add(300)");
        edited.push('\n');
        put(&n2, "u-b/src/lib.rs", &edited);
        let r = run(&b2, &n2);
        assert_eq!((r.of(DKind::Near).len(), r.ordinary), (1, 0));
        for d in [b, n, b2, n2] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn unsafe_blocks_added_and_removed_are_decisions_even_when_the_function_is_short() {
        let (b, n) = (scratch(), scratch());
        put(&b, "u-a/src/lib.rs", "fn f() { unsafe { a() } }\n");
        put(
            &n,
            "u-a/src/lib.rs",
            "fn f() { unsafe { b() } }\nfn g() { unsafe { c() } }\n",
        );
        let r = run(&b, &n);
        assert_eq!(
            (
                r.of(DKind::UnsafeAdded(UnsafeKind::Block)).len(),
                r.unsafe_removed
            ),
            (2, 1)
        );
        for d in [b, n] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    fn clean(dirs: &[std::path::PathBuf]) {
        for d in dirs {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn unsafe_fn_and_unsafe_impl_added_are_decisions() {
        // The audit's finding 5: these raised nothing before.
        let (b, n) = (scratch(), scratch());
        put(&b, "u-a/src/lib.rs", "pub fn f() -> u8 { 1 }\n");
        put(
            &n,
            "u-a/src/lib.rs",
            "pub fn f() -> u8 { 1 }\npub unsafe fn g(p: *const u8) -> u8 { *p }\nstruct S;\nunsafe impl Send for S {}\n",
        );
        let r = run(&b, &n);
        assert_eq!(r.of(DKind::UnsafeAdded(UnsafeKind::Fn)).len(), 1);
        assert_eq!(r.of(DKind::UnsafeAdded(UnsafeKind::Impl)).len(), 1);
        assert_eq!(r.of(DKind::UnsafeAdded(UnsafeKind::Block)).len(), 0);
        assert_eq!(r.decisions(), 2);
        clean(&[b, n]);
    }

    #[test]
    fn adding_unsafe_to_an_existing_fn_is_one_decision_and_removing_it_is_a_removal() {
        let (b, n) = (scratch(), scratch());
        put(
            &b,
            "u-a/src/lib.rs",
            "pub fn g(p: *const u8) -> u8 { *p }\n",
        );
        put(
            &n,
            "u-a/src/lib.rs",
            "pub unsafe fn g(p: *const u8) -> u8 { *p }\n",
        );
        let r = run(&b, &n);
        assert_eq!(
            (
                r.of(DKind::UnsafeAdded(UnsafeKind::Fn)).len(),
                r.unsafe_removed
            ),
            (1, 0)
        );
        let back = run(&n, &b);
        assert_eq!((back.decisions.len(), back.unsafe_removed), (0, 1));
        assert_eq!(back.removed.get(&UnsafeKind::Fn), Some(&1));
        clean(&[b, n]);
    }

    #[test]
    fn a_second_identical_unsafe_item_in_a_unit_is_a_decision_with_its_count() {
        let (b, n) = (scratch(), scratch());
        put(
            &b,
            "u-a/src/lib.rs",
            "struct S;\nunsafe impl Send for S {}\n",
        );
        put(
            &n,
            "u-a/src/lib.rs",
            "struct S;\nunsafe impl Send for S {}\nmod m {\n    struct S;\n    unsafe impl Send for S {}\n}\n",
        );
        let r = run(&b, &n);
        let d = r.of(DKind::UnsafeAdded(UnsafeKind::Impl));
        assert_eq!((d.len(), d[0].count), (1, 2));
        clean(&[b, n]);
    }

    #[test]
    fn an_unsafe_item_moved_to_another_file_is_quiet_and_to_another_unit_is_a_decision() {
        let (b, n, m) = (scratch(), scratch(), scratch());
        put(
            &b,
            "u-a/src/lib.rs",
            "struct S;\nunsafe impl Send for S {}\n",
        );
        put(
            &n,
            "u-a/src/other.rs",
            "struct S;\nunsafe impl Send for S {}\n",
        );
        put(
            &m,
            "u-b/src/lib.rs",
            "struct S;\nunsafe impl Send for S {}\n",
        );
        assert_eq!(run(&b, &n).decisions(), 0);
        let r = run(&b, &m);
        assert_eq!(
            (
                r.of(DKind::UnsafeAdded(UnsafeKind::Impl)).len(),
                r.unsafe_removed
            ),
            (1, 1)
        );
        clean(&[b, n, m]);
    }

    #[test]
    fn the_2021_and_2024_spellings_of_an_extern_block_raise_nothing() {
        let (b, n) = (scratch(), scratch());
        put(
            &b,
            "u-a/src/lib.rs",
            "extern \"C\" { fn c(); }\n#[no_mangle]\npub extern \"C\" fn e() {}\n",
        );
        put(
            &n,
            "u-a/src/lib.rs",
            "unsafe extern \"C\" { fn c(); }\n#[unsafe(no_mangle)]\npub extern \"C\" fn e() {}\n",
        );
        assert_eq!(run(&b, &n).decisions(), 0);
        clean(&[b, n]);
    }

    #[test]
    fn an_unsafe_item_in_test_code_is_not_a_decision_by_default() {
        let (b, n) = (scratch(), scratch());
        put(&b, "u-a/src/lib.rs", "pub fn f() {}\n");
        put(
            &n,
            "u-a/src/lib.rs",
            "pub fn f() {}\n#[cfg(test)]\nmod t {\n    unsafe fn g() {}\n}\n",
        );
        assert_eq!(run(&b, &n).decisions(), 0);
        clean(&[b, n]);
    }

    /// A function of 11 lines named `main`; `word` makes a near copy that differs in one string.
    fn main_fn(word: &str) -> String {
        let mut s = String::from("pub fn main() {\n    let mut total: u64 = 0;\n");
        for k in 0..7 {
            let _ = writeln!(s, "    total = total.wrapping_mul(31).wrapping_add({k});");
        }
        let _ = writeln!(s, "    println!(\"{word} {{}}\", total);\n}}");
        s
    }

    fn many(n: usize, word: impl Fn(usize) -> String) -> std::path::PathBuf {
        let d = scratch();
        for u in 0..n {
            put(&d, &format!("unit-{u:03}/src/main.rs"), &main_fn(&word(u)));
        }
        d
    }

    #[test]
    fn n_new_identical_functions_in_n_units_give_n_minus_1_decisions_at_every_size() {
        let empty = scratch();
        for n in [2, 5, 30, 40, 41, 45, 60] {
            let d = many(n, |_| "alpha".into());
            let r = run(&empty, &d);
            assert_eq!(r.decisions(), n - 1, "n {n}");
            assert_eq!(r.of(DKind::Copied).len(), n - 1, "n {n}");
            assert_eq!(r.ordinary, 1, "n {n}");
            // the source is the earliest unit, and no function is both source and copy
            assert!(r
                .of(DKind::Copied)
                .iter()
                .all(|x| x.from.as_ref().map(|p| p.0.as_str()) == Some("unit-000")));
            clean(&[d]);
        }
        clean(&[empty]);
    }

    #[test]
    fn near_copies_give_n_minus_1_up_to_40_and_41_or_more_report_what_was_set_aside() {
        let empty = scratch();
        for n in [2, 5, 30, 40, 41, 45, 60] {
            let d = many(n, |u| format!("w{u}"));
            let r = run(&empty, &d);
            if n <= 40 {
                assert_eq!((r.decisions(), r.ordinary), (n - 1, 1), "n {n}");
                assert_eq!(r.near_stats.hidden_pairs, 0, "n {n}");
            } else {
                // The known cliff stays, but it is no longer silent.
                assert_eq!((r.decisions(), r.ordinary), (0, n), "n {n}");
                assert!(r.near_stats.common_runs > 0, "n {n}");
                assert_eq!(r.near_stats.hidden_pairs, n * (n - 1) / 2, "n {n}");
                assert_eq!(r.near_stats.hidden_groups, 1, "n {n}");
                let text = crate::report::review_report(&r, false);
                assert!(
                    text.contains(&format!("near pairs hidden by that: {}", n * (n - 1) / 2)),
                    "{text}"
                );
            }
            clean(&[d]);
        }
        clean(&[empty]);
    }

    #[test]
    fn two_new_identical_functions_in_two_units_are_one_copied_decision() {
        // The hand test: the base has two units with a short function; the change adds the same
        // 11-line function to both. It was 0 decisions and 2 ordinary.
        let (b, n) = (scratch(), scratch());
        put(&b, "aaa/src/lib.rs", "pub fn s() -> u8 { 1 }\n");
        put(&b, "bbb/src/lib.rs", "pub fn s() -> u8 { 1 }\n");
        put(
            &n,
            "aaa/src/lib.rs",
            &format!("pub fn s() -> u8 {{ 1 }}\n{}", body("run", 0)),
        );
        put(
            &n,
            "bbb/src/lib.rs",
            &format!("pub fn s() -> u8 {{ 1 }}\n{}", body("run", 0)),
        );
        let r = run(&b, &n);
        assert_eq!((r.decisions(), r.ordinary), (1, 1));
        let d = r.of(DKind::Copied);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].to.0, "bbb");
        assert_eq!(d[0].from.as_ref().map(|p| p.0.as_str()), Some("aaa"));
        assert_eq!(d[0].fp, d[0].from_fp);
        clean(&[b, n]);
    }

    #[test]
    fn three_new_identical_functions_give_two_decisions() {
        let (b, n) = (scratch(), scratch());
        for u in ["u-a", "u-b", "u-c"] {
            put(&n, &format!("{u}/src/lib.rs"), &body("run", 0));
        }
        let r = run(&b, &n);
        assert_eq!((r.decisions(), r.ordinary), (2, 1));
        let to: Vec<&str> = r.decisions.iter().map(|d| d.to.0.as_str()).collect();
        assert_eq!(to, ["u-b", "u-c"]);
        clean(&[b, n]);
    }

    #[test]
    fn two_new_identical_functions_inside_one_unit_are_one_duplicated_decision() {
        let (b, n) = (scratch(), scratch());
        put(&n, "u-a/src/one.rs", &body("run", 0));
        put(&n, "u-a/src/two.rs", &body("again", 0));
        let r = run(&b, &n);
        assert_eq!((r.of(DKind::Duplicated).len(), r.decisions()), (1, 1));
        clean(&[b, n]);
    }

    #[test]
    fn a_group_with_a_member_in_the_base_makes_every_new_member_a_decision() {
        // exact: the old function is in u-a; copies appear in u-b and u-c
        let (b, n) = (scratch(), scratch());
        put(&b, "u-a/src/lib.rs", &body("run", 0));
        for u in ["u-a", "u-b", "u-c"] {
            put(&n, &format!("{u}/src/lib.rs"), &body("run", 0));
        }
        let r = run(&b, &n);
        assert_eq!(
            (r.of(DKind::Copied).len(), r.decisions(), r.ordinary),
            (2, 2, 0)
        );
        // near: the old function is in u-a; two edited copies appear in u-b and u-c
        let (b2, n2) = (scratch(), scratch());
        put(&b2, "u-a/src/lib.rs", &body("run", 0));
        put(&n2, "u-a/src/lib.rs", &body("run", 0));
        let mut one = body("run", 0).replace("wrapping_add(3)", "wrapping_add(300)");
        one.push('\n');
        let two = body("run", 0).replace("wrapping_add(5)", "wrapping_add(500)");
        put(&n2, "u-b/src/lib.rs", &one);
        put(&n2, "u-c/src/lib.rs", &two);
        let r = run(&b2, &n2);
        assert_eq!(
            (r.of(DKind::Near).len(), r.decisions(), r.ordinary),
            (2, 2, 0)
        );
        clean(&[b, n, b2, n2]);
    }

    #[test]
    fn two_new_near_copies_are_one_decision_and_an_exact_pair_beside_a_near_one_is_not_counted_twice(
    ) {
        let (b, n) = (scratch(), scratch());
        put(&n, "u-a/src/lib.rs", &body("run", 0));
        let edited = body("run", 0).replace("wrapping_add(3)", "wrapping_add(300)");
        put(&n, "u-b/src/lib.rs", &edited);
        let r = run(&b, &n);
        assert_eq!(
            (r.of(DKind::Near).len(), r.decisions(), r.ordinary),
            (1, 1, 1)
        );
        // u-b and u-c identical, u-a near both: three functions, two decisions
        let n2 = scratch();
        put(&n2, "u-a/src/lib.rs", &body("run", 0));
        put(&n2, "u-b/src/lib.rs", &edited);
        put(&n2, "u-c/src/lib.rs", &edited);
        let r = run(&b, &n2);
        assert_eq!((r.decisions(), r.ordinary), (2, 1));
        // the decisions name three different places
        let places: BTreeSet<&Place> = r.decisions.iter().map(|d| &d.to).collect();
        assert_eq!(places.len(), 2);
        clean(&[b, n, n2]);
    }

    #[test]
    fn a_changed_function_in_the_base_is_ordinary_and_not_a_decision() {
        let (b, n) = (scratch(), scratch());
        put(&b, "u-a/src/lib.rs", &body("run", 0));
        put(&n, "u-a/src/lib.rs", &body("run", 1));
        let r = run(&b, &n);
        assert_eq!((r.decisions(), r.ordinary, r.small), (0, 1, 0));
        clean(&[b, n]);
    }

    #[test]
    fn small_new_or_changed_functions_are_counted_as_set_aside_and_never_decide() {
        let (b, n) = (scratch(), scratch());
        let mut now = String::new();
        for k in 0..240 {
            let _ = writeln!(
                now,
                "pub fn f{k}() -> u32 {{\n    let x = {k};\n    x + 1\n}}"
            );
        }
        put(
            &b,
            "u-a/src/lib.rs",
            "pub fn f0() -> u32 {\n    let x = 0;\n    x + 1\n}\n",
        );
        put(&n, "u-a/src/lib.rs", &now);
        put(&n, "u-b/src/lib.rs", &now);
        let r = run(&b, &n);
        // 480 small functions in two units; the two copies of f0 have a body the base holds
        assert_eq!((r.small, r.ordinary, r.decisions()), (478, 0, 0));
        // a function that shrinks under the floor is counted too
        let (b2, n2) = (scratch(), scratch());
        put(&b2, "u-a/src/lib.rs", &body("run", 0));
        put(&n2, "u-a/src/lib.rs", "pub fn run() -> u32 {\n    1\n}\n");
        let r = run(&b2, &n2);
        assert_eq!((r.small, r.ordinary, r.decisions()), (1, 0, 0));
        clean(&[b, n, b2, n2]);
    }

    #[test]
    fn a_second_identical_function_in_the_same_file_is_a_duplicated_decision() {
        let (b, n) = (scratch(), scratch());
        put(&b, "u-a/src/lib.rs", &body("run", 0));
        put(
            &n,
            "u-a/src/lib.rs",
            &format!("{}\n{}", body("run", 0), body("again", 0)),
        );
        let r = run(&b, &n);
        assert_eq!((r.of(DKind::Duplicated).len(), r.decisions()), (1, 1));
        let d = &r.decisions[0];
        // the place that is new is the later one; the source is the old one
        assert_eq!(
            (d.count, d.to.1.as_str(), d.to.2 > 1),
            (2, "u-a/src/lib.rs", true)
        );
        assert_eq!(
            d.from.as_ref().map(|p| (p.1.as_str(), p.2)),
            Some(("u-a/src/lib.rs", 1))
        );
        clean(&[b, n]);
    }

    #[test]
    fn copies_in_one_file_are_compared_by_how_many_the_file_held() {
        let two = format!("{}\n{}", body("run", 0), body("again", 0));
        let three = format!("{two}\n{}", body("third", 0));
        for (before, after, want) in [
            (&two, &two, 0),
            (&two, &three, 1),
            (&body("a", 0), &three, 2),
        ] {
            let (b, n) = (scratch(), scratch());
            put(&b, "u-a/src/lib.rs", before);
            put(&n, "u-a/src/lib.rs", after);
            let r = run(&b, &n);
            assert_eq!(r.of(DKind::Duplicated).len(), want, "{want}");
            assert_eq!(r.decisions(), want);
            clean(&[b, n]);
        }
    }

    #[test]
    fn a_second_copy_in_the_same_file_and_one_in_another_file_both_count() {
        let (b, n) = (scratch(), scratch());
        put(&b, "u-a/src/lib.rs", &body("run", 0));
        put(
            &n,
            "u-a/src/lib.rs",
            &format!("{}\n{}", body("run", 0), body("again", 0)),
        );
        put(&n, "u-a/src/two.rs", &body("more", 0));
        let r = run(&b, &n);
        assert_eq!((r.of(DKind::Duplicated).len(), r.decisions()), (2, 2));
        clean(&[b, n]);
    }

    #[test]
    fn two_new_identical_functions_in_one_file_are_still_one_decision() {
        let (b, n) = (scratch(), scratch());
        put(
            &n,
            "u-a/src/lib.rs",
            &format!("{}\n{}", body("run", 0), body("again", 0)),
        );
        let r = run(&b, &n);
        assert_eq!(
            (r.of(DKind::Duplicated).len(), r.decisions(), r.ordinary),
            (1, 1, 1)
        );
        clean(&[b, n]);
    }

    #[test]
    fn a_change_in_the_unsafe_not_classified_count_of_a_unit_is_a_decision() {
        let mac = "macro_rules! m { ($n:ident) => { pub unsafe fn $n() {} } }\n";
        let (b, n, n2) = (scratch(), scratch(), scratch());
        put(&b, "u-a/src/lib.rs", "pub fn a() {}\n");
        put(&n, "u-a/src/lib.rs", &format!("pub fn a() {{}}\n{mac}"));
        put(&n2, "u-a/src/lib.rs", "pub fn a() {}\npub fn b() {}\n");
        let r = run(&b, &n);
        assert_eq!((r.unclassified_changed, r.decisions()), (1, 1));
        // the count goes back down: still a change a person sees
        let back = run(&n, &b);
        assert_eq!((back.unclassified_changed, back.decisions()), (1, 1));
        // the same count on both sides, and no macro at all, are no change
        assert_eq!(run(&n, &n).unclassified_changed, 0);
        assert_eq!(run(&b, &n2).unclassified_changed, 0);
        clean(&[b, n, n2]);
    }
}

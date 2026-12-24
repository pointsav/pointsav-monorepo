// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! The cross-unit copy report: functions whose bodies are identical in two or more units.
//!
//! Twins are computed inside one tree, between different top-level units. A function shorter than
//! `min_lines` is not a copy worth a row. A clone's own copy of a unit is never a copy, because
//! the tree scan skips a nested clone and compares only different units. Exact copies only in
//! this slice; near copies are a later slice.

use crate::items::Kind;
use crate::treescan::TreeScan;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy)]
pub struct Opts {
    pub min_lines: usize,
    pub include_tests: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Self {
            min_lines: 10,
            include_tests: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub unit: String,
    pub path: String,
    pub name: String,
    pub line: usize,
    /// The body fingerprint (identical for exact copies).
    pub fp: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub lines: usize,
    pub members: Vec<Member>,
}

impl Group {
    #[must_use]
    pub fn units(&self) -> BTreeSet<&str> {
        self.members.iter().map(|m| m.unit.as_str()).collect()
    }
}

/// Groups of identical functions found in at least two different units, largest first.
#[must_use]
pub fn groups(t: &TreeScan, o: Opts) -> Vec<Group> {
    let mut by: BTreeMap<(String, usize), Group> = BTreeMap::new();
    for f in &t.files {
        for i in &f.scan.items {
            if i.kind != Kind::Fn || i.lines() < o.min_lines || (i.test && !o.include_tests) {
                continue;
            }
            let g = by
                .entry((i.fp.clone(), i.norm_len))
                .or_insert_with(|| Group {
                    lines: i.lines(),
                    members: vec![],
                });
            g.members.push(Member {
                unit: f.unit.clone(),
                path: f.path.clone(),
                name: i.name.clone(),
                line: i.line,
                fp: i.fp.clone(),
            });
        }
    }
    let mut v: Vec<Group> = by.into_values().filter(|g| g.units().len() >= 2).collect();
    v.sort_by(|a, b| {
        b.members
            .len()
            .cmp(&a.members.len())
            .then(b.lines.cmp(&a.lines))
    });
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::treescan::{
        scan_tree,
        tests_support::{put, scratch},
    };
    use tool_precedent_core::tree::Root;

    use std::fmt::Write;

    fn body(n: usize, tail: &str) -> String {
        let mut s = String::from("pub fn f(x: u32) -> u32 {\n    let mut t = x;\n");
        for k in 0..n {
            let _ = writeln!(s, "    t += {k};");
        }
        let _ = write!(s, "    t{tail}\n}}\n");
        s
    }

    #[test]
    fn exact_twins_between_units_are_grouped_and_the_rest_are_not() {
        let d = scratch();
        put(&d, "u-a/src/lib.rs", &body(12, ""));
        put(
            &d,
            "u-b/src/other.rs",
            &body(12, "").replace("fn f(", "fn renamed("),
        );
        put(&d, "u-c/src/lib.rs", &body(12, " + 1"));
        put(&d, "u-d/src/lib.rs", &body(3, ""));
        put(&d, "u-e/src/lib.rs", &body(3, ""));
        let t = scan_tree(&Root::new(&d).unwrap()).unwrap();
        let g = groups(&t, Opts::default());
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].members.len(), 2);
        assert_eq!(g[0].units().into_iter().collect::<Vec<_>>(), ["u-a", "u-b"]);
        let short = groups(
            &t,
            Opts {
                min_lines: 3,
                include_tests: false,
            },
        );
        assert_eq!(short.len(), 2);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn two_copies_inside_one_unit_are_not_a_cross_unit_copy() {
        let d = scratch();
        put(&d, "u-a/src/one.rs", &body(12, ""));
        put(&d, "u-a/src/two.rs", &body(12, ""));
        let t = scan_tree(&Root::new(&d).unwrap()).unwrap();
        assert!(groups(&t, Opts::default()).is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn test_functions_count_only_when_asked() {
        let d = scratch();
        let t = format!("#[cfg(test)]\nmod m {{\n{}}}\n", body(12, ""));
        put(&d, "u-a/src/lib.rs", &t);
        put(&d, "u-b/src/lib.rs", &t);
        let s = scan_tree(&Root::new(&d).unwrap()).unwrap();
        assert!(groups(&s, Opts::default()).is_empty());
        assert_eq!(
            groups(
                &s,
                Opts {
                    min_lines: 10,
                    include_tests: true
                }
            )
            .len(),
            1
        );
        let _ = std::fs::remove_dir_all(d);
    }
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! Rows: the records a person approves. One small file per row, beside the unit it concerns, in
//! `<unit>/precedent/code/<id>.row`: `key: value` lines, one token each, in a fixed order, in the
//! form Command's promotion gate (`conventions/precedent-row-schema.yaml`) checks.
//!
//! A row holds ids, fingerprints, a rule number, a count, a decision reference, initials and a
//! date, and nothing else: no function name, no path, no reason. Files are created and never overwritten.
//! A row is a record that matches the code and arrived by a commit a person was shown. It is not
//! a signature: a file written by hand passes the same shape check, and the tool cannot tell.

use crate::review::{DKind, Review};
use crate::sha256::sha256_hex;
use std::collections::BTreeMap;
use std::fmt::Write;
use tool_precedent_core::tree::Root;
use tool_precedent_core::walk::{walk, Opts};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RowKind {
    /// An item that was drawn (copied) from another place.
    Draw,
    /// An item that moved here from another place.
    Move,
    /// An approved `unsafe` block or rule deviation.
    Allow,
}

impl RowKind {
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            RowKind::Draw => "copy",
            RowKind::Move => "move",
            RowKind::Allow => "unsafe",
        }
    }

    fn from_word(w: &str) -> Option<Self> {
        [RowKind::Draw, RowKind::Move, RowKind::Allow]
            .into_iter()
            .find(|k| k.word() == w)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The unit whose folder holds the row (not a field of the file).
    pub unit: String,
    pub kind: RowKind,
    pub item_fp: String,
    pub from_unit: String,
    pub from_fp: String,
    /// 0 when the row has no rule.
    pub rule: u8,
    pub n: usize,
    pub decision: String,
    pub initials: String,
    pub date: String,
}

/// What a person supplies for one commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meta {
    pub decision: String,
    pub initials: String,
    pub date: String,
    pub rule: Option<u8>,
}

impl Row {
    /// The id: the first 16 hex of sha256 over `kind|unit|item|from_unit|twin|rule|count`, an absent
    /// field counting as empty. This is the recipe Command's gate recomputes
    /// (`conventions/precedent-row-schema.yaml`, `id_recipe`); decision, initials and date are not in it.
    #[must_use]
    pub fn id(&self) -> String {
        let rule = if self.rule == 0 {
            String::new()
        } else {
            self.rule.to_string()
        };
        let text = format!(
            "{}|{}|{}|{}|{}|{}|{}",
            self.kind.word(),
            self.unit,
            self.item_fp,
            self.from_unit,
            self.from_fp,
            rule,
            self.n
        );
        sha256_hex(text.as_bytes()).chars().take(16).collect()
    }

    #[must_use]
    pub fn file_name(&self) -> String {
        format!("{}.row", self.id())
    }

    /// The folder the row belongs in, relative to the root.
    #[must_use]
    pub fn folder(&self) -> String {
        format!("{}/precedent/code", self.unit)
    }

    /// The file text: `key: value` lines in a fixed order; a field with no value has no line.
    #[must_use]
    pub fn render(&self) -> String {
        let rule = if self.rule == 0 {
            String::new()
        } else {
            self.rule.to_string()
        };
        let lines = [
            ("id", self.id()),
            ("kind", self.kind.word().to_string()),
            ("unit", self.unit.clone()),
            ("item", self.item_fp.clone()),
            ("twin", self.from_fp.clone()),
            ("from_unit", self.from_unit.clone()),
            ("rule", rule),
            ("count", self.n.to_string()),
            ("decision_ref", self.decision.clone()),
            ("approved_by", self.initials.clone()),
            ("date", self.date.clone()),
        ];
        let mut out = String::new();
        for (k, v) in lines.iter().filter(|(_, v)| !v.is_empty()) {
            let _ = writeln!(out, "{k}: {v}");
        }
        out
    }

    /// Does `self` already cover `want`? Same item and source, and a count at least as high.
    #[must_use]
    pub fn covers(&self, want: &Row) -> bool {
        self.unit == want.unit
            && self.kind == want.kind
            && self.item_fp == want.item_fp
            && self.from_unit == want.from_unit
            && self.from_fp == want.from_fp
            && self.n >= want.n
    }
}

fn is_fp(s: &str) -> bool {
    s.len() == 16
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// A unit name as the gate wants it: `[a-z0-9][a-z0-9-]{2,63}`.
fn is_unit(s: &str) -> bool {
    let b = s.as_bytes();
    (3..=64).contains(&b.len())
        && b.first()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// A decision reference: lower-case hex, 12 to 24 characters. Opaque; never a file name.
#[must_use]
pub fn is_decision(s: &str) -> bool {
    (12..=24).contains(&s.len())
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

#[must_use]
pub fn is_initials(s: &str) -> bool {
    (2..=3).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_uppercase())
}

#[must_use]
pub fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, &c)| {
            if i == 4 || i == 7 {
                c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
}

fn fits_kind(kind: RowKind, from_unit: &str, from_fp: &str, rule: u8) -> bool {
    match kind {
        RowKind::Draw => is_unit(from_unit) && is_fp(from_fp) && rule == 0,
        RowKind::Move => is_unit(from_unit) && from_fp.is_empty() && rule == 0,
        RowKind::Allow => from_unit.is_empty() && from_fp.is_empty() && (1..=12).contains(&rule),
    }
}

/// Parse and check one row file. `unit` is the folder it was found in.
///
/// The text must be exactly what [`Row::render`] gives for the row it describes: same keys, same
/// order, no extra line, and an `id` that matches the content.
///
/// # Errors
/// The text is not exactly one well-formed row.
pub fn parse(unit: &str, text: &str) -> Result<Row, String> {
    let mut m: BTreeMap<&str, &str> = BTreeMap::new();
    for line in text.lines() {
        let (k, v) = line.split_once(": ").ok_or("a line is not `key: value`")?;
        if m.insert(k, v).is_some() {
            return Err(format!("{k} given twice"));
        }
    }
    let get = |k: &str| m.get(k).copied().unwrap_or_default();
    let kind = RowKind::from_word(get("kind")).ok_or("unknown kind")?;
    let n: usize = get("count").parse().map_err(|_| "count is not a number")?;
    let rule: u8 = if get("rule").is_empty() {
        0
    } else {
        get("rule").parse().map_err(|_| "rule is not a number")?
    };
    let row = Row {
        unit: get("unit").to_string(),
        kind,
        item_fp: get("item").into(),
        from_unit: get("from_unit").into(),
        from_fp: get("twin").into(),
        rule,
        n,
        decision: get("decision_ref").into(),
        initials: get("approved_by").into(),
        date: get("date").into(),
    };
    let valid = is_unit(unit)
        && row.unit == unit
        && is_fp(&row.item_fp)
        && (1..=999_999).contains(&n)
        && fits_kind(kind, &row.from_unit, &row.from_fp, rule)
        && is_decision(&row.decision)
        && is_initials(&row.initials)
        && is_date(&row.date);
    if !valid {
        return Err("a field has the wrong shape".into());
    }
    if row.render() != text {
        return Err("not in the exact form of a row (keys, order, id)".into());
    }
    Ok(row)
}

/// Turn the decisions of a review into rows, one per identity, sorted by file name.
///
/// # Errors
/// An `unsafe` item (block, fn, impl, trait, extern block or attribute) was added and no rule
/// number was given.
pub fn from_review(r: &Review, m: &Meta) -> Result<Vec<Row>, String> {
    let mut by: BTreeMap<String, Row> = BTreeMap::new();
    for d in &r.decisions {
        let (kind, from_unit, from_fp, rule) = match d.kind {
            DKind::Moved => (
                RowKind::Move,
                d.from.as_ref().map(|p| p.0.clone()),
                String::new(),
                0,
            ),
            DKind::Copied | DKind::Duplicated | DKind::Near => (
                RowKind::Draw,
                d.from.as_ref().map(|p| p.0.clone()),
                d.from_fp.clone(),
                0,
            ),
            DKind::UnsafeAdded(_) => {
                let rule = m
                    .rule
                    .ok_or("an unsafe item was added: give --rule N (1 to 12)")?;
                (RowKind::Allow, Some(String::new()), String::new(), rule)
            }
        };
        let row = Row {
            unit: d.to.0.clone(),
            kind,
            item_fp: d.fp.clone(),
            from_unit: from_unit.unwrap_or_default(),
            from_fp,
            rule,
            n: d.count,
            decision: m.decision.clone(),
            initials: m.initials.clone(),
            date: m.date.clone(),
        };
        by.entry(format!("{}/{}", row.unit, row.file_name()))
            .or_insert(row);
    }
    Ok(by.into_values().collect())
}

#[derive(Debug, Default)]
pub struct Loaded {
    pub rows: Vec<Row>,
    /// Root-relative paths of row files that failed the shape check or whose name does not match.
    pub bad: Vec<String>,
}

fn is_row_path(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    parts.len() >= 4 && parts[parts.len() - 2] == "code" && parts[parts.len() - 3] == "precedent"
}

/// Read every row file under `root`.
///
/// # Errors
/// The walk failed.
pub fn load(root: &Root) -> Result<Loaded, String> {
    let w = walk(
        root,
        "",
        &Opts {
            exts: &["row"],
            keep: &[],
        },
    )
    .map_err(|e| e.to_string())?;
    let mut out = Loaded::default();
    for path in w.files.into_iter().filter(|p| is_row_path(p)) {
        let unit = path.split('/').next().unwrap_or_default();
        let name = path.rsplit('/').next().unwrap_or_default();
        match root
            .read(&path)
            .map_err(|e| e.to_string())
            .and_then(|(t, _)| parse(unit, &t))
        {
            Ok(r) if r.file_name() == name => out.rows.push(r),
            _ => out.bad.push(path),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(kind: RowKind) -> Row {
        let (from_unit, from_fp, rule) = match kind {
            RowKind::Draw => ("u-src", "00000000000000aa", 0),
            RowKind::Move => ("u-src", "", 0),
            RowKind::Allow => ("", "", 2),
        };
        Row {
            unit: "u-a".into(),
            kind,
            item_fp: "0123456789abcdef".into(),
            from_unit: from_unit.into(),
            from_fp: from_fp.into(),
            rule,
            n: 1,
            decision: "00000000d0412".into(),
            initials: "JW".into(),
            date: "2026-12-01".into(),
        }
    }

    #[test]
    fn every_kind_round_trips_and_the_name_follows_the_content() {
        for k in [RowKind::Draw, RowKind::Move, RowKind::Allow] {
            let r = row(k);
            assert_eq!(parse("u-a", &r.render()).unwrap(), r);
            assert_eq!(r.file_name(), format!("{}.row", r.id()));
        }
    }

    #[test]
    fn id_ignores_decision_initials_and_date_but_not_the_count() {
        let a = row(RowKind::Draw);
        let mut b = a.clone();
        b.decision = "00000000d9999".into();
        b.initials = "PW".into();
        b.date = "2027-01-01".into();
        assert_eq!(a.id(), b.id());
        b.n = 2;
        assert_ne!(a.id(), b.id());
        assert!(b.covers(&a) && !a.covers(&b));
    }

    #[test]
    fn malformed_rows_are_refused() {
        let good = row(RowKind::Draw).render();
        for bad in [
            good.replace("JW", "jw"),
            good.replace("2026-12-01", "2026-1-1"),
            good.replace("00000000d0412", "D 0412"),
            good.replace("0123456789abcdef", "0123"),
            good.replace("u-src", "U SRC"),
            format!("{good}date: 2026-12-01\n"),
            good.replace("kind: copy", "kind: mystery"),
            good.replace("id: ", "id: 0"),
            good.replace("kind: copy\nunit: u-a\n", "unit: u-a\nkind: copy\n"),
            good.replace("count: 1", "count: 01"),
            good.replace("kind: copy\n", ""),
            row(RowKind::Allow).render().replace("rule: 2", "rule: 13"),
        ] {
            assert!(parse("u-a", &bad).is_err(), "{bad}");
        }
        assert!(parse("U A", &good).is_err());
        assert!(parse("u-b", &good).is_err());
    }

    #[test]
    fn ids_match_the_worked_examples_command_published() {
        let copy = Row {
            unit: "dest-unit".into(),
            kind: RowKind::Draw,
            item_fp: "aaaaaaaaaaaaaaaa".into(),
            from_unit: "src-unit".into(),
            from_fp: "bbbbbbbbbbbbbbbb".into(),
            rule: 0,
            n: 1,
            decision: "00000000d0412".into(),
            initials: "JW".into(),
            date: "2026-12-02".into(),
        };
        assert_eq!(copy.id(), "785d1d57b2db1e15");
        let allow = Row {
            kind: RowKind::Allow,
            item_fp: "dddddddddddddddd".into(),
            from_unit: String::new(),
            from_fp: String::new(),
            rule: 3,
            ..copy
        };
        assert_eq!(allow.id(), "748e606ca1a5d246");
    }

    #[test]
    fn a_row_fits_command_gate_shape() {
        for k in [RowKind::Draw, RowKind::Move, RowKind::Allow] {
            let t = row(k).render();
            assert!(t.len() <= 2048 && t.lines().count() <= 20 && t.is_ascii());
            for l in t.lines() {
                let (key, v) = l.split_once(": ").unwrap();
                assert!((2..=24).contains(&key.len()));
                assert!(v
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)));
            }
        }
    }
}

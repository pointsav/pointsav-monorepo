// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Criteria for `SUMIF`, `SUMIFS` and `COUNTIF`: Excel's operator prefixes and wildcards.

use crate::eval::{fold, text_number, Flow, Fr};
use crate::grid::Work;
use crate::num::Num;
use crate::{ErrorKind, Value};
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cmp {
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
}

impl Cmp {
    fn holds(self, o: Ordering) -> bool {
        match self {
            Cmp::Eq => o == Ordering::Equal,
            Cmp::Ne => o != Ordering::Equal,
            Cmp::Lt => o == Ordering::Less,
            Cmp::Gt => o == Ordering::Greater,
            Cmp::Le => o != Ordering::Greater,
            Cmp::Ge => o != Ordering::Less,
        }
    }
}

/// One element of a wildcard pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pat {
    Lit(char),
    Any,
    Star,
}

/// A compiled criterion.
#[derive(Debug)]
pub(crate) enum Criterion {
    Number(Cmp, Num),
    Bool(Cmp, bool),
    Text(Cmp, Vec<Pat>, String),
    /// `""` matches empty cells and empty text; `"="` empty cells only.
    Blank {
        text_too: bool,
    },
    /// `"<>"`: every cell that is not empty.
    NotBlank,
}

/// Split a leading comparison operator off `s`.
fn split_op(s: &str) -> (Cmp, &str) {
    for (p, c) in [
        (">=", Cmp::Ge),
        ("<=", Cmp::Le),
        ("<>", Cmp::Ne),
        (">", Cmp::Gt),
        ("<", Cmp::Lt),
        ("=", Cmp::Eq),
    ] {
        if let Some(rest) = s.strip_prefix(p) {
            return (c, rest);
        }
    }
    (Cmp::Eq, s)
}

fn pattern(text: &str) -> Vec<Pat> {
    let mut out = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '*' => Pat::Star,
            '?' => Pat::Any,
            '~' => Pat::Lit(fold(chars.next().unwrap_or('~'))),
            other => Pat::Lit(fold(other)),
        });
    }
    out
}

/// Does `pat` match all of `text` (case-insensitively)? Greedy two-pointer with one backtrack
/// point; at most `pattern length * text length` steps, which the caller charges.
fn wildcard(pat: &[Pat], text: &[char]) -> bool {
    let (mut p, mut t) = (0_usize, 0_usize);
    let mut back: Option<(usize, usize)> = None;
    while t < text.len() {
        let step = match pat.get(p) {
            Some(Pat::Star) => {
                back = Some((p, t));
                p = p.saturating_add(1);
                true
            }
            Some(Pat::Any) => {
                p = p.saturating_add(1);
                t = t.saturating_add(1);
                true
            }
            Some(Pat::Lit(c)) if text.get(t) == Some(c) => {
                p = p.saturating_add(1);
                t = t.saturating_add(1);
                true
            }
            _ => false,
        };
        if !step {
            let Some((bp, bt)) = back else {
                return false;
            };
            back = Some((bp, bt.saturating_add(1)));
            p = bp.saturating_add(1);
            t = bt.saturating_add(1);
        }
    }
    pat.iter().skip(p).all(|x| *x == Pat::Star)
}

impl Criterion {
    /// Compile the criteria argument's value.
    pub(crate) fn new(v: &Value) -> Fr<Criterion> {
        match v {
            Value::Number(n) => Ok(Criterion::Number(Cmp::Eq, *n)),
            Value::Bool(b) => Ok(Criterion::Bool(Cmp::Eq, *b)),
            Value::Empty => Ok(Criterion::Number(Cmp::Eq, Num::ZERO)),
            Value::Error(k) => Err(Flow::Err(*k)),
            Value::Text(t) => Criterion::from_text(t),
        }
    }

    fn from_text(t: &str) -> Fr<Criterion> {
        let (op, rest) = split_op(t);
        if rest.is_empty() {
            return Ok(match (op, t.is_empty()) {
                (Cmp::Eq, true) => Criterion::Blank { text_too: true },
                (Cmp::Eq, false) => Criterion::Blank { text_too: false },
                (Cmp::Ne, _) => Criterion::NotBlank,
                _ => Criterion::Text(op, Vec::new(), String::new()),
            });
        }
        if let Some(n) = Num::parse(rest)? {
            return Ok(Criterion::Number(op, n));
        }
        let up = rest.to_ascii_uppercase();
        if (up == "TRUE" || up == "FALSE") && matches!(op, Cmp::Eq | Cmp::Ne) {
            return Ok(Criterion::Bool(op, up == "TRUE"));
        }
        let folded: String = rest.chars().map(fold).collect();
        Ok(Criterion::Text(op, pattern(rest), folded))
    }

    /// Does the cell (`None` or `Value::Empty` for an empty one) satisfy the criterion? The
    /// second item is the work to charge for the test.
    pub(crate) fn matches(&self, cell: Option<&Value>, work: &mut Work) -> Fr<bool> {
        let cell = cell.filter(|v| !matches!(v, Value::Empty));
        let hit = match self {
            Criterion::Number(op, n) => number_match(*op, n, cell, work)?,
            Criterion::Bool(op, b) => {
                let eq = matches!(cell, Some(Value::Bool(x)) if x == b);
                if *op == Cmp::Ne {
                    !eq
                } else {
                    eq
                }
            }
            Criterion::Blank { text_too } => match cell {
                None => true,
                Some(Value::Text(t)) => *text_too && t.is_empty(),
                Some(_) => false,
            },
            Criterion::NotBlank => cell.is_some(),
            Criterion::Text(op, pat, folded) => text_match(*op, pat, folded, cell, work)?,
        };
        Ok(hit)
    }

    /// Does an empty cell satisfy it? (`COUNTIF` counts the empty cells of a range in bulk.)
    pub(crate) fn matches_empty(&self) -> bool {
        let mut scratch = Work::new(u64::MAX);
        self.matches(None, &mut scratch).unwrap_or(false)
    }
}

fn number_match(op: Cmp, n: &Num, cell: Option<&Value>, work: &mut Work) -> Fr<bool> {
    if let Some(v @ Value::Text(_)) = cell {
        work.charge(crate::eval::text_cost(v))?;
    }
    Ok(match cell {
        Some(Value::Number(x)) => op.holds(x.cmp_value(n)),
        // Text that reads as a number equals a numeric criterion (COUNTIF("5") counts text "5").
        Some(Value::Text(t)) if op == Cmp::Eq => text_number(t)?.is_some_and(|x| x == *n),
        Some(Value::Text(t)) if op == Cmp::Ne => !text_number(t)?.is_some_and(|x| x == *n),
        // `<>5` also counts empty cells, text and booleans.
        _ => op == Cmp::Ne,
    })
}

fn text_match(
    op: Cmp,
    pat: &[Pat],
    folded: &str,
    cell: Option<&Value>,
    work: &mut Work,
) -> Fr<bool> {
    let Some(Value::Text(t)) = cell else {
        return Ok(op == Cmp::Ne);
    };
    let chars: Vec<char> = t.chars().map(fold).collect();
    let cost = u64::try_from(chars.len().saturating_mul(pat.len().max(1))).unwrap_or(u64::MAX);
    work.charge(cost)?;
    Ok(match op {
        Cmp::Eq => wildcard(pat, &chars),
        Cmp::Ne => !wildcard(pat, &chars),
        _ => op.holds(chars.iter().copied().cmp(folded.chars())),
    })
}

/// An Excel error value for use by callers.
pub(crate) fn value_error() -> Flow {
    Flow::Err(ErrorKind::Value)
}

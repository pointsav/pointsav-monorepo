// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Dependency-ordered evaluation of formula cells and the cached-value verifier.

use crate::eval::{Ctx, Flow, Key, Memo};
use crate::grid::{cell_value, Grid, Work};
use crate::num::{Num, EXCEL_DIGITS};
use crate::parse::{cell_of, parse, Ast, Node, Scope};
use crate::{CalcError, CalcLimits, Value};
use std::collections::{BTreeMap, BTreeSet};
use tool_folio_ir::{Body, CellValue, Document, Sheet};

/// A formula whose cached value is not what evaluating its text gives.
#[derive(Clone, Debug, PartialEq)]
pub struct Mismatch {
    /// Sheet name.
    pub sheet: String,
    /// Cell address in A1 style.
    pub cell: String,
    /// The formula text.
    pub formula: String,
    /// The cached value stored with the cell.
    pub cached: CellValue,
    /// The evaluation: a value, or why none could be computed (a hard error means the cached
    /// value could not be confirmed, not that it is wrong).
    pub evaluated: Result<Value, CalcError>,
    /// The evaluation lost digits (see `Num::inexact`).
    pub inexact: bool,
    /// The rule the numbers were compared by; [`Comparison::Exact`] when the result is not a
    /// number.
    pub comparison: Comparison,
}

/// The sheets of a workbook document, or `None` for a flow document.
#[must_use]
pub fn workbook_sheets(doc: &Document) -> Option<&[Sheet]> {
    match &doc.body {
        Body::Workbook(s) => Some(s),
        Body::Flow(_) => None,
    }
}

/// A1-style address of 0-based `(row, col)`.
fn address(row: u32, col: u32) -> String {
    let mut letters = Vec::new();
    let mut n = col.saturating_add(1);
    while n > 0 {
        let rem = n.saturating_sub(1).checked_rem(26).unwrap_or(0);
        letters.push(char::from(
            b'A'.saturating_add(u8::try_from(rem).unwrap_or(0)),
        ));
        n = n.saturating_sub(1).checked_div(26).unwrap_or(0);
    }
    letters.reverse();
    let mut s: String = letters.into_iter().collect();
    s.push_str(&row.saturating_add(1).to_string());
    s
}

struct Frame {
    key: Key,
    ast: Ast,
    deps: Vec<Key>,
    next: usize,
}

struct Engine<'a> {
    sheets: &'a [Sheet],
    limits: &'a CalcLimits,
    grid: Grid<'a>,
    formulas: BTreeMap<Key, &'a str>,
    memo: Memo,
    work: Work,
}

impl<'a> Engine<'a> {
    fn new(sheets: &'a [Sheet], limits: &'a CalcLimits) -> Result<Self, CalcError> {
        let mut work = Work::new(limits.max_work);
        let grid = Grid::build(sheets, &mut work)?;
        let mut formulas = BTreeMap::new();
        for (si, s) in sheets.iter().enumerate() {
            for f in &s.formulas {
                formulas
                    .entry((si, f.row, f.col))
                    .or_insert(f.text.as_str());
            }
        }
        Ok(Engine {
            sheets,
            limits,
            grid,
            formulas,
            memo: BTreeMap::new(),
            work,
        })
    }

    fn name_of(&self, key: Key) -> String {
        let sheet = self.sheets.get(key.0).map_or("?", |s| s.name.as_str());
        format!("{sheet}!{}", address(key.1, key.2))
    }

    /// Formula cells a tree reads, found from its references alone.
    fn dependencies(&mut self, ast: &Ast) -> Result<Vec<Key>, CalcError> {
        let mut deps = Vec::new();
        for node in &ast.nodes {
            let Node::Area(a) = node else { continue };
            if a.single() {
                let k = (a.sheet, a.r1, a.c1);
                if self.formulas.contains_key(&k) {
                    deps.push(k);
                }
            } else if a.cells() <= self.limits.max_range_area {
                let cells = self
                    .grid
                    .collect(a, &mut self.work, self.limits.max_range_cells)?;
                for (r, c, _) in cells {
                    let k = (a.sheet, r, c);
                    if self.formulas.contains_key(&k) {
                        deps.push(k);
                    }
                }
            }
        }
        Ok(deps)
    }

    fn open(&mut self, key: Key) -> Result<Frame, CalcError> {
        let text = self.formulas.get(&key).copied().ok_or(CalcError::NoCell)?;
        self.work
            .charge(u64::try_from(text.len()).unwrap_or(u64::MAX))?;
        let scope = Scope {
            sheets: self.sheets,
            current: key.0,
        };
        let ast = parse(text, &scope, self.limits)?;
        self.work
            .charge(u64::try_from(ast.nodes.len()).unwrap_or(u64::MAX))?;
        let deps = self.dependencies(&ast)?;
        Ok(Frame {
            key,
            ast,
            deps,
            next: 0,
        })
    }

    fn run(&mut self, f: &Frame) -> Result<Value, CalcError> {
        let mut ctx = Ctx {
            grid: &self.grid,
            memo: &self.memo,
            work: &mut self.work,
            limits: self.limits,
        };
        match ctx.eval(&f.ast, f.ast.root) {
            Ok(Value::Empty) => Ok(Value::Number(Num::ZERO)),
            Ok(v) => Ok(v),
            Err(Flow::Err(k)) => Ok(Value::Error(k)),
            Err(Flow::Calc(e)) => Err(e),
        }
    }

    /// Evaluate `root` and every formula cell it depends on, with an explicit stack: a chain of
    /// cells is no deeper than the heap allows. Cells on a cycle get [`CalcError::Circular`].
    fn ensure(&mut self, root: Key) {
        if self.memo.contains_key(&root) {
            return;
        }
        let mut stack: Vec<Frame> = Vec::new();
        let mut on_stack: BTreeMap<Key, usize> = BTreeMap::new();
        let mut cyclic: BTreeSet<Key> = BTreeSet::new();
        self.push_frame(root, &mut stack, &mut on_stack);
        while let Some(top) = stack.last_mut() {
            let Some(dep) = top.deps.get(top.next).copied() else {
                let Some(frame) = stack.pop() else { break };
                on_stack.remove(&frame.key);
                let result = if cyclic.contains(&frame.key) {
                    Err(CalcError::Circular(self.name_of(frame.key)))
                } else {
                    self.run(&frame)
                };
                self.memo.insert(frame.key, result);
                continue;
            };
            top.next = top.next.saturating_add(1);
            if self.memo.contains_key(&dep) {
                continue;
            }
            if let Some(pos) = on_stack.get(&dep).copied() {
                for fr in stack.iter().skip(pos) {
                    cyclic.insert(fr.key);
                }
                continue;
            }
            self.push_frame(dep, &mut stack, &mut on_stack);
        }
    }

    fn push_frame(
        &mut self,
        key: Key,
        stack: &mut Vec<Frame>,
        on_stack: &mut BTreeMap<Key, usize>,
    ) {
        match self.open(key) {
            Ok(frame) => {
                on_stack.insert(key, stack.len());
                stack.push(frame);
            }
            Err(e) => {
                self.memo.insert(key, Err(e));
            }
        }
    }
}

fn sheet_position(sheets: &[Sheet], name: &str) -> Option<usize> {
    let want = name.to_lowercase();
    sheets.iter().position(|s| s.name.to_lowercase() == want)
}

/// Evaluate one cell of a sheet: its formula if it has one, else the value it stores.
///
/// `cell` is an A1-style address (`B3`, `$B$3`). Every formula the cell depends on is evaluated
/// too, within `limits`.
///
/// # Errors
/// [`CalcError::NoCell`] for an unknown sheet or a bad address; otherwise the evaluation's error.
pub fn evaluate(
    sheets: &[Sheet],
    sheet: &str,
    cell: &str,
    limits: &CalcLimits,
) -> Result<Value, CalcError> {
    let si = sheet_position(sheets, sheet).ok_or(CalcError::NoCell)?;
    let (row, col) = cell_of(cell).ok_or(CalcError::NoCell)?;
    let mut e = Engine::new(sheets, limits)?;
    let key = (si, row, col);
    if !e.formulas.contains_key(&key) {
        return e
            .grid
            .get(si, row, col)
            .map_or(Ok(Value::Empty), cell_value);
    }
    e.ensure(key);
    e.memo.get(&key).cloned().unwrap_or(Err(CalcError::NoCell))
}

/// Evaluate formula text (no leading `=`) as if it sat in a cell of `sheet`, over the other
/// cells of the workbook. Text the validator would refuse (a quoted sheet name, say) is
/// accepted if it parses.
///
/// # Errors
/// The evaluation's error; [`CalcError::NoCell`] for an unknown sheet.
pub fn evaluate_formula(
    sheets: &[Sheet],
    sheet: &str,
    formula: &str,
    limits: &CalcLimits,
) -> Result<Value, CalcError> {
    let si = sheet_position(sheets, sheet).ok_or(CalcError::NoCell)?;
    let mut e = Engine::new(sheets, limits)?;
    // A row past the grid is unreachable from any reference.
    let key = (si, u32::MAX, u32::MAX);
    e.formulas.insert(key, formula);
    e.ensure(key);
    e.memo.get(&key).cloned().unwrap_or(Err(CalcError::NoCell))
}

/// How a cached number was compared with the evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comparison {
    /// Digit for digit: tolerance 0 (an exact result against a short cached decimal or integer).
    Exact,
    /// At 15 significant digits: the evaluation lost digits, or the cache is a decimal written
    /// with more than 15 significant digits (the 17-digit form of an Excel double, such as
    /// `0.30000000000000004`).
    FifteenDigits,
}

/// Significant digits of a cached decimal text, and whether it has a fractional part.
fn cached_shape(text: &str) -> (usize, bool) {
    let body = text.strip_prefix('-').unwrap_or(text);
    let fractional = body.contains('.');
    let sig = body
        .bytes()
        .filter(u8::is_ascii_digit)
        .skip_while(|b| *b == b'0')
        .count();
    (sig, fractional)
}

/// The rule that applies to a cached number against an evaluated one.
fn comparison(cached: &CellValue, n: &Num) -> Comparison {
    let long = matches!(cached, CellValue::Number(t) if {
        let (sig, fractional) = cached_shape(t);
        fractional && sig > EXCEL_DIGITS as usize
    });
    if n.inexact() || long {
        Comparison::FifteenDigits
    } else {
        Comparison::Exact
    }
}

/// Does the cached value equal the evaluation?
fn agrees(cached: &CellValue, v: &Value) -> bool {
    match (v, cached) {
        (Value::Number(n), CellValue::Number(_) | CellValue::Date(_)) => {
            let Ok(Value::Number(c)) = cell_value(cached) else {
                return false;
            };
            match comparison(cached, n) {
                Comparison::FifteenDigits => c.to_excel_precision() == n.to_excel_precision(),
                Comparison::Exact => c == *n,
            }
        }
        (Value::Text(t), CellValue::Text(c)) => t == c,
        (Value::Bool(b), CellValue::Bool(c)) => b == c,
        (Value::Error(k), CellValue::Text(c)) => c == k.code(),
        _ => false,
    }
}

/// Check every formula cell of the workbook: evaluate its text and compare with the cached
/// value. The result lists the cells that disagree, and the cells that could not be evaluated
/// (a hard error, `evaluated` is `Err`), in sheet and formula order. Empty means every cached
/// value was confirmed.
///
/// Excel error values are cached as text equal to the error code (`#DIV/0!`), because the IR has
/// no error cell.
#[must_use]
pub fn verify(sheets: &[Sheet], limits: &CalcLimits) -> Vec<Mismatch> {
    let mut out = Vec::new();
    let mut engine = Engine::new(sheets, limits);
    for (si, s) in sheets.iter().enumerate() {
        for f in &s.formulas {
            let key = (si, f.row, f.col);
            let cached = match &mut engine {
                Ok(e) => e.grid.get(si, f.row, f.col).cloned(),
                Err(_) => None,
            };
            let evaluated = match &mut engine {
                Err(err) => Err(err.clone()),
                Ok(e) if e.formulas.get(&key) != Some(&f.text.as_str()) => {
                    Err(CalcError::Syntax("two formulas on one cell"))
                }
                Ok(e) if cached.is_none() => Err(CalcError::NoCell),
                Ok(e) => {
                    e.ensure(key);
                    e.memo.get(&key).cloned().unwrap_or(Err(CalcError::NoCell))
                }
            };
            let ok = matches!((&evaluated, &cached), (Ok(v), Some(c)) if agrees(c, v));
            if ok {
                continue;
            }
            let inexact = matches!(&evaluated, Ok(Value::Number(n)) if n.inexact());
            let rule = match (&evaluated, &cached) {
                (Ok(Value::Number(n)), Some(c)) => comparison(c, n),
                _ => Comparison::Exact,
            };
            out.push(Mismatch {
                sheet: s.name.clone(),
                cell: address(f.row, f.col),
                formula: f.text.clone(),
                cached: cached.unwrap_or(CellValue::Empty),
                evaluated,
                inexact,
                comparison: rule,
            });
        }
    }
    out
}

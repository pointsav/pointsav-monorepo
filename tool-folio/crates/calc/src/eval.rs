// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Evaluation of one formula tree: operators, coercion and comparison.

use crate::grid::{cell_value, Grid, Work};
use crate::num::{Num, PowOut};
use crate::parse::{Area, Ast, Bin, Node};
use crate::{CalcError, CalcLimits, ErrorKind, Value};
use std::cmp::Ordering;
use std::collections::BTreeMap;

/// Longest text a cell holds (UTF-16 units); a longer concatenation is `#VALUE!` as in Excel.
const MAX_TEXT_UNITS: usize = 32_767;

/// A formula cell: sheet, row, column (0-based).
pub(crate) type Key = (usize, u32, u32);

/// Evaluated formula cells.
pub(crate) type Memo = BTreeMap<Key, Result<Value, CalcError>>;

/// What stops a computation: an Excel error value, which `IFERROR` can catch, or a hard error.
#[derive(Debug)]
pub(crate) enum Flow {
    Err(ErrorKind),
    Calc(CalcError),
}

impl From<CalcError> for Flow {
    fn from(e: CalcError) -> Self {
        Flow::Calc(e)
    }
}

/// Result of a step that may raise an Excel error.
pub(crate) type Fr<T> = Result<T, Flow>;

/// What a function argument is: a value, or a reference to cells.
pub(crate) enum Arg {
    Scalar(Value),
    Area(Area),
}

/// Everything evaluation reads and charges.
pub(crate) struct Ctx<'a> {
    pub grid: &'a Grid<'a>,
    pub memo: &'a Memo,
    pub work: &'a mut Work,
    pub limits: &'a CalcLimits,
}

/// Case folding used for every text comparison (one-to-one simple upper-casing).
pub(crate) fn fold(c: char) -> char {
    let mut up = c.to_uppercase();
    match (up.next(), up.next()) {
        (Some(u), None) => u,
        _ => c,
    }
}

fn fold_cmp(a: &str, b: &str) -> Ordering {
    a.chars().map(fold).cmp(b.chars().map(fold))
}

/// Text to a number the way arithmetic coerces it: surrounding spaces allowed, plain decimal or
/// exponent form. `None` when it is not a number.
pub(crate) fn text_number(t: &str) -> Fr<Option<Num>> {
    // Excel trims spaces only. A text that does not start like a number is refused before any
    // scan, so a long text costs nothing here.
    let t = t.trim_matches(' ');
    if !t.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '.' | '+' | '-')) {
        return Ok(None);
    }
    Ok(Num::parse(t)?)
}

/// Work units for handling a text value: one per 64 bytes, at least one.
pub(crate) fn text_cost(v: &Value) -> u64 {
    match v {
        Value::Text(t) => u64::try_from(t.len() / 64)
            .unwrap_or(u64::MAX)
            .saturating_add(1),
        _ => 1,
    }
}

pub(crate) fn to_num(v: &Value) -> Fr<Num> {
    match v {
        Value::Number(n) => Ok(*n),
        Value::Bool(b) => Ok(Num::from_i128(i128::from(*b))),
        Value::Empty => Ok(Num::ZERO),
        Value::Text(t) => text_number(t)?.ok_or(Flow::Err(ErrorKind::Value)),
        Value::Error(k) => Err(Flow::Err(*k)),
    }
}

pub(crate) fn to_text(v: &Value) -> Fr<String> {
    match v {
        Value::Number(n) => Ok(n.general_text()?),
        Value::Text(t) => Ok(t.clone()),
        Value::Bool(b) => Ok(if *b { "TRUE" } else { "FALSE" }.to_string()),
        Value::Empty => Ok(String::new()),
        Value::Error(k) => Err(Flow::Err(*k)),
    }
}

pub(crate) fn to_bool(v: &Value) -> Fr<bool> {
    match v {
        Value::Bool(b) => Ok(*b),
        Value::Number(n) => Ok(!n.is_zero()),
        Value::Empty => Ok(false),
        Value::Text(t) if t.eq_ignore_ascii_case("TRUE") => Ok(true),
        Value::Text(t) if t.eq_ignore_ascii_case("FALSE") => Ok(false),
        Value::Text(_) => Err(Flow::Err(ErrorKind::Value)),
        Value::Error(k) => Err(Flow::Err(*k)),
    }
}

/// Excel's order of unlike types: numbers, then text, then booleans.
fn rank(v: &Value) -> u8 {
    match v {
        Value::Number(_) | Value::Empty => 0,
        Value::Text(_) => 1,
        _ => 2,
    }
}

/// Compare two non-error values as Excel's comparison operators do.
pub(crate) fn compare(a: &Value, b: &Value) -> Ordering {
    let (a, b) = match (a, b) {
        (Value::Empty, Value::Text(_)) => (&Value::Text(String::new()), b),
        (Value::Text(_), Value::Empty) => (a, &Value::Text(String::new())),
        (Value::Empty, Value::Bool(_)) => (&Value::Bool(false), b),
        (Value::Bool(_), Value::Empty) => (a, &Value::Bool(false)),
        _ => (a, b),
    };
    match (a, b) {
        (Value::Text(x), Value::Text(y)) => fold_cmp(x, y),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        _ if rank(a) != rank(b) => rank(a).cmp(&rank(b)),
        _ => {
            let x = to_num(a).unwrap_or(Num::ZERO);
            let y = to_num(b).unwrap_or(Num::ZERO);
            x.cmp_value(&y)
        }
    }
}

impl Ctx<'_> {
    pub(crate) fn node(ast: &Ast, i: usize) -> Fr<&Node> {
        ast.nodes
            .get(i)
            .ok_or(Flow::Calc(CalcError::Syntax("dangling node")))
    }

    /// Value of one cell, from its evaluation when it holds a formula.
    pub(crate) fn read(&mut self, sheet: usize, row: u32, col: u32) -> Result<Value, CalcError> {
        let v = match self.memo.get(&(sheet, row, col)) {
            Some(r) => r.clone()?,
            None => self
                .grid
                .get(sheet, row, col)
                .map_or(Ok(Value::Empty), cell_value)?,
        };
        self.work.charge(text_cost(&v))?;
        Ok(v)
    }

    /// Every stored cell of `area` with its value (an error cell stays a value here).
    pub(crate) fn area_values(&mut self, a: &Area) -> Fr<Vec<(u32, u32, Value)>> {
        if a.cells() > self.limits.max_range_area {
            return Err(Flow::Calc(CalcError::Limit("range area")));
        }
        let cells = self
            .grid
            .collect(a, self.work, self.limits.max_range_cells)?;
        let mut out = Vec::with_capacity(cells.len());
        for (r, c, cv) in cells {
            let v = match self.memo.get(&(a.sheet, r, c)) {
                Some(m) => m.clone()?,
                None => cell_value(cv)?,
            };
            self.work.charge(text_cost(&v))?;
            out.push((r, c, v));
        }
        Ok(out)
    }

    /// Evaluate a node to a single value; an Excel error is `Err(Flow::Err)`.
    pub(crate) fn eval(&mut self, ast: &Ast, i: usize) -> Fr<Value> {
        self.work.charge(1)?;
        match Self::node(ast, i)?.clone_shallow() {
            Shallow::Value(v) => Ok(v),
            Shallow::Err(k) => Err(Flow::Err(k)),
            Shallow::Area(a) => self.scalar_area(&a),
            Shallow::Neg(x) => {
                let n = to_num(&self.eval(ast, x)?)?;
                Ok(Value::Number(n.neg()?))
            }
            Shallow::Pos(x) => self.eval(ast, x),
            Shallow::Pct(x) => {
                let n = to_num(&self.eval(ast, x)?)?;
                let q = n.div(Num::from_i128(100))?.unwrap_or(Num::ZERO);
                Ok(Value::Number(q))
            }
            Shallow::Bin => self.chain(ast, i),
            Shallow::Call(f, args) => self.call(ast, f, &args),
        }
    }

    /// A binary operator and its left spine (`a+b-c`): the spine is walked by a loop, the right
    /// operands are evaluated by recursion bounded by the tree depth.
    fn chain(&mut self, ast: &Ast, top: usize) -> Fr<Value> {
        let mut spine: Vec<(Bin, usize)> = Vec::new();
        let mut cur = top;
        while let Node::Bin(op, l, r) = Self::node(ast, cur)? {
            spine.push((*op, *r));
            cur = *l;
        }
        let mut acc = self.operand(ast, cur)?;
        for (op, r) in spine.into_iter().rev() {
            self.work.charge(1)?;
            let rv = self.operand(ast, r)?;
            acc = binary(op, &acc, &rv)?;
            self.work.charge(text_cost(&acc))?;
        }
        Ok(acc)
    }

    /// An operand: an Excel error stays a value until the operator coerces it, so the left
    /// operand's coercion error comes before the right operand's error.
    fn operand(&mut self, ast: &Ast, i: usize) -> Fr<Value> {
        match self.eval(ast, i) {
            Err(Flow::Err(k)) => Ok(Value::Error(k)),
            other => other,
        }
    }

    fn scalar_area(&mut self, a: &Area) -> Fr<Value> {
        if !a.single() {
            return Err(Flow::Err(ErrorKind::Value));
        }
        match self.read(a.sheet, a.r1, a.c1)? {
            Value::Error(k) => Err(Flow::Err(k)),
            v => Ok(v),
        }
    }

    /// A function argument: a reference stays one, anything else is evaluated. With `catch`, an
    /// Excel error becomes an error value (for `COUNT`/`COUNTA`, which do not propagate it).
    pub(crate) fn arg(&mut self, ast: &Ast, i: usize, catch: bool) -> Fr<Arg> {
        if let Node::Area(a) = Self::node(ast, i)? {
            return Ok(Arg::Area(*a));
        }
        match self.eval(ast, i) {
            Ok(v) => Ok(Arg::Scalar(v)),
            Err(Flow::Err(k)) if catch => Ok(Arg::Scalar(Value::Error(k))),
            Err(e) => Err(e),
        }
    }
}

/// A node with its children's indices copied out, so evaluation can borrow `self` mutably.
enum Shallow {
    Value(Value),
    Err(ErrorKind),
    Area(Area),
    Neg(usize),
    Pos(usize),
    Pct(usize),
    Bin,
    Call(crate::func::Func, Vec<usize>),
}

trait CloneShallow {
    fn clone_shallow(&self) -> Shallow;
}

impl CloneShallow for Node {
    fn clone_shallow(&self) -> Shallow {
        match self {
            Node::Num(n) => Shallow::Value(Value::Number(*n)),
            Node::Str(s) => Shallow::Value(Value::Text(s.clone())),
            Node::Bool(b) => Shallow::Value(Value::Bool(*b)),
            Node::Missing => Shallow::Value(Value::Empty),
            Node::Err(k) => Shallow::Err(*k),
            Node::Area(a) => Shallow::Area(*a),
            Node::Neg(x) => Shallow::Neg(*x),
            Node::Pos(x) => Shallow::Pos(*x),
            Node::Pct(x) => Shallow::Pct(*x),
            Node::Bin(..) => Shallow::Bin,
            Node::Call(f, a) => Shallow::Call(*f, a.clone()),
        }
    }
}

fn power(base: &Value, exp: &Value) -> Fr<Value> {
    let (base, exp) = (to_num(base)?, to_num(exp)?);
    let Some(e) = exp.as_integer() else {
        return Err(Flow::Calc(CalcError::Unsupported("non-integer exponent")));
    };
    match base.powi(e)? {
        PowOut::Value(n) => Ok(Value::Number(n)),
        PowOut::DivZero => Err(Flow::Err(ErrorKind::DivZero)),
        PowOut::NumErr => Err(Flow::Err(ErrorKind::Num)),
    }
}

/// Apply a binary operator to two evaluated operands.
fn binary(op: Bin, l: &Value, r: &Value) -> Fr<Value> {
    match op {
        Bin::Add => Ok(Value::Number(to_num(l)?.add(to_num(r)?)?)),
        Bin::Sub => Ok(Value::Number(to_num(l)?.sub(to_num(r)?)?)),
        Bin::Mul => Ok(Value::Number(to_num(l)?.mul(to_num(r)?)?)),
        Bin::Div => {
            let (x, y) = (to_num(l)?, to_num(r)?);
            x.div(y)?
                .map(Value::Number)
                .ok_or(Flow::Err(ErrorKind::DivZero))
        }
        Bin::Pow => power(l, r),
        Bin::Concat => {
            let mut s = to_text(l)?;
            s.push_str(&to_text(r)?);
            if s.encode_utf16().count() > MAX_TEXT_UNITS {
                return Err(Flow::Err(ErrorKind::Value));
            }
            Ok(Value::Text(s))
        }
        Bin::Eq | Bin::Ne | Bin::Lt | Bin::Gt | Bin::Le | Bin::Ge if has_error(l, r).is_some() => {
            Err(Flow::Err(has_error(l, r).unwrap_or(ErrorKind::Value)))
        }
        Bin::Eq => Ok(Value::Bool(compare(l, r) == Ordering::Equal)),
        Bin::Ne => Ok(Value::Bool(compare(l, r) != Ordering::Equal)),
        Bin::Lt => Ok(Value::Bool(compare(l, r) == Ordering::Less)),
        Bin::Gt => Ok(Value::Bool(compare(l, r) == Ordering::Greater)),
        Bin::Le => Ok(Value::Bool(compare(l, r) != Ordering::Greater)),
        Bin::Ge => Ok(Value::Bool(compare(l, r) != Ordering::Less)),
    }
}

/// The first error among two operands.
fn has_error(l: &Value, r: &Value) -> Option<ErrorKind> {
    match (l, r) {
        (Value::Error(k), _) | (_, Value::Error(k)) => Some(*k),
        _ => None,
    }
}

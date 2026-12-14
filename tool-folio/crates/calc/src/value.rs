// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Values, Excel error values, hard errors and limits.

use crate::num::Num;
use std::fmt;

/// An Excel error value (what a cell shows, such as `#DIV/0!`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// `#DIV/0!`
    DivZero,
    /// `#VALUE!`
    Value,
    /// `#REF!`
    Ref,
    /// `#NAME?`
    Name,
    /// `#N/A`
    NotAvailable,
    /// `#NUM!`
    Num,
}

impl ErrorKind {
    /// The text Excel shows.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            ErrorKind::DivZero => "#DIV/0!",
            ErrorKind::Value => "#VALUE!",
            ErrorKind::Ref => "#REF!",
            ErrorKind::Name => "#NAME?",
            ErrorKind::NotAvailable => "#N/A",
            ErrorKind::Num => "#NUM!",
        }
    }
}

/// The value of an evaluated cell.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// An exact decimal (dates are their Excel serial).
    Number(Num),
    /// Text.
    Text(String),
    /// A boolean.
    Bool(bool),
    /// An empty cell.
    Empty,
    /// An Excel error value.
    Error(ErrorKind),
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Number(n) => f.write_str(&n.plain()),
            Value::Text(t) => write!(f, "\"{t}\""),
            Value::Bool(true) => f.write_str("TRUE"),
            Value::Bool(false) => f.write_str("FALSE"),
            Value::Empty => f.write_str("(empty)"),
            Value::Error(e) => f.write_str(e.code()),
        }
    }
}

/// Why a formula could not be evaluated at all (as opposed to evaluating to an Excel error).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CalcError {
    /// The formula text does not parse.
    Syntax(&'static str),
    /// A [`CalcLimits`] bound was reached.
    Limit(&'static str),
    /// The cell is on a reference cycle (`Sheet!B2`).
    Circular(String),
    /// A decimal outside the range of [`Num`].
    Overflow(&'static str),
    /// Valid Excel this crate does not evaluate (listed in `CONSUMING.md`).
    Unsupported(&'static str),
    /// The named sheet or cell does not exist, or has no formula.
    NoCell,
    /// The cell holds a value this crate cannot read (a malformed number or date).
    BadCell(&'static str),
}

impl fmt::Display for CalcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CalcError::Syntax(m) => write!(f, "syntax: {m}"),
            CalcError::Limit(m) => write!(f, "limit reached: {m}"),
            CalcError::Circular(c) => write!(f, "circular reference at {c}"),
            CalcError::Overflow(m) => write!(f, "overflow: {m}"),
            CalcError::Unsupported(m) => write!(f, "unsupported: {m}"),
            CalcError::NoCell => f.write_str("no such sheet, cell or formula"),
            CalcError::BadCell(m) => write!(f, "bad cell: {m}"),
        }
    }
}

impl std::error::Error for CalcError {}

/// Bounds for one evaluation or verification run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalcLimits {
    /// Longest formula text, in bytes (the validator allows 8192).
    pub max_formula_bytes: usize,
    /// Deepest expression tree (and so the deepest recursion) in one formula. Evaluation uses
    /// the thread's stack once per level: at the default 128, nested `IF`/`SUM` calls to 126
    /// levels pass on a 1 MB debug thread and overflow on a 512 KB one. The evaluator clamps this
    /// field to a hard ceiling of 512, but even that can exhaust a small debug stack; run deep
    /// formulas on a thread with a large stack or keep the default.
    pub max_depth: u32,
    /// Most nodes in one formula's tree.
    pub max_nodes: usize,
    /// Largest range, in cells of the grid (rows times columns, empty or not).
    pub max_range_area: u64,
    /// Most cells one range read may collect.
    pub max_range_cells: usize,
    /// Total work units in one run: grid cells indexed, nodes parsed and evaluated, cells read.
    pub max_work: u64,
}

impl Default for CalcLimits {
    fn default() -> Self {
        Self {
            max_formula_bytes: 8192,
            max_depth: 128,
            max_nodes: 16_384,
            max_range_area: 1 << 24,
            max_range_cells: 1 << 18,
            max_work: 50_000_000,
        }
    }
}

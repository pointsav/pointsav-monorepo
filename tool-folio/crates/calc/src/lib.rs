// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! tool-folio-calc: a deterministic formula evaluator and cached-value verifier over the IR.
//!
//! A formula cell in a sheet carries formula text and a caller-supplied cached value. This crate
//! evaluates the text over the workbook and reports every formula whose cached value differs from
//! its evaluation ([`verify`]), or evaluates one cell ([`evaluate`]).
//!
//! # Numbers
//!
//! Arithmetic is exact decimal ([`Num`]): an `i128` mantissa over a power of ten with at most 38
//! fractional digits, about 38 significant digits, no float anywhere. A result that cannot be
//! represented is a [`CalcError::Overflow`], never a wrapped value. Digits are dropped (rounded
//! half away from zero) in three places only: a quotient that does not terminate within 30
//! significant digits, a product with more than 38 fractional digits, and an operand thinned to
//! make a sum or product fit. The result then carries [`Num::inexact`] and the verifier compares
//! it with the cached value at Excel's 15 significant digits instead of exactly, and so is a
//! cached decimal written with more than 15 significant digits (an Excel double in its 17-digit
//! form). A result that never lost a digit, against a short decimal or an integer, is compared
//! exactly (tolerance 0). [`Mismatch::comparison`] says which rule applied.
//!
//! # Semantics
//!
//! Excel's, for the whitelisted functions (`tool_folio_ir::FORMULA_FUNCTIONS`): error values
//! propagate (first error left to right), text criteria support `? * ~` and the operators
//! `>`, `<`, `>=`, `<=`, `<>`, `=`, text compares case-insensitively, `ROUND` is half away from
//! zero. Approximations and gaps are listed in `CONSUMING.md` and the requirement text
//! (FOLIO-REQ-155 to 162). Excel itself was not available to check against.
//!
//! # Bounds
//!
//! [`CalcLimits`] bounds formula length, tree depth and node count, range area, and the total
//! work of one run. Circular references are an error ([`CalcError::Circular`]); dependency
//! evaluation uses an explicit stack, so a chain of 100 000 cells needs no deep recursion.

#![forbid(unsafe_code)]

mod agg;
mod crit;
mod engine;
mod eval;
mod func;
mod grid;
mod lex;
mod num;
mod parse;
mod value;

pub use engine::{evaluate, evaluate_formula, verify, workbook_sheets, Comparison, Mismatch};
pub use func::implemented_functions;
pub use num::{Num, EXCEL_DIGITS, MAX_SCALE};
pub use value::{CalcError, CalcLimits, ErrorKind, Value};

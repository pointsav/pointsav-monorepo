// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The whitelisted functions.

use crate::crit::{value_error, Criterion};
use crate::eval::{fold, text_number, to_bool, to_num, to_text, Arg, Ctx, Flow, Fr};
use crate::func::Func;
use crate::num::{Mode, Num};
use crate::parse::{Area, Ast, Node};
use crate::{CalcError, ErrorKind, Value};
use std::cmp::Ordering;

/// An empty result of a branch reads as 0, as in Excel.
fn zero_if_empty(v: Value) -> Value {
    if v == Value::Empty {
        Value::Number(Num::ZERO)
    } else {
        v
    }
}

/// What numeric functions do with one argument.
enum Picked {
    Num(Num),
    Skip,
}

/// A scalar argument as `SUM`, `MIN` and friends read it: number, boolean, numeric text.
fn scalar_number(v: &Value) -> Fr<Picked> {
    Ok(match v {
        Value::Empty => Picked::Skip,
        other => Picked::Num(to_num(other)?),
    })
}

impl Ctx<'_> {
    /// Evaluate a call.
    pub(crate) fn call(&mut self, ast: &Ast, f: Func, args: &[usize]) -> Fr<Value> {
        match f {
            Func::Sum | Func::Average | Func::Min | Func::Max => self.numeric(ast, f, args),
            Func::Count | Func::CountA => self.counts(ast, f, args),
            Func::And | Func::Or => self.logic(ast, f, args),
            Func::If => self.if_call(ast, args),
            Func::IfError => self.iferror(ast, args),
            Func::Not => {
                let v = self.eval(ast, first(args)?)?;
                Ok(Value::Bool(!to_bool(&v)?))
            }
            Func::Abs => {
                let n = to_num(&self.eval(ast, first(args)?)?)?;
                Ok(Value::Number(n.abs()?))
            }
            Func::Round => self.round(ast, args, Mode::HalfAway),
            Func::RoundDown => self.round(ast, args, Mode::Down),
            Func::Upper => {
                let t = to_text(&self.eval(ast, first(args)?)?)?;
                Ok(Value::Text(t.chars().map(upper).collect()))
            }
            Func::SumIf | Func::SumIfs => self.sum_if(ast, f, args),
            Func::CountIf => self.count_if(ast, args),
        }
    }

    fn round(&mut self, ast: &Ast, args: &[usize], mode: Mode) -> Fr<Value> {
        let x = to_num(&self.eval(ast, first(args)?)?)?;
        let d = to_num(&self.eval(ast, nth(args, 1)?)?)?;
        Ok(Value::Number(x.round(d.trunc_i64(), mode)?))
    }

    fn if_call(&mut self, ast: &Ast, args: &[usize]) -> Fr<Value> {
        let cond = to_bool(&self.eval(ast, first(args)?)?)?;
        let pick = if cond { args.get(1) } else { args.get(2) };
        match pick {
            Some(i) => Ok(zero_if_empty(self.eval(ast, *i)?)),
            None => Ok(Value::Bool(false)),
        }
    }

    fn iferror(&mut self, ast: &Ast, args: &[usize]) -> Fr<Value> {
        match self.eval(ast, first(args)?) {
            Ok(v) => Ok(zero_if_empty(v)),
            Err(Flow::Err(_)) => Ok(zero_if_empty(self.eval(ast, nth(args, 1)?)?)),
            Err(e) => Err(e),
        }
    }

    /// `SUM`, `AVERAGE`, `MIN`, `MAX`.
    fn numeric(&mut self, ast: &Ast, f: Func, args: &[usize]) -> Fr<Value> {
        let (mut acc, mut count): (Option<Num>, u64) = (None, 0);
        for i in args {
            let mut found: Vec<Num> = Vec::new();
            match self.arg(ast, *i, false)? {
                Arg::Scalar(v) => {
                    if let Picked::Num(n) = scalar_number(&v)? {
                        found.push(n);
                    }
                }
                Arg::Area(a) => {
                    for (_, _, v) in self.area_values(&a)? {
                        match v {
                            Value::Number(n) => found.push(n),
                            Value::Error(k) => return Err(Flow::Err(k)),
                            _ => {}
                        }
                    }
                }
            }
            for n in found {
                count = count.saturating_add(1);
                acc = Some(match (acc, f) {
                    (None, _) => n,
                    (Some(a), Func::Min) => {
                        if n.cmp_value(&a) == Ordering::Less {
                            n
                        } else {
                            a
                        }
                    }
                    (Some(a), Func::Max) => {
                        if n.cmp_value(&a) == Ordering::Greater {
                            n
                        } else {
                            a
                        }
                    }
                    (Some(a), _) => a.add(n)?,
                });
            }
        }
        match f {
            Func::Average => {
                let total = acc.unwrap_or(Num::ZERO);
                let n = Num::from_i128(i128::from(count));
                total
                    .div(n)?
                    .map(Value::Number)
                    .ok_or(Flow::Err(ErrorKind::DivZero))
            }
            _ => Ok(Value::Number(acc.unwrap_or(Num::ZERO))),
        }
    }

    /// `COUNT` (numbers) and `COUNTA` (non-empty).
    fn counts(&mut self, ast: &Ast, f: Func, args: &[usize]) -> Fr<Value> {
        let mut count = 0_u64;
        for i in args {
            let hit = match self.arg(ast, *i, true)? {
                Arg::Scalar(v) => scalar_counts(f, &v)?,
                Arg::Area(a) => {
                    let mut n = 0_u64;
                    for (_, _, v) in self.area_values(&a)? {
                        n = n.saturating_add(u64::from(
                            f == Func::CountA || matches!(v, Value::Number(_)),
                        ));
                    }
                    n
                }
            };
            count = count.saturating_add(hit);
        }
        Ok(Value::Number(Num::from_i128(i128::from(count))))
    }

    /// `AND` and `OR`: logical values only; text and empty cells in a reference are ignored.
    fn logic(&mut self, ast: &Ast, f: Func, args: &[usize]) -> Fr<Value> {
        let mut seen: Vec<bool> = Vec::new();
        for i in args {
            match self.arg(ast, *i, false)? {
                Arg::Scalar(Value::Empty) => {}
                Arg::Scalar(v) => seen.push(to_bool(&v)?),
                Arg::Area(a) => {
                    for (_, _, v) in self.area_values(&a)? {
                        match v {
                            Value::Bool(b) => seen.push(b),
                            Value::Number(n) => seen.push(!n.is_zero()),
                            Value::Error(k) => return Err(Flow::Err(k)),
                            _ => {}
                        }
                    }
                }
            }
        }
        if seen.is_empty() {
            return Err(Flow::Err(ErrorKind::Value));
        }
        let all = f == Func::And;
        Ok(Value::Bool(if all {
            seen.iter().all(|b| *b)
        } else {
            seen.iter().any(|b| *b)
        }))
    }

    fn area_arg(ast: &Ast, i: usize) -> Fr<Area> {
        match Self::node(ast, i)? {
            Node::Area(a) => Ok(*a),
            _ => Err(value_error()),
        }
    }

    /// `COUNTIF(range, criteria)`.
    fn count_if(&mut self, ast: &Ast, args: &[usize]) -> Fr<Value> {
        let range = Self::area_arg(ast, first(args)?)?;
        let crit_value = self.eval(ast, nth(args, 1)?)?;
        let crit = Criterion::new(&crit_value)?;
        let items = self.area_values(&range)?;
        let mut count = 0_u64;
        for (_, _, v) in &items {
            if crit.matches(Some(v), self.work)? {
                count = count.saturating_add(1);
            }
        }
        if crit.matches_empty() {
            let stored = u64::try_from(items.len()).unwrap_or(u64::MAX);
            count = count.saturating_add(range.cells().saturating_sub(stored));
        }
        Ok(Value::Number(Num::from_i128(i128::from(count))))
    }

    /// `SUMIF(range, criteria, [sum_range])` and `SUMIFS(sum_range, range1, criteria1, ...)`.
    fn sum_if(&mut self, ast: &Ast, f: Func, args: &[usize]) -> Fr<Value> {
        let mut pairs: Vec<(Area, Criterion)> = Vec::new();
        let sum_area;
        if f == Func::SumIf {
            let range = Self::area_arg(ast, first(args)?)?;
            let c = self.eval(ast, nth(args, 1)?)?;
            pairs.push((range, Criterion::new(&c)?));
            let given = match args.get(2) {
                Some(i) => Self::area_arg(ast, *i)?,
                None => range,
            };
            sum_area = resized(&given, &range);
        } else {
            sum_area = Self::area_arg(ast, first(args)?)?;
            let rest = args.get(1..).unwrap_or(&[]);
            if rest.len() % 2 != 0 {
                return Err(Flow::Calc(CalcError::Syntax(
                    "SUMIFS needs range and criteria pairs",
                )));
            }
            for pair in rest.chunks(2) {
                let range = Self::area_arg(ast, first(pair)?)?;
                let c = self.eval(ast, nth(pair, 1)?)?;
                pairs.push((range, Criterion::new(&c)?));
            }
        }
        self.sum_matching(&sum_area, &pairs)
    }

    fn sum_matching(&mut self, sum_area: &Area, pairs: &[(Area, Criterion)]) -> Fr<Value> {
        let shape = |a: &Area| (a.r2.saturating_sub(a.r1), a.c2.saturating_sub(a.c1));
        if pairs.iter().any(|(r, _)| shape(r) != shape(sum_area)) {
            return Err(Flow::Err(ErrorKind::Value));
        }
        let mut total = Num::ZERO;
        for (row, col, v) in self.area_values(sum_area)? {
            if !matches!(v, Value::Number(_) | Value::Error(_)) {
                continue;
            }
            let dr = row.saturating_sub(sum_area.r1);
            let dc = col.saturating_sub(sum_area.c1);
            let mut all = true;
            for (range, crit) in pairs {
                self.work.charge(1)?;
                let at = self.read(
                    range.sheet,
                    range.r1.saturating_add(dr),
                    range.c1.saturating_add(dc),
                )?;
                if !crit.matches(Some(&at), self.work)? {
                    all = false;
                    break;
                }
            }
            if !all {
                continue;
            }
            match v {
                Value::Number(n) => total = total.add(n)?,
                Value::Error(k) => return Err(Flow::Err(k)),
                _ => {}
            }
        }
        Ok(Value::Number(total))
    }
}

/// `given`'s top-left corner with the shape of `like`.
fn resized(given: &Area, like: &Area) -> Area {
    Area {
        sheet: given.sheet,
        r1: given.r1,
        c1: given.c1,
        r2: given.r1.saturating_add(like.r2.saturating_sub(like.r1)),
        c2: given.c1.saturating_add(like.c2.saturating_sub(like.c1)),
    }
}

fn scalar_counts(f: Func, v: &Value) -> Fr<u64> {
    Ok(u64::from(if f == Func::CountA {
        !matches!(v, Value::Empty)
    } else {
        match v {
            Value::Number(_) | Value::Bool(_) => true,
            Value::Text(t) => text_number(t)?.is_some(),
            _ => false,
        }
    }))
}

fn upper(c: char) -> char {
    fold(c)
}

fn first(args: &[usize]) -> Fr<usize> {
    nth(args, 0)
}

fn nth(args: &[usize], n: usize) -> Fr<usize> {
    args.get(n)
        .copied()
        .ok_or(Flow::Calc(CalcError::Syntax("missing argument")))
}

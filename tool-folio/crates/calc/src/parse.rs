// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Tokens to an arena syntax tree. Recursion is bounded by [`crate::CalcLimits::max_depth`].

use crate::func::Func;
use crate::lex::{tokenize, Op, Tok};
use crate::num::Num;
use crate::{CalcError, CalcLimits, ErrorKind};
use tool_folio_ir::Sheet;

/// Ceiling for `CalcLimits::max_depth`: evaluation recurses once per level, so a larger value
/// could overflow the stack of a small thread.
pub(crate) const HARD_MAX_DEPTH: u32 = 512;

/// Last row and column of Excel's grid (0-based).
pub(crate) const MAX_ROW: u32 = 1_048_575;
pub(crate) const MAX_COL: u32 = 16_383;

/// A rectangle of one sheet, 0-based and inclusive, corners in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Area {
    pub sheet: usize,
    pub r1: u32,
    pub c1: u32,
    pub r2: u32,
    pub c2: u32,
}

impl Area {
    pub(crate) fn single(&self) -> bool {
        self.r1 == self.r2 && self.c1 == self.c2
    }

    /// Cells in the grid.
    pub(crate) fn cells(&self) -> u64 {
        let rows = u64::from(self.r2.saturating_sub(self.r1)).saturating_add(1);
        let cols = u64::from(self.c2.saturating_sub(self.c1)).saturating_add(1);
        rows.saturating_mul(cols)
    }
}

/// Binary operators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bin {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Concat,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
}

/// A syntax-tree node; children are indices of earlier nodes.
#[derive(Clone, Debug)]
pub(crate) enum Node {
    Num(Num),
    Str(String),
    Bool(bool),
    /// An omitted argument.
    Missing,
    /// A reference that is an error by itself (unknown sheet or name, unknown function).
    Err(ErrorKind),
    Area(Area),
    Neg(usize),
    Pos(usize),
    Pct(usize),
    Bin(Bin, usize, usize),
    Call(Func, Vec<usize>),
}

/// A parsed formula.
#[derive(Debug)]
pub(crate) struct Ast {
    pub nodes: Vec<Node>,
    pub root: usize,
}

/// Where a formula lives.
pub(crate) struct Scope<'a> {
    pub sheets: &'a [Sheet],
    pub current: usize,
}

struct Parser<'a> {
    toks: Vec<Tok>,
    pos: usize,
    nodes: Vec<Node>,
    depth: Vec<u32>,
    level: u32,
    scope: &'a Scope<'a>,
    limits: &'a CalcLimits,
}

/// Parse `text` in `scope`.
pub(crate) fn parse(text: &str, scope: &Scope<'_>, limits: &CalcLimits) -> Result<Ast, CalcError> {
    if text.len() > limits.max_formula_bytes {
        return Err(CalcError::Limit("formula text"));
    }
    let toks = tokenize(text, limits.max_nodes.saturating_mul(2))?;
    let mut p = Parser {
        toks,
        pos: 0,
        nodes: Vec::new(),
        depth: Vec::new(),
        level: 0,
        scope,
        limits,
    };
    let root = p.expr()?;
    if p.pos < p.toks.len() {
        return Err(CalcError::Syntax("unexpected text after the formula"));
    }
    Ok(Ast {
        nodes: p.nodes,
        root,
    })
}

/// `$A$1`-style column letters to a 0-based column.
fn column_of(letters: &str) -> Option<u32> {
    if letters.is_empty() || letters.len() > 3 || !letters.bytes().all(|b| b.is_ascii_alphabetic())
    {
        return None;
    }
    let mut n = 0_u32;
    for b in letters.bytes() {
        n = n
            .checked_mul(26)?
            .checked_add(u32::from(b.to_ascii_uppercase().wrapping_sub(b'A')).checked_add(1)?)?;
    }
    let col = n.checked_sub(1)?;
    (col <= MAX_COL).then_some(col)
}

/// `A1`, `$A1`, `A$1`, `$A$1` to 0-based (row, column).
pub(crate) fn cell_of(text: &str) -> Option<(u32, u32)> {
    let t = text.replace('$', "");
    let split = t.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = t.split_at(split);
    let col = column_of(letters)?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let row = digits.parse::<u32>().ok()?.checked_sub(1)?;
    (row <= MAX_ROW).then_some((row, col))
}

fn col_only(text: &str) -> Option<u32> {
    column_of(&text.replace('$', ""))
}

impl Parser<'_> {
    /// The depth bound in force: the caller's, never above [`HARD_MAX_DEPTH`].
    fn depth_cap(&self) -> u32 {
        self.limits.max_depth.min(HARD_MAX_DEPTH)
    }

    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn peek_op(&self) -> Option<Op> {
        match self.peek() {
            Some(Tok::Op(o)) => Some(*o),
            _ => None,
        }
    }

    fn eat(&mut self, op: Op) -> bool {
        if self.peek_op() == Some(op) {
            self.pos = self.pos.saturating_add(1);
            true
        } else {
            false
        }
    }

    fn take(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).cloned();
        self.pos = self.pos.saturating_add(1);
        t
    }

    fn push(&mut self, node: Node, kids: &[usize]) -> Result<usize, CalcError> {
        if self.nodes.len() >= self.limits.max_nodes {
            return Err(CalcError::Limit("formula nodes"));
        }
        let deepest = kids
            .iter()
            .filter_map(|k| self.depth.get(*k))
            .copied()
            .max()
            .unwrap_or(0);
        // The left spine of a chain (`a+b+c`) is walked by a loop at evaluation, so it adds no depth.
        let d = match &node {
            Node::Bin(_, l, r) => {
                let at = |k: &usize| self.depth.get(*k).copied().unwrap_or(0);
                at(l).max(at(r).saturating_add(1))
            }
            _ => deepest.saturating_add(1),
        };
        if d > self.depth_cap() {
            return Err(CalcError::Limit("formula depth"));
        }
        self.nodes.push(node);
        self.depth.push(d);
        Ok(self.nodes.len().saturating_sub(1))
    }

    fn enter(&mut self) -> Result<(), CalcError> {
        self.level = self.level.saturating_add(1);
        if self.level > self.depth_cap() {
            return Err(CalcError::Limit("formula nesting"));
        }
        Ok(())
    }

    fn leave(&mut self) {
        self.level = self.level.saturating_sub(1);
    }

    fn expr(&mut self) -> Result<usize, CalcError> {
        self.enter()?;
        let r = self.comparison();
        self.leave();
        r
    }

    fn binary_level(
        &mut self,
        next: fn(&mut Self) -> Result<usize, CalcError>,
        table: &[(Op, Bin)],
    ) -> Result<usize, CalcError> {
        let mut left = next(self)?;
        while let Some(&(_, bin)) = table.iter().find(|(o, _)| Some(*o) == self.peek_op()) {
            self.pos = self.pos.saturating_add(1);
            let right = next(self)?;
            left = self.push(Node::Bin(bin, left, right), &[left, right])?;
        }
        Ok(left)
    }

    fn comparison(&mut self) -> Result<usize, CalcError> {
        const T: [(Op, Bin); 6] = [
            (Op::Eq, Bin::Eq),
            (Op::Ne, Bin::Ne),
            (Op::Lt, Bin::Lt),
            (Op::Gt, Bin::Gt),
            (Op::Le, Bin::Le),
            (Op::Ge, Bin::Ge),
        ];
        self.binary_level(Self::concat, &T)
    }

    fn concat(&mut self) -> Result<usize, CalcError> {
        self.binary_level(Self::additive, &[(Op::Amp, Bin::Concat)])
    }

    fn additive(&mut self) -> Result<usize, CalcError> {
        self.binary_level(
            Self::multiplicative,
            &[(Op::Plus, Bin::Add), (Op::Minus, Bin::Sub)],
        )
    }

    fn multiplicative(&mut self) -> Result<usize, CalcError> {
        self.binary_level(Self::power, &[(Op::Star, Bin::Mul), (Op::Slash, Bin::Div)])
    }

    /// `^` is left-associative and binds tighter than `*`; unary minus binds tighter still.
    fn power(&mut self) -> Result<usize, CalcError> {
        self.binary_level(Self::unary, &[(Op::Caret, Bin::Pow)])
    }

    fn unary(&mut self) -> Result<usize, CalcError> {
        if self.eat(Op::Minus) {
            self.enter()?;
            let inner = self.unary();
            self.leave();
            let inner = inner?;
            return self.push(Node::Neg(inner), &[inner]);
        }
        if self.eat(Op::Plus) {
            self.enter()?;
            let inner = self.unary();
            self.leave();
            let inner = inner?;
            return self.push(Node::Pos(inner), &[inner]);
        }
        let mut node = self.primary()?;
        while self.eat(Op::Percent) {
            node = self.push(Node::Pct(node), &[node])?;
        }
        Ok(node)
    }

    fn primary(&mut self) -> Result<usize, CalcError> {
        match self.take() {
            Some(Tok::Num(text)) => self.number_or_rows(&text),
            Some(Tok::Str(s)) => self.push(Node::Str(s), &[]),
            Some(Tok::Op(Op::LParen)) => {
                let inner = self.expr()?;
                if !self.eat(Op::RParen) {
                    return Err(CalcError::Syntax("missing closing parenthesis"));
                }
                Ok(inner)
            }
            Some(Tok::Quoted(name)) => {
                if !self.eat(Op::Bang) {
                    return Err(CalcError::Syntax("quoted name without !"));
                }
                self.after_sheet(&name)
            }
            Some(Tok::Ident(name)) => self.identifier(&name),
            _ => Err(CalcError::Syntax("expected a value")),
        }
    }

    fn number_or_rows(&mut self, text: &str) -> Result<usize, CalcError> {
        if self.peek_op() == Some(Op::Colon) {
            return self.number_or_rows_in(Ok(self.scope.current), text);
        }
        match Num::parse(text)? {
            Some(n) => self.push(Node::Num(n), &[]),
            None => Err(CalcError::Syntax("bad number")),
        }
    }

    fn sheet_index(&self, name: &str) -> Result<usize, ()> {
        let want = name.to_lowercase();
        self.scope
            .sheets
            .iter()
            .position(|s| s.name.to_lowercase() == want)
            .ok_or(())
    }

    fn identifier(&mut self, name: &str) -> Result<usize, CalcError> {
        if self.eat(Op::Bang) {
            return self.after_sheet(name);
        }
        if self.peek_op() == Some(Op::LParen) {
            self.pos = self.pos.saturating_add(1);
            return self.call(name);
        }
        self.reference(Ok(self.scope.current), name, true)
    }

    fn after_sheet(&mut self, sheet_name: &str) -> Result<usize, CalcError> {
        let sheet = self.sheet_index(sheet_name);
        match self.take() {
            Some(Tok::Ident(part)) => self.reference(sheet, &part, false),
            Some(Tok::Num(rows)) => self.number_or_rows_in(sheet, &rows),
            _ => Err(CalcError::Syntax("expected a reference after !")),
        }
    }

    fn number_or_rows_in(
        &mut self,
        sheet: Result<usize, ()>,
        first: &str,
    ) -> Result<usize, CalcError> {
        let rows = |t: &str| -> Option<u32> {
            t.parse::<u32>()
                .ok()?
                .checked_sub(1)
                .filter(|r| *r <= MAX_ROW)
        };
        if !self.eat(Op::Colon) {
            return Err(CalcError::Syntax("bad row range"));
        }
        let Some(Tok::Num(second)) = self.take() else {
            return Err(CalcError::Syntax("bad row range"));
        };
        let (Some(a), Some(b)) = (rows(first), rows(&second)) else {
            return Err(CalcError::Syntax("bad row range"));
        };
        self.area(sheet, (a, 0), (b, MAX_COL))
    }

    fn area(
        &mut self,
        sheet: Result<usize, ()>,
        a: (u32, u32),
        b: (u32, u32),
    ) -> Result<usize, CalcError> {
        let Ok(sheet) = sheet else {
            return self.push(Node::Err(ErrorKind::Ref), &[]);
        };
        let area = Area {
            sheet,
            r1: a.0.min(b.0),
            c1: a.1.min(b.1),
            r2: a.0.max(b.0),
            c2: a.1.max(b.1),
        };
        self.push(Node::Area(area), &[])
    }

    /// A cell, a range, a column range, TRUE or FALSE, or a defined name.
    fn reference(
        &mut self,
        sheet: Result<usize, ()>,
        first: &str,
        allow_bool: bool,
    ) -> Result<usize, CalcError> {
        if let Some(a) = cell_of(first) {
            let b = if self.peek_op() == Some(Op::Colon) {
                self.pos = self.pos.saturating_add(1);
                match self.take() {
                    Some(Tok::Ident(t)) => cell_of(&t).ok_or(CalcError::Syntax("bad range end"))?,
                    _ => return Err(CalcError::Syntax("bad range end")),
                }
            } else {
                a
            };
            return self.area(sheet, a, b);
        }
        if let (Some(c1), Some(Op::Colon)) = (col_only(first), self.peek_op()) {
            self.pos = self.pos.saturating_add(1);
            let c2 = match self.take() {
                Some(Tok::Ident(t)) => col_only(&t).ok_or(CalcError::Syntax("bad column range"))?,
                _ => return Err(CalcError::Syntax("bad column range")),
            };
            return self.area(sheet, (0, c1), (MAX_ROW, c2));
        }
        if allow_bool {
            let up = first.to_ascii_uppercase();
            if up == "TRUE" || up == "FALSE" {
                return self.push(Node::Bool(up == "TRUE"), &[]);
            }
        }
        self.named(first)
    }

    fn named(&mut self, name: &str) -> Result<usize, CalcError> {
        let want = name.to_lowercase();
        for (idx, s) in self.scope.sheets.iter().enumerate() {
            for n in &s.names {
                if n.name.to_lowercase() == want {
                    let a = (n.row, n.col);
                    let b = (
                        n.row.saturating_add(n.rows.saturating_sub(1)),
                        n.col.saturating_add(n.cols.saturating_sub(1)),
                    );
                    return self.area(Ok(idx), a, b);
                }
            }
        }
        self.push(Node::Err(ErrorKind::Name), &[])
    }

    fn call(&mut self, name: &str) -> Result<usize, CalcError> {
        let mut args: Vec<usize> = Vec::new();
        if !self.eat(Op::RParen) {
            loop {
                if matches!(self.peek_op(), Some(Op::Comma | Op::RParen)) {
                    args.push(self.push(Node::Missing, &[])?);
                } else {
                    args.push(self.expr()?);
                }
                if self.eat(Op::Comma) {
                    continue;
                }
                if self.eat(Op::RParen) {
                    break;
                }
                return Err(CalcError::Syntax("expected , or ) in a call"));
            }
        }
        let Some(func) = Func::lookup(name) else {
            return self.push(Node::Err(ErrorKind::Name), &args);
        };
        let (lo, hi) = func.arity();
        if args.len() < lo || args.len() > hi {
            return Err(CalcError::Syntax("wrong number of arguments"));
        }
        self.push(Node::Call(func, args.clone()), &args)
    }
}

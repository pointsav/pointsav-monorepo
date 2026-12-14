// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Formula text to tokens.

use crate::CalcError;

/// An operator or punctuation token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Op {
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    Amp,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    LParen,
    RParen,
    Comma,
    Colon,
    Bang,
    Percent,
}

/// One token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Tok {
    /// A number literal as written.
    Num(String),
    /// A string literal, quotes removed and `""` collapsed.
    Str(String),
    /// A name, cell reference part or function name (letters, digits, `_`, `.`, `$`).
    Ident(String),
    /// A quoted sheet name, quotes removed and `''` collapsed.
    Quoted(String),
    /// Punctuation.
    Op(Op),
}

fn ident_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '.' | '$')
}

/// Read a quoted run after the opening `q`; `q` doubled is one `q`.
fn quoted(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    q: char,
) -> Result<String, CalcError> {
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if c != q {
            out.push(c);
        } else if chars.peek() == Some(&q) {
            chars.next();
            out.push(q);
        } else {
            return Ok(out);
        }
    }
    Err(CalcError::Syntax("unterminated quoted text"))
}

/// Read a number literal starting at `first`.
fn number(first: char, chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut out = String::from(first);
    let mut seen_dot = first == '.';
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() || (c == '.' && !seen_dot) {
            seen_dot |= c == '.';
            out.push(c);
            chars.next();
        } else {
            break;
        }
    }
    if matches!(chars.peek(), Some('e' | 'E')) {
        let mut look = chars.clone();
        let e = look.next().unwrap_or('e');
        let mut tail = String::from(e);
        if let Some(&s) = look.peek() {
            if s == '+' || s == '-' {
                tail.push(s);
                look.next();
            }
        }
        if look.peek().is_some_and(char::is_ascii_digit) {
            while let Some(&d) = look.peek() {
                if !d.is_ascii_digit() {
                    break;
                }
                tail.push(d);
                look.next();
            }
            out.push_str(&tail);
            *chars = look;
        }
    }
    out
}

/// Two-character comparison operators and single characters.
fn operator(c: char, chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<Op> {
    let op = match c {
        '+' => Op::Plus,
        '-' => Op::Minus,
        '*' => Op::Star,
        '/' => Op::Slash,
        '^' => Op::Caret,
        '&' => Op::Amp,
        '=' => Op::Eq,
        '(' => Op::LParen,
        ')' => Op::RParen,
        ',' => Op::Comma,
        ':' => Op::Colon,
        '!' => Op::Bang,
        '%' => Op::Percent,
        '<' => match chars.peek() {
            Some('=') => {
                chars.next();
                Op::Le
            }
            Some('>') => {
                chars.next();
                Op::Ne
            }
            _ => Op::Lt,
        },
        '>' => {
            if chars.peek() == Some(&'=') {
                chars.next();
                Op::Ge
            } else {
                Op::Gt
            }
        }
        _ => return None,
    };
    Some(op)
}

/// Tokenise `text`; at most `max_tokens` tokens.
pub(crate) fn tokenize(text: &str, max_tokens: usize) -> Result<Vec<Tok>, CalcError> {
    let mut chars = text.chars().peekable();
    let mut out: Vec<Tok> = Vec::new();
    while let Some(c) = chars.next() {
        if out.len() > max_tokens {
            return Err(CalcError::Limit("formula has too many tokens"));
        }
        let tok = if c.is_whitespace() {
            continue;
        } else if c == '"' {
            Tok::Str(quoted(&mut chars, '"')?)
        } else if c == '\'' {
            Tok::Quoted(quoted(&mut chars, '\'')?)
        } else if c.is_ascii_digit() || (c == '.' && chars.peek().is_some_and(char::is_ascii_digit))
        {
            Tok::Num(number(c, &mut chars))
        } else if ident_char(c) {
            let mut s = String::from(c);
            while let Some(&n) = chars.peek() {
                if !ident_char(n) {
                    break;
                }
                s.push(n);
                chars.next();
            }
            Tok::Ident(s)
        } else if let Some(op) = operator(c, &mut chars) {
            Tok::Op(op)
        } else {
            return Err(CalcError::Syntax("character not allowed in a formula"));
        };
        out.push(tok);
    }
    Ok(out)
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! A strict reader for PDF files that this crate wrote itself (task F6, merge).
//!
//! It is not a general PDF parser. It accepts exactly the file layout [`crate::PdfDoc::build`]
//! produces and refuses everything else with an error, never a panic:
//!
//! - the header `%PDF-1.7` followed by the four-byte binary comment the writer emits;
//! - objects `1 0 obj` to `n 0 obj` in order, generation 0, separated only by the writer's line
//!   breaks, each a dictionary, array or simple value, a stream only with a direct `/Length`;
//! - only the lexical forms the writer emits: spaces and line feeds as white space, literal
//!   strings of printable ASCII with `\(`, `\)`, `\\` and three-digit octal escapes, hexadecimal
//!   strings with an even number of digits, names with `#XX` escapes, integers, decimals with
//!   digits on both sides of the point, `true`, `false`, `null` and `n 0 R`;
//! - a classic cross-reference table and trailer that are byte for byte what the writer would
//!   write for those objects (no object streams, no incremental update, no encryption);
//! - a trailer `/ID` equal to the SHA-256 the writer takes of the file body. This is a checksum
//!   that detects accidental damage (a truncated or corrupted copy); it is not authentication, since
//!   anyone can recompute it for a forged file. The structural checks below are the gate;
//! - an information dictionary whose `/Producer` is `tool-folio-pdf`.
//!
//! Strings and names are kept as the bytes that were read (delimiters and escapes included), so
//! writing a value back gives the same text; stream data is kept as it is (never decoded).

use core::fmt::Write;
use std::collections::BTreeSet;
use tool_folio_codec::sha256;
use tool_folio_core::{FolioError, Limits, Result};

/// The first bytes of every file the writer produces.
pub(crate) const HEADER: &[u8] = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n";
/// Deepest nesting of arrays and dictionaries accepted.
const MAX_NEST: usize = 64;
/// Most objects one file may hold (as `Objects::alloc` allows).
const MAX_OBJECTS: usize = 8_000_000;

const NOT_OURS: FolioError = FolioError::Unsupported("not a PDF written by tool-folio-pdf");
const TRUNCATED: FolioError = FolioError::Malformed("PDF ends early");

/// A dictionary: keys (name bytes without the slash, as written) and values, in file order.
pub(crate) type Dict = Vec<(Vec<u8>, Val)>;

/// One PDF value as it was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Val {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// An integer.
    Int(i64),
    /// A decimal, as written.
    Real(Vec<u8>),
    /// A name, without the leading slash, as written.
    Name(Vec<u8>),
    /// A literal `( )` or hexadecimal `< >` string, delimiters included, as written.
    Str(Vec<u8>),
    /// An array.
    Arr(Vec<Val>),
    /// A dictionary.
    Dict(Dict),
    /// A reference `n 0 R`.
    Ref(usize),
}

/// The value under `key` in `d`.
pub(crate) fn get<'a>(d: &'a Dict, key: &str) -> Option<&'a Val> {
    d.iter().find(|(k, _)| k == key.as_bytes()).map(|(_, v)| v)
}

/// The object number under `key`, if it is a reference.
pub(crate) fn get_ref(d: &Dict, key: &str) -> Option<usize> {
    match get(d, key) {
        Some(Val::Ref(n)) => Some(*n),
        _ => None,
    }
}

/// Whether `d` has `/Type /<ty>`.
pub(crate) fn is_type(d: &Dict, ty: &str) -> bool {
    matches!(get(d, "Type"), Some(Val::Name(n)) if n == ty.as_bytes())
}

/// One indirect object: its value and, for a stream, the stream data.
#[derive(Debug)]
pub(crate) struct Obj {
    pub(crate) val: Val,
    pub(crate) data: Option<Vec<u8>>,
}

/// A file read back: objects by number (object `n` at index `n - 1`), the catalog and the
/// information dictionary.
#[derive(Debug)]
pub(crate) struct Parsed {
    pub(crate) objs: Vec<Obj>,
    pub(crate) root: usize,
    pub(crate) info: usize,
}

impl Parsed {
    /// Object `id`.
    pub(crate) fn obj(&self, id: usize) -> Result<&Obj> {
        id.checked_sub(1)
            .and_then(|i| self.objs.get(i))
            .ok_or(FolioError::Malformed("reference to a missing object"))
    }

    /// Object `id`, which must be a dictionary.
    pub(crate) fn dict(&self, id: usize) -> Result<&Dict> {
        match &self.obj(id)?.val {
            Val::Dict(d) => Ok(d),
            _ => Err(FolioError::Malformed("object is not a dictionary")),
        }
    }
}

fn delim(c: u8) -> bool {
    b" \n/[]<>()".contains(&c)
}

fn regular_name_byte(c: u8) -> bool {
    (0x21..=0x7E).contains(&c) && !b"()<>[]{}/%#".contains(&c)
}

struct Lex<'a> {
    b: &'a [u8],
    i: usize,
}

impl Lex<'_> {
    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn bump(&mut self) -> Result<u8> {
        let c = self.peek().ok_or(TRUNCATED)?;
        self.i = self.i.saturating_add(1);
        Ok(c)
    }

    fn at(&self, lit: &[u8]) -> bool {
        self.b.get(self.i..).is_some_and(|r| r.starts_with(lit))
    }

    fn eat(&mut self, lit: &[u8]) -> bool {
        if self.at(lit) {
            self.i = self.i.saturating_add(lit.len());
            true
        } else {
            false
        }
    }

    fn expect(&mut self, lit: &[u8], err: FolioError) -> Result<()> {
        if self.eat(lit) {
            Ok(())
        } else if self.b.len().saturating_sub(self.i) < lit.len() {
            Err(TRUNCATED)
        } else {
            Err(err)
        }
    }

    fn ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\n')) {
            self.i = self.i.saturating_add(1);
        }
    }

    /// The bytes from `start` to the current position.
    fn since(&self, start: usize) -> Result<Vec<u8>> {
        self.b
            .get(start..self.i)
            .map(<[u8]>::to_vec)
            .ok_or(TRUNCATED)
    }

    fn value(&mut self, depth: usize) -> Result<Val> {
        if depth > MAX_NEST {
            return Err(FolioError::Limit("PDF nesting depth"));
        }
        self.ws();
        match self.peek().ok_or(TRUNCATED)? {
            b'<' if self.at(b"<<") => self.dict(depth),
            b'<' => self.hex(),
            b'[' => self.array(depth),
            b'(' => self.literal(),
            b'/' => Ok(Val::Name(self.name()?)),
            b'-' | b'0'..=b'9' => self.number(),
            _ => self.keyword(),
        }
    }

    fn keyword(&mut self) -> Result<Val> {
        let v = if self.eat(b"true") {
            Val::Bool(true)
        } else if self.eat(b"false") {
            Val::Bool(false)
        } else if self.eat(b"null") {
            Val::Null
        } else {
            return Err(FolioError::Malformed("unexpected byte in a PDF object"));
        };
        if self.peek().is_some_and(|c| !delim(c)) {
            return Err(FolioError::Malformed("unexpected byte in a PDF object"));
        }
        Ok(v)
    }

    fn dict(&mut self, depth: usize) -> Result<Val> {
        self.i = self.i.saturating_add(2);
        let mut d: Dict = Vec::new();
        let mut keys = BTreeSet::new();
        loop {
            self.ws();
            if self.eat(b">>") {
                return Ok(Val::Dict(d));
            }
            if self.peek().ok_or(TRUNCATED)? != b'/' {
                return Err(FolioError::Malformed("dictionary key is not a name"));
            }
            let k = self.name()?;
            if !keys.insert(k.clone()) {
                return Err(FolioError::Malformed("duplicate dictionary key"));
            }
            let v = self.value(depth.saturating_add(1))?;
            d.push((k, v));
        }
    }

    fn array(&mut self, depth: usize) -> Result<Val> {
        self.i = self.i.saturating_add(1);
        let mut a = Vec::new();
        loop {
            self.ws();
            if self.eat(b"]") {
                return Ok(Val::Arr(a));
            }
            a.push(self.value(depth.saturating_add(1))?);
        }
    }

    fn name(&mut self) -> Result<Vec<u8>> {
        self.i = self.i.saturating_add(1);
        let start = self.i;
        while let Some(c) = self.peek() {
            if c == b'#' {
                self.i = self.i.saturating_add(1);
                for _ in 0..2 {
                    if !self.bump()?.is_ascii_hexdigit() {
                        return Err(FolioError::Malformed("bad name escape"));
                    }
                }
            } else if regular_name_byte(c) {
                self.i = self.i.saturating_add(1);
            } else {
                break;
            }
        }
        if self.i == start {
            return Err(FolioError::Malformed("empty name"));
        }
        self.since(start)
    }

    fn literal(&mut self) -> Result<Val> {
        let start = self.i;
        self.i = self.i.saturating_add(1);
        loop {
            match self.bump()? {
                b')' => return Ok(Val::Str(self.since(start)?)),
                b'\\' => match self.bump()? {
                    b'(' | b')' | b'\\' => {}
                    b'0'..=b'7' => {
                        for _ in 0..2 {
                            if !matches!(self.bump()?, b'0'..=b'7') {
                                return Err(FolioError::Malformed("bad string escape"));
                            }
                        }
                    }
                    _ => return Err(FolioError::Malformed("bad string escape")),
                },
                b'(' => return Err(FolioError::Malformed("unescaped parenthesis in a string")),
                0x20..=0x7E => {}
                _ => return Err(FolioError::Malformed("string byte outside printable ASCII")),
            }
        }
    }

    fn hex(&mut self) -> Result<Val> {
        let start = self.i;
        self.i = self.i.saturating_add(1);
        let mut digits = 0_usize;
        loop {
            match self.bump()? {
                b'>' if digits.is_multiple_of(2) => return Ok(Val::Str(self.since(start)?)),
                c if c.is_ascii_hexdigit() => digits = digits.saturating_add(1),
                _ => return Err(FolioError::Malformed("bad hexadecimal string")),
            }
        }
    }

    fn digits(&mut self) -> Result<usize> {
        let start = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i = self.i.saturating_add(1);
        }
        if self.i == start {
            return Err(FolioError::Malformed("bad number"));
        }
        Ok(self.i.saturating_sub(start))
    }

    fn number(&mut self) -> Result<Val> {
        let start = self.i;
        let negative = self.eat(b"-");
        self.digits()?;
        let real = self.eat(b".");
        if real {
            self.digits()?;
        }
        if self.peek().is_some_and(|c| !delim(c)) {
            return Err(FolioError::Malformed("bad number"));
        }
        let text = self.since(start)?;
        if real {
            return Ok(Val::Real(text));
        }
        let n = parse_int(&text)?;
        if !negative && self.at(b" 0 R") {
            let after = self.b.get(self.i.saturating_add(4)).copied();
            if after.is_none_or(delim) {
                self.i = self.i.saturating_add(4);
                let id = usize::try_from(n).map_err(|_| FolioError::Malformed("bad reference"))?;
                if id == 0 {
                    return Err(FolioError::Malformed("bad reference"));
                }
                return Ok(Val::Ref(id));
            }
        }
        Ok(Val::Int(n))
    }

    /// `n 0 obj` ... `endobj`, with object number `n`.
    fn object(&mut self, n: usize) -> Result<Obj> {
        self.expect(format!("{n} 0 obj\n").as_bytes(), NOT_OURS)?;
        let val = self.value(0)?;
        let data = if self.eat(b"\nstream\n") {
            let Val::Dict(d) = &val else {
                return Err(FolioError::Malformed("stream without a dictionary"));
            };
            let len = match get(d, "Length") {
                Some(Val::Int(l)) => {
                    usize::try_from(*l).map_err(|_| FolioError::Malformed("bad stream length"))?
                }
                _ => return Err(NOT_OURS),
            };
            let end = self.i.checked_add(len).ok_or(TRUNCATED)?;
            let data = self.b.get(self.i..end).ok_or(TRUNCATED)?.to_vec();
            self.i = end;
            self.expect(
                b"\nendstream",
                FolioError::Malformed("stream length is wrong"),
            )?;
            Some(data)
        } else {
            None
        };
        self.expect(b"\nendobj\n", NOT_OURS)?;
        Ok(Obj { val, data })
    }
}

fn parse_int(text: &[u8]) -> Result<i64> {
    let bad = FolioError::Malformed("integer out of range");
    let (neg, digits) = match text.split_first() {
        Some((b'-', rest)) => (true, rest),
        _ => (false, text),
    };
    let mut n: i64 = 0;
    for d in digits {
        let v = i64::from(d.saturating_sub(b'0'));
        n = n
            .checked_mul(10)
            .and_then(|n| n.checked_add(v))
            .ok_or(bad)?;
    }
    Ok(if neg { n.checked_neg().ok_or(bad)? } else { n })
}

/// The cross-reference table and trailer the writer emits (`Objects::serialize`).
fn tail(offsets: &[usize], root: usize, info: usize, id: &str, xref_at: usize) -> Vec<u8> {
    let n = offsets.len().saturating_add(1);
    let mut s = format!("xref\n0 {n}\n0000000000 65535 f \n");
    for off in offsets {
        writeln!(s, "{off:010} 00000 n ").ok();
    }
    write!(
        s,
        "trailer\n<< /Size {n} /Root {root} 0 R /Info {info} 0 R /ID [<{id}> <{id}>] >>\nstartxref\n{xref_at}\n%%EOF\n"
    )
    .ok();
    s.into_bytes()
}

/// The `(root, info, first ID string)` of a trailer dictionary.
fn trailer_fields(t: &Val) -> Result<(usize, usize, String)> {
    let Val::Dict(d) = t else {
        return Err(NOT_OURS);
    };
    let (Some(root), Some(info)) = (get_ref(d, "Root"), get_ref(d, "Info")) else {
        return Err(NOT_OURS);
    };
    let id = match get(d, "ID") {
        Some(Val::Arr(a)) => match a.first() {
            Some(Val::Str(s)) => s
                .get(1..s.len().saturating_sub(1))
                .map(|h| String::from_utf8_lossy(h).into_owned())
                .ok_or(NOT_OURS)?,
            _ => return Err(NOT_OURS),
        },
        _ => return Err(NOT_OURS),
    };
    Ok((root, info, id))
}

/// Read a file that [`crate::PdfDoc::build`] wrote; see the module documentation for what is
/// accepted.
///
/// # Errors
/// `Unsupported` for a file this crate did not write (or not in this layout); `Malformed` for a
/// damaged, truncated or modified one; `Limit` past `limits.max_file_bytes()` or the nesting cap.
pub(crate) fn read(bytes: &[u8], limits: &Limits) -> Result<Parsed> {
    if bytes.len() > limits.max_file_bytes() {
        return Err(FolioError::Limit("input PDF size"));
    }
    if !bytes.starts_with(HEADER) {
        return Err(NOT_OURS);
    }
    let mut lex = Lex {
        b: bytes,
        i: HEADER.len(),
    };
    let mut objs = Vec::new();
    let mut offsets = Vec::new();
    while !lex.at(b"xref\n") {
        if objs.len() >= MAX_OBJECTS {
            return Err(FolioError::Limit("object count"));
        }
        offsets.push(lex.i);
        objs.push(lex.object(objs.len().saturating_add(1))?);
    }
    if objs.is_empty() {
        return Err(NOT_OURS);
    }
    let xref_at = lex.i;
    let rows = offsets.len().saturating_add(1).saturating_mul(20);
    let table_len = format!("xref\n0 {}\n", offsets.len().saturating_add(1))
        .len()
        .saturating_add(rows);
    lex.i = xref_at.saturating_add(table_len);
    lex.expect(b"trailer\n", NOT_OURS)?;
    let (root, info, id) = trailer_fields(&lex.value(0)?)?;
    let rest = bytes.get(xref_at..).ok_or(TRUNCATED)?;
    if rest != tail(&offsets, root, info, &id, xref_at).as_slice() {
        return Err(FolioError::Unsupported(
            "cross-reference table or trailer is not as tool-folio-pdf writes it",
        ));
    }
    let body = bytes.get(..xref_at).ok_or(TRUNCATED)?;
    let mut want = String::new();
    for b in sha256(body).iter().take(16) {
        write!(want, "{b:02X}").ok();
    }
    if want != id {
        return Err(FolioError::Malformed(
            "file /ID does not match its content (changed after it was written)",
        ));
    }
    let parsed = Parsed { objs, root, info };
    let producer = get(parsed.dict(info)?, "Producer");
    if producer != Some(&Val::Str(b"(tool-folio-pdf)".to_vec())) {
        return Err(FolioError::Unsupported(
            "PDF producer is not tool-folio-pdf",
        ));
    }
    if !is_type(parsed.dict(root)?, "Catalog") {
        return Err(NOT_OURS);
    }
    Ok(parsed)
}

/// The bytes of a literal string as read (`(...)` with escapes) decoded.
pub(crate) fn decode_literal(raw: &[u8]) -> Result<Vec<u8>> {
    let inner = raw
        .strip_prefix(b"(")
        .and_then(|r| r.strip_suffix(b")"))
        .ok_or(FolioError::Unsupported(
            "destination name is not a literal string",
        ))?;
    let mut out = Vec::with_capacity(inner.len());
    let mut it = inner.iter().copied();
    while let Some(c) = it.next() {
        if c != b'\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some(d @ b'0'..=b'7') => {
                let mut v = u32::from(d.saturating_sub(b'0'));
                for _ in 0..2 {
                    let e = it
                        .next()
                        .ok_or(FolioError::Malformed("bad string escape"))?;
                    v = v
                        .saturating_mul(8)
                        .saturating_add(u32::from(e.saturating_sub(b'0')));
                }
                out.push(u8::try_from(v).map_err(|_| FolioError::Malformed("bad string escape"))?);
            }
            Some(e) => out.push(e),
            None => return Err(FolioError::Malformed("bad string escape")),
        }
    }
    Ok(out)
}

/// Write `v` in the writer's syntax.
pub(crate) fn write_val(v: &Val, out: &mut Vec<u8>) {
    match v {
        Val::Null => out.extend_from_slice(b"null"),
        Val::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
        Val::Int(n) => out.extend_from_slice(n.to_string().as_bytes()),
        Val::Real(r) | Val::Str(r) => out.extend_from_slice(r),
        Val::Name(n) => {
            out.push(b'/');
            out.extend_from_slice(n);
        }
        Val::Ref(n) => out.extend_from_slice(format!("{n} 0 R").as_bytes()),
        Val::Arr(a) => {
            out.push(b'[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(b' ');
                }
                write_val(x, out);
            }
            out.push(b']');
        }
        Val::Dict(d) => write_dict(d, None, out),
    }
}

/// Write a dictionary; with `length`, `/Length` is replaced by that value and written last.
pub(crate) fn write_dict(d: &Dict, length: Option<usize>, out: &mut Vec<u8>) {
    out.extend_from_slice(b"<<");
    for (k, v) in d {
        if length.is_some() && k == b"Length" {
            continue;
        }
        out.extend_from_slice(b" /");
        out.extend_from_slice(k);
        out.push(b' ');
        write_val(v, out);
    }
    if let Some(n) = length {
        out.extend_from_slice(format!(" /Length {n}").as_bytes());
    }
    out.extend_from_slice(b" >>");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn val(s: &[u8]) -> Result<Val> {
        Lex { b: s, i: 0 }.value(0)
    }

    // REQ: FOLIO-REQ-180
    #[test]
    fn lexical_forms_are_strict() {
        assert_eq!(val(b"12 0 R").ok(), Some(Val::Ref(12)));
        assert_eq!(val(b"12 0 Rx").ok(), Some(Val::Int(12)));
        assert_eq!(val(b"-1.5").ok(), Some(Val::Real(b"-1.5".to_vec())));
        assert_eq!(
            val(b"(a\\(\\051\\\\)").ok(),
            Some(Val::Str(b"(a\\(\\051\\\\)".to_vec()))
        );
        assert!(val(b"(a(b)").is_err());
        assert!(val(b"(a\\nb)").is_err());
        assert!(val(b"<ABC>").is_err());
        assert!(val(b".5").is_err());
        assert!(val(b"1.").is_err());
        assert!(val(b"/").is_err());
        assert!(val(b"/A#4").is_err());
        assert!(val(b"<< /A 1 /A 2 >>").is_err());
        assert!(val(b"<< 1 2 >>").is_err());
        assert!(val(b"tru").is_err());
        assert!(val(b"99999999999999999999").is_err());
        let deep = [b"[".repeat(100), b"]".repeat(100)].concat();
        assert_eq!(val(&deep), Err(FolioError::Limit("PDF nesting depth")));
        assert_eq!(
            decode_literal(b"(a\\(\\351)").ok(),
            Some(b"a(\xE9".to_vec())
        );
    }

    // REQ: FOLIO-REQ-180
    #[test]
    fn values_write_back_as_read() {
        let src: &[u8] = b"<< /Type /Page /Kids [1 0 R 2 0 R] /N -3 /R 0.5 /S (x\\)) /H <00FF> /B true /Z null >>";
        let v = val(src).unwrap_or(Val::Null);
        let mut out = Vec::new();
        write_val(&v, &mut out);
        assert_eq!(out, src);
    }
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! The item reader: the functions and every `unsafe` item in one Rust source file.
//!
//! An item's identity is a name plus a body fingerprint (FNV-1a 64 of the body with comments and
//! whitespace removed). A function's fingerprint covers its body only, so a renamed copy is still
//! a copy. An `unsafe` block is keyed by its body fingerprint plus the name of the enclosing
//! function, never by line number, so adding a line above it changes nothing.
//!
//! Every other place where a person vouches for something the compiler cannot check is an
//! `unsafe` item too, keyed by a fixed tag plus a fingerprint of its own text (never by line):
//! - `unsafe fn`: the header (qualifiers and signature) and body, with the insides of nested
//!   `unsafe` items left out, so one edit raises one decision;
//! - `unsafe impl` and `unsafe trait`: the header only (the methods are functions of their own);
//! - an `extern` block, with or without a leading `unsafe` (a 2021 and a 2024 spelling of the
//!   same block are one item);
//! - an attribute that exports or places code (`no_mangle`, `export_name`, `link_section`,
//!   `naked`, or any `unsafe(...)` wrapper), with the `unsafe(...)` wrapper removed so the 2021
//!   and 2024 spellings agree, plus the name of the item it sits on.
//!
//! The tags are part of every key and must never change. An `unsafe fn` is also a function (its
//! body-only fingerprint is unchanged), so function counts and copies do not move. `unsafe` in
//! any other position is counted in `unsafe_unclassified`, not dropped.
//!
//! A scanner, not a parser. It does not expand macros, so a function defined inside a macro body
//! is read as written. Function lengths, `unwrap`, `expect` and panic-macro counts are taken from
//! the function's own span, so a nested function is counted in both itself and its parent.
//! Nothing here recurses and every loop is bounded by the length of the input.

use crate::mask::{at, is_ident, mask};
use tool_precedent_core::fence::hash;

/// The kinds of `unsafe` item. One table: a new kind is a new variant, a tag and a detector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum UnsafeKind {
    Block,
    Fn,
    Impl,
    Trait,
    Extern,
    Attr,
}

impl UnsafeKind {
    pub const ALL: [UnsafeKind; 6] = [
        UnsafeKind::Block,
        UnsafeKind::Fn,
        UnsafeKind::Impl,
        UnsafeKind::Trait,
        UnsafeKind::Extern,
        UnsafeKind::Attr,
    ];

    /// Part of every key except a block's (whose key predates the other kinds and is frozen).
    #[must_use]
    pub fn tag(self) -> &'static str {
        match self {
            UnsafeKind::Block => "unsafe-block",
            UnsafeKind::Fn => "unsafe-fn",
            UnsafeKind::Impl => "unsafe-impl",
            UnsafeKind::Trait => "unsafe-trait",
            UnsafeKind::Extern => "unsafe-extern",
            UnsafeKind::Attr => "unsafe-attr",
        }
    }

    /// Plural noun for reports.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            UnsafeKind::Block => "unsafe blocks",
            UnsafeKind::Fn => "unsafe fns",
            UnsafeKind::Impl => "unsafe impls",
            UnsafeKind::Trait => "unsafe traits",
            UnsafeKind::Extern => "extern blocks",
            UnsafeKind::Attr => "unsafe attributes",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Fn,
    Unsafe(UnsafeKind),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub kind: Kind,
    /// The function's name; for an `unsafe` block, the enclosing function's name (empty if none);
    /// for other `unsafe` items, a short display text. Never written to a row.
    pub name: String,
    pub line: usize,
    pub end_line: usize,
    pub fp: String,
    /// Length of the body with whitespace removed; part of the identity of a copy.
    pub norm_len: usize,
    /// Inside a `#[cfg(test)]` module or a `#[test]` function.
    pub test: bool,
    pub unwraps: usize,
    pub panics: usize,
    pub recursive: bool,
    /// Sorted, distinct hashes of every run of five tokens in a function's body (empty for an
    /// `unsafe` block); the near-copy finder compares these.
    pub shingles: Vec<u64>,
}

impl Item {
    #[must_use]
    pub fn lines(&self) -> usize {
        self.end_line + 1 - self.line
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct FileScan {
    pub items: Vec<Item>,
    /// `fn` or `unsafe` found whose braces never closed.
    pub unparsed: usize,
    /// `unsafe` followed by something this reader does not classify (counted, not dropped).
    pub unsafe_unclassified: usize,
}

struct Span {
    kw: usize,
    open: usize,
    end: usize,
    name: String,
}

/// One `unsafe` item found in the masked source. `head` is where its hashed text starts, `open`
/// the `{` of its body (the end, for a declaration or an attribute), `end` its last byte.
struct USpan {
    kind: UnsafeKind,
    kw: usize,
    head: usize,
    open: usize,
    end: usize,
    name: String,
}

fn line_starts(b: &[u8]) -> Vec<usize> {
    let mut v = vec![0];
    v.extend(
        b.iter()
            .enumerate()
            .filter(|(_, &c)| c == b'\n')
            .map(|(i, _)| i + 1),
    );
    v
}

fn line_of(starts: &[usize], off: usize) -> usize {
    starts.partition_point(|&s| s <= off)
}

fn skip_space(b: &[u8], mut i: usize) -> usize {
    while at(b, i).is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn word_end(b: &[u8], i: usize) -> usize {
    let mut j = i;
    while is_ident(at(b, j)) {
        j += 1;
    }
    j
}

/// The offset of the `}` that closes the `{` at `open`.
fn match_brace(b: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (k, &c) in b.iter().enumerate().skip(open) {
        if c == b'{' {
            depth += 1;
        } else if c == b'}' {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

/// The first `{` or `;` at bracket depth 0 at or after `from`, and whether it is the `{`.
fn head_end(b: &[u8], from: usize) -> Option<(usize, bool)> {
    let mut depth = 0usize;
    for (k, &c) in b.iter().enumerate().skip(from) {
        match c {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b'{' if depth == 0 => return Some((k, true)),
            b';' if depth == 0 => return Some((k, false)),
            _ => {}
        }
    }
    None
}

/// From the first `{` or `;` at bracket depth 0 at or after `from`: the `{` offset, if it is one.
fn body_open(b: &[u8], from: usize) -> Option<usize> {
    head_end(b, from).and_then(|(k, brace)| brace.then_some(k))
}

/// Regions of `#[cfg(test)]` modules and `#[test]` functions, as (start, end) offsets.
fn test_regions(bare: &[u8]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for attr in [&b"#[cfg(test)]"[..], &b"#[test]"[..]] {
        let mut from = 0usize;
        while let Some(p) = find(bare, attr, from) {
            from = p + attr.len();
            if let Some(open) = body_open(bare, from) {
                if let Some(end) = match_brace(bare, open) {
                    out.push((p, end));
                }
            }
        }
    }
    out
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    hay.get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

/// Occurrences of `needle` in `hay`, optionally requiring a non-identifier byte before it.
fn count(hay: &[u8], needle: &[u8], word_start: bool) -> usize {
    let mut n = 0usize;
    let mut from = 0usize;
    while let Some(p) = find(hay, needle, from) {
        from = p + 1;
        if !word_start || p == 0 || !is_ident(at(hay, p - 1)) {
            n += 1;
        }
    }
    n
}

/// Does `body` call `name(` as a plain call, `self.name(` or `Self::name(`?
fn calls_itself(body: &[u8], name: &str) -> bool {
    let pat = name.as_bytes();
    let mut from = 0usize;
    while let Some(p) = find(body, pat, from) {
        from = p + 1;
        let before_ok = p == 0 || !is_ident(at(body, p - 1));
        let after = skip_space(body, p + pat.len());
        if !before_ok || at(body, after) != b'(' {
            continue;
        }
        let head = body.get(..p).unwrap_or_default();
        let head = head.trim_ascii_end();
        let plain = !head.ends_with(b".") && !head.ends_with(b"::") && !head.ends_with(b"fn");
        if plain || head.ends_with(b"self.") || head.ends_with(b"Self::") {
            return true;
        }
    }
    false
}

/// Number of tokens in one shingle.
const SHINGLE: usize = 5;

/// Tokens: a run of identifier bytes, or one other non-space byte.
fn tokens(code: &[u8]) -> Vec<&[u8]> {
    let mut out = vec![];
    let mut i = 0usize;
    while i < code.len() {
        let c = at(code, i);
        if c.is_ascii_whitespace() {
            i += 1;
        } else if is_ident(c) {
            let e = word_end(code, i);
            out.push(code.get(i..e).unwrap_or_default());
            i = e;
        } else {
            out.push(code.get(i..=i).unwrap_or_default());
            i += 1;
        }
    }
    out
}

fn fnv(parts: &[&[u8]]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in parts {
        for &b in *p {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        h = (h ^ 0xff).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn shingles(code: &[u8]) -> Vec<u64> {
    let t = tokens(code);
    let mut v: Vec<u64> = t.windows(SHINGLE).map(fnv).collect();
    v.sort_unstable();
    v.dedup();
    v
}

fn fingerprint(code: &[u8]) -> (String, usize) {
    let norm: Vec<u8> = code
        .iter()
        .copied()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    (hash(&String::from_utf8_lossy(&norm)), norm.len())
}

/// Find every `fn` with a body.
fn spans(bare: &[u8], unparsed: &mut usize) -> Vec<Span> {
    let mut fns = vec![];
    let mut i = 0usize;
    while i < bare.len() {
        if !is_ident(at(bare, i)) {
            i += 1;
            continue;
        }
        let e = word_end(bare, i);
        if bare.get(i..e).unwrap_or_default() == b"fn" {
            if let Some(name) = fn_name(bare, e) {
                push_span(
                    bare,
                    &mut fns,
                    (i, skip_space(bare, e) + name.len(), name),
                    unparsed,
                );
            }
        }
        i = e;
    }
    fns
}

/// The name after a `fn` keyword ending at `after_fn`; `None` for a fn-pointer type.
fn fn_name(b: &[u8], after_fn: usize) -> Option<String> {
    let s = skip_space(b, after_fn);
    let ne = word_end(b, s);
    let name = String::from_utf8_lossy(b.get(s..ne).unwrap_or_default()).into_owned();
    (!name.is_empty() && !at(b, s).is_ascii_digit()).then_some(name)
}

fn word_at(b: &[u8], i: usize) -> &[u8] {
    b.get(i..word_end(b, i)).unwrap_or_default()
}

/// The identifier just before `i`, skipping space.
fn prev_word(b: &[u8], i: usize) -> &[u8] {
    let mut j = i;
    while j > 0 && at(b, j - 1).is_ascii_whitespace() {
        j -= 1;
    }
    let mut s = j;
    while s > 0 && is_ident(at(b, s - 1)) {
        s -= 1;
    }
    b.get(s..j).unwrap_or_default()
}

/// Skip a quoted ABI string (the masked view keeps the quotes) and the space after it.
fn skip_abi(b: &[u8], i: usize) -> usize {
    if at(b, i) != b'"' {
        return i;
    }
    let mut j = i + 1;
    while j < b.len() && at(b, j) != b'"' {
        j += 1;
    }
    skip_space(b, j + 1)
}

/// What the scan of one file collects while it looks for `unsafe` items.
#[derive(Default)]
struct Found {
    spans: Vec<USpan>,
    unparsed: usize,
    unclassified: usize,
}

impl Found {
    /// An item with a braced body that starts its text at `head` and has its `{` at `open`.
    fn braced(&mut self, b: &[u8], (kind, kw, head, open): (UnsafeKind, usize, usize, usize)) {
        match match_brace(b, open) {
            Some(end) => self.spans.push(USpan {
                kind,
                kw,
                head,
                open,
                end,
                name: String::new(),
            }),
            None => self.unparsed += 1,
        }
    }

    /// `unsafe fn NAME`, with a body or as a declaration (`;`).
    fn function(&mut self, b: &[u8], kw: usize, after_fn: usize) {
        let Some(name) = fn_name(b, after_fn) else {
            return;
        };
        let from = skip_space(b, after_fn) + name.len();
        match head_end(b, from) {
            Some((k, false)) => self.spans.push(USpan {
                kind: UnsafeKind::Fn,
                kw,
                head: kw,
                open: k,
                end: k,
                name,
            }),
            Some((k, true)) => match match_brace(b, k) {
                Some(end) => self.spans.push(USpan {
                    kind: UnsafeKind::Fn,
                    kw,
                    head: kw,
                    open: k,
                    end,
                    name,
                }),
                None => self.unparsed += 1,
            },
            None => self.unparsed += 1,
        }
    }

    /// The `unsafe` keyword at `kw` (ending at `e`): classify it by what follows.
    fn keyword(&mut self, b: &[u8], kw: usize, e: usize) {
        let s = skip_space(b, e);
        match word_at(b, s) {
            b"fn" => self.function(b, kw, s + 2),
            b"extern" => {
                let t = skip_abi(b, skip_space(b, s + 6));
                if word_at(b, t) == b"fn" {
                    self.function(b, kw, t + 2);
                } else if at(b, t) == b'{' {
                    self.braced(b, (UnsafeKind::Extern, kw, s, t));
                } else {
                    self.unclassified += 1;
                }
            }
            b"impl" => self.header_item(b, UnsafeKind::Impl, kw, s),
            b"trait" => self.header_item(b, UnsafeKind::Trait, kw, s),
            b"auto" if word_at(b, skip_space(b, s + 4)) == b"trait" => {
                self.header_item(b, UnsafeKind::Trait, kw, s);
            }
            _ if at(b, s) == b'{' => self.braced(b, (UnsafeKind::Block, kw, kw, s)),
            _ if at(b, s) == b'(' => {} // an `unsafe(...)` wrapper: read with its attribute
            _ => self.unclassified += 1,
        }
    }

    fn header_item(&mut self, b: &[u8], kind: UnsafeKind, kw: usize, from: usize) {
        match body_open(b, from) {
            Some(open) => self.braced(b, (kind, kw, kw, open)),
            None => self.unparsed += 1,
        }
    }
}

/// Attribute words that export or place code; with an `unsafe(...)` wrapper any attribute counts.
const ATTR_WORDS: [&[u8]; 4] = [b"no_mangle", b"export_name", b"link_section", b"naked"];

fn is_unsafe_attr(content: &[u8]) -> bool {
    let mut i = 0usize;
    while i < content.len() {
        if !is_ident(at(content, i)) {
            i += 1;
            continue;
        }
        let e = word_end(content, i);
        let w = content.get(i..e).unwrap_or_default();
        if ATTR_WORDS.contains(&w)
            || (w == b"unsafe" && at(content, skip_space(content, e)) == b'(')
        {
            return true;
        }
        i = e;
    }
    false
}

/// The name of the `fn` or `static` an attribute sits on (empty if none is near).
fn attr_target(b: &[u8], from: usize) -> String {
    let mut i = skip_space(b, from);
    for _ in 0..24 {
        if at(b, i) == b'#' {
            let Some(close) = b.get(i..).and_then(|r| r.iter().position(|&c| c == b']')) else {
                return String::new();
            };
            i = skip_space(b, i + close + 1);
            continue;
        }
        if !is_ident(at(b, i)) {
            i = skip_space(b, i + 1);
            continue;
        }
        let e = word_end(b, i);
        match b.get(i..e).unwrap_or_default() {
            b"fn" | b"static" => {
                let mut n = skip_space(b, e);
                if word_at(b, n) == b"mut" {
                    n = skip_space(b, n + 3);
                }
                return String::from_utf8_lossy(word_at(b, n)).into_owned();
            }
            _ => i = skip_space(b, e),
        }
    }
    String::new()
}

/// Attributes that export or place code: `#[ ... ]` (not `#![ ... ]`), bracket-matched.
fn attributes(bare: &[u8], found: &mut Found) {
    let mut i = 0usize;
    while i < bare.len() {
        if at(bare, i) != b'#' || at(bare, i + 1) != b'[' {
            i += 1;
            continue;
        }
        let mut depth = 0usize;
        let mut end = None;
        for (k, &c) in bare.iter().enumerate().skip(i + 1) {
            if c == b'[' {
                depth += 1;
            } else if c == b']' {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    end = Some(k);
                    break;
                }
            }
        }
        let Some(end) = end else {
            found.unparsed += 1;
            return;
        };
        if is_unsafe_attr(bare.get(i + 2..end).unwrap_or_default()) {
            found.spans.push(USpan {
                kind: UnsafeKind::Attr,
                kw: i,
                head: i,
                open: i,
                end,
                name: attr_target(bare, end + 1),
            });
        }
        i = end + 1;
    }
}

/// Every `unsafe` item in the masked source.
fn unsafe_spans(bare: &[u8]) -> Found {
    let mut found = Found::default();
    let mut i = 0usize;
    while i < bare.len() {
        if !is_ident(at(bare, i)) {
            i += 1;
            continue;
        }
        let e = word_end(bare, i);
        let word = bare.get(i..e).unwrap_or_default();
        let raw = prev_byte(bare, i) == b'#' && at(bare, i.saturating_sub(2)) == b'r';
        if word == b"unsafe" && !raw {
            found.keyword(bare, i, e);
        } else if word == b"extern" && !raw && prev_word(bare, i) != b"unsafe" {
            let t = skip_abi(bare, skip_space(bare, e));
            if at(bare, t) == b'{' {
                found.braced(bare, (UnsafeKind::Extern, i, i, t));
            }
        }
        i = e;
    }
    attributes(bare, &mut found);
    // A declaration inside an `extern` block is part of the block's own text.
    let blocks: Vec<(usize, usize)> = found
        .spans
        .iter()
        .filter(|u| u.kind == UnsafeKind::Extern)
        .map(|u| (u.open, u.end))
        .collect();
    found.spans.retain(|u| {
        !(u.kind == UnsafeKind::Fn
            && u.open == u.end
            && blocks.iter().any(|&(a, z)| a < u.kw && u.end < z))
    });
    found
}

fn prev_byte(b: &[u8], i: usize) -> u8 {
    if i == 0 {
        0
    } else {
        at(b, i - 1)
    }
}

/// `code` with every `unsafe(` wrapper and its closing `)` removed, so an attribute written for
/// edition 2021 and for 2024 gives one text.
fn strip_unsafe_wrappers(code: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(code.len());
    let mut wrappers: Vec<bool> = vec![];
    let mut i = 0usize;
    while i < code.len() {
        let c = at(code, i);
        if is_ident(c) {
            let e = word_end(code, i);
            let w = code.get(i..e).unwrap_or_default();
            let next = skip_space(code, e);
            if w == b"unsafe" && at(code, next) == b'(' {
                wrappers.push(true);
                i = next + 1;
            } else {
                out.extend_from_slice(w);
                i = e;
            }
            continue;
        }
        match c {
            b'(' => {
                wrappers.push(false);
                out.push(c);
            }
            b')' => {
                if wrappers.pop() != Some(true) {
                    out.push(c);
                }
            }
            _ => out.push(c),
        }
        i += 1;
    }
    out
}

/// A short display text for an item: its own text on one line, cut at 60 bytes.
fn display(code: &[u8], from: usize, to: usize) -> String {
    let text = String::from_utf8_lossy(code.get(from..to).unwrap_or_default()).into_owned();
    let one: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    one.chars().take(60).collect()
}

/// The own text of an `unsafe fn` with the insides of the other `unsafe` items it holds left out.
fn fn_text(code: &[u8], u: &USpan, all: &[USpan]) -> Vec<u8> {
    let mut t = code.get(u.head..=u.end).unwrap_or_default().to_vec();
    for o in all {
        let nested = o.kind != UnsafeKind::Attr
            && o.open != o.end
            && o.kw > u.kw
            && o.end < u.end
            && o.open > u.head;
        if nested {
            for x in t.iter_mut().take(o.end - u.head).skip(o.open + 1 - u.head) {
                if *x != b'\n' {
                    *x = b' ';
                }
            }
        }
    }
    t
}

/// The key of one `unsafe` item. A block's key is frozen: body plus enclosing function.
fn unsafe_key(code: &[u8], u: &USpan, all: &[USpan], owner: &str) -> (String, usize) {
    match u.kind {
        UnsafeKind::Block => {
            let (fp, n) = fingerprint(code.get(u.open..=u.end).unwrap_or_default());
            (hash(&format!("{fp}\0{owner}")), n)
        }
        UnsafeKind::Fn => {
            let (fp, n) = fingerprint(&fn_text(code, u, all));
            (hash(&format!("{}\0{fp}", u.kind.tag())), n)
        }
        UnsafeKind::Impl | UnsafeKind::Trait => {
            let (fp, n) = fingerprint(code.get(u.head..u.open).unwrap_or_default());
            (hash(&format!("{}\0{fp}", u.kind.tag())), n)
        }
        UnsafeKind::Extern => {
            let (fp, n) = fingerprint(code.get(u.head..=u.end).unwrap_or_default());
            (hash(&format!("{}\0{fp}", u.kind.tag())), n)
        }
        UnsafeKind::Attr => {
            let inner = code.get(u.head + 2..u.end).unwrap_or_default();
            let (fp, n) = fingerprint(&strip_unsafe_wrappers(inner));
            (hash(&format!("{}\0{fp}\0{}", u.kind.tag(), u.name)), n)
        }
    }
}

fn push_span(
    bare: &[u8],
    fns: &mut Vec<Span>,
    (kw, ne, name): (usize, usize, String),
    unparsed: &mut usize,
) {
    if let Some(open) = body_open(bare, ne) {
        match match_brace(bare, open) {
            Some(end) => fns.push(Span {
                kw,
                open,
                end,
                name,
            }),
            None => *unparsed += 1,
        }
    }
}

/// The innermost function that contains `off`.
fn enclosing(fns: &[Span], off: usize) -> Option<&Span> {
    fns.iter()
        .filter(|f| f.open < off && off < f.end)
        .min_by_key(|f| f.end - f.open)
}

/// Read one source file.
#[must_use]
pub fn scan(src: &str) -> FileScan {
    let m = mask(src);
    let starts = line_starts(src.as_bytes());
    let tests = test_regions(&m.bare);
    let mut out = FileScan::default();
    let fns = spans(&m.bare, &mut out.unparsed);
    let is_test = |off: usize| tests.iter().any(|&(a, z)| a <= off && off <= z);
    for f in &fns {
        let body = m.bare.get(f.open..=f.end).unwrap_or_default();
        let (fp, norm_len) = fingerprint(m.code.get(f.open..=f.end).unwrap_or_default());
        out.items.push(Item {
            kind: Kind::Fn,
            name: f.name.clone(),
            line: line_of(&starts, f.kw),
            end_line: line_of(&starts, f.end),
            fp,
            norm_len,
            test: is_test(f.kw),
            unwraps: count(body, b".unwrap(", false) + count(body, b".expect(", false),
            panics: ["panic!", "unreachable!", "todo!", "unimplemented!"]
                .iter()
                .map(|n| count(body, n.as_bytes(), true))
                .sum(),
            recursive: calls_itself(body.get(1..).unwrap_or_default(), &f.name),
            shingles: shingles(m.code.get(f.open..=f.end).unwrap_or_default()),
        });
    }
    let found = unsafe_spans(&m.bare);
    out.unparsed += found.unparsed;
    out.unsafe_unclassified = found.unclassified;
    for u in &found.spans {
        let owner = enclosing(&fns, u.open)
            .map(|f| f.name.as_str())
            .unwrap_or_default();
        let (fp, norm_len) = unsafe_key(&m.code, u, &found.spans, owner);
        let name = match u.kind {
            UnsafeKind::Block => owner.to_string(),
            UnsafeKind::Fn => u.name.clone(),
            UnsafeKind::Attr => format!("{} {}", display(&m.code, u.head, u.end + 1), u.name),
            _ => display(&m.code, u.head, u.open.max(u.head)),
        };
        out.items.push(Item {
            kind: Kind::Unsafe(u.kind),
            name,
            line: line_of(&starts, u.kw),
            end_line: line_of(&starts, u.end),
            fp,
            norm_len,
            test: is_test(u.kw),
            unwraps: 0,
            panics: 0,
            recursive: false,
            shingles: vec![],
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fns(s: &str) -> Vec<Item> {
        scan(s)
            .items
            .into_iter()
            .filter(|i| i.kind == Kind::Fn)
            .collect()
    }

    #[test]
    fn finds_functions_methods_and_nested_functions_with_lines() {
        let s = "fn a() {\n    fn inner() {}\n}\nimpl T {\n    pub fn m(&self) -> u8 {\n        1\n    }\n}\n";
        let v = fns(s);
        let names: Vec<_> = v.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["a", "inner", "m"]);
        assert_eq!((v[0].line, v[0].end_line, v[0].lines()), (1, 3, 3));
        assert_eq!((v[2].line, v[2].end_line), (5, 7));
    }

    #[test]
    fn declarations_without_a_body_and_fn_pointer_types_are_not_items() {
        let s = "trait T { fn a(&self); fn b(&self) -> u8; }\ntype F = fn(u8) -> u8;\nextern \"C\" { fn c(); }\n";
        assert!(fns(s).is_empty());
    }

    #[test]
    fn a_brace_in_a_string_or_comment_does_not_end_a_body() {
        let s = "fn a() {\n    let s = \"}\"; // }\n    /* } */ let c = '}';\n}\nfn b() {}\n";
        let v = fns(s);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].end_line, 4);
    }

    #[test]
    fn fingerprint_ignores_name_whitespace_and_comments_but_not_code() {
        let base = fns("fn one(x: u8) -> u8 {\n    x + 1 // add\n}\n");
        let spaced = fns("fn two(x: u8) -> u8 { x   +\n 1 }\n");
        let changed = fns("fn one(x: u8) -> u8 { x + 2 }\n");
        assert_eq!(base[0].fp, spaced[0].fp);
        assert_ne!(base[0].fp, changed[0].fp);
        let first = fns("fn one() -> &'static str { \"a\" }");
        let second = fns("fn one() -> &'static str { \"b\" }");
        assert_ne!(first[0].fp, second[0].fp);
    }

    #[test]
    fn counts_unwrap_expect_panic_and_marks_tests() {
        let s = "fn a() { x.unwrap(); y.expect(\"m\"); panic!(\"p\"); z.unwrap_or(1); }\n\
                 #[cfg(test)]\nmod t {\n    fn b() { q.unwrap(); }\n}\n\
                 #[test]\nfn c() { todo!(); }\nfn d() {}\n";
        let v = fns(s);
        assert_eq!((v[0].unwraps, v[0].panics, v[0].test), (2, 1, false));
        assert!(v[1].test && v[2].test && !v[3].test);
    }

    #[test]
    fn direct_recursion_is_found_and_other_calls_are_not() {
        let r = fns("fn f(n: u8) -> u8 { if n == 0 { 0 } else { f(n - 1) } }");
        assert!(r[0].recursive);
        let m = fns("impl T { fn g(&self) { self.g(); } fn h(&self) { other.h(); Other::h(); } }");
        assert!(m[0].recursive && !m[1].recursive);
        let n = fns("fn f() { fn_f(); let f = 1; }");
        assert!(!n[0].recursive);
    }

    #[test]
    fn unsafe_block_is_keyed_by_body_and_enclosing_function_not_by_line() {
        let plain = "fn outer() {\n    unsafe { *p = 1; }\n}\n";
        let moved = "// one\n// two\nfn outer() {\n\n    unsafe { *p = 1; }\n}\n";
        let renamed = "fn other() {\n    unsafe { *p = 1; }\n}\n";
        let blocks = |s: &str| -> Vec<Item> {
            scan(s)
                .items
                .into_iter()
                .filter(|i| i.kind == Kind::Unsafe(UnsafeKind::Block))
                .collect()
        };
        let (one, two, three) = (blocks(plain), blocks(moved), blocks(renamed));
        assert_eq!((one.len(), one[0].name.as_str()), (1, "outer"));
        assert_eq!(one[0].fp, two[0].fp);
        assert_ne!(one[0].line, two[0].line);
        assert_ne!(one[0].fp, three[0].fp);
    }

    fn of(s: &str, k: UnsafeKind) -> Vec<Item> {
        scan(s)
            .items
            .into_iter()
            .filter(|i| i.kind == Kind::Unsafe(k))
            .collect()
    }

    fn count_all(s: &str) -> Vec<usize> {
        UnsafeKind::ALL.iter().map(|k| of(s, *k).len()).collect()
    }

    #[test]
    fn a_block_key_is_frozen() {
        // 8c852629f148c032 = FNV-1a of the body without spaces; the key adds the enclosing fn.
        let b = of(
            "fn outer() {\n    unsafe { *p = 1; }\n}\n",
            UnsafeKind::Block,
        );
        assert_eq!(b[0].fp, "01b457a469e46136");
    }

    #[test]
    fn unsafe_fn_and_impl_are_items_and_the_fn_is_still_a_function() {
        let s = "#![forbid(unsafe_code)]\nunsafe fn a() {}\nunsafe impl Send for T {}\nfn b() { unsafe { x() } }\n";
        assert_eq!(count_all(s), [1, 1, 1, 0, 0, 0]);
        assert_eq!(fns(s).len(), 2);
        assert_eq!(scan(s).unsafe_unclassified, 0);
    }

    #[test]
    fn every_unsafe_form_is_found_once() {
        let s = "pub const unsafe extern \"C\" fn g() {}\nunsafe trait Z {}\nunsafe auto trait Y {}\n\
                 unsafe extern \"C\" { pub fn c(); }\nextern \"C\" { fn d(); }\n\
                 #[no_mangle]\npub extern \"C\" fn e() {}\n#[unsafe(export_name = \"x\")]\nstatic X: u8 = 0;\n";
        assert_eq!(count_all(s), [0, 1, 0, 2, 2, 2]);
        let t = "trait T { unsafe fn a(&self); }\n";
        assert_eq!(count_all(t), [0, 1, 0, 0, 0, 0]);
        assert!(fns(t).is_empty());
    }

    #[test]
    fn things_that_look_unsafe_but_are_not_items() {
        let s =
            "#![forbid(unsafe_code)]\n#[allow(unsafe_op_in_unsafe_fn)]\ntype F = unsafe fn(u8);\n\
                 type G = unsafe extern \"C\" fn();\nextern crate x;\nextern \"C\" fn f() {}\n\
                 // unsafe impl Foo {}\nconst S: &str = \"unsafe fn x() {}\";\nlet r#unsafe = 1;\n\
                 #[derive(Debug)]\nstruct S;\nimpl !Send for S {}\n";
        assert_eq!(count_all(s), [0; 6]);
        assert_eq!(scan(s).unsafe_unclassified, 0);
    }

    #[test]
    fn unsafe_in_an_unknown_position_is_counted_not_dropped() {
        let s = "unsafe static X: u8 = 0;\n";
        assert_eq!(count_all(s), [0; 6]);
        assert_eq!(scan(s).unsafe_unclassified, 1);
        let open = scan("unsafe impl Send for T {\n");
        assert_eq!(open.unparsed, 1);
        assert!(open.items.is_empty());
    }

    #[test]
    #[allow(
        clippy::many_single_char_names,
        reason = "paired fixtures a to f read best short"
    )]
    fn the_2021_and_2024_spellings_are_one_item() {
        let a = of("extern \"C\" { fn c(); }\n", UnsafeKind::Extern);
        let b = of("unsafe extern \"C\" { fn c(); }\n", UnsafeKind::Extern);
        assert_eq!(a[0].fp, b[0].fp);
        let c = of("#[no_mangle]\nfn f() {}\n", UnsafeKind::Attr);
        let d = of("#[unsafe(no_mangle)]\nfn f() {}\n", UnsafeKind::Attr);
        assert_eq!(c[0].fp, d[0].fp);
        let e = of("#[cfg_attr(x, no_mangle)]\nfn f() {}\n", UnsafeKind::Attr);
        let f = of(
            "#[cfg_attr(x, unsafe(no_mangle))]\nfn f() {}\n",
            UnsafeKind::Attr,
        );
        assert_eq!(e[0].fp, f[0].fp);
        let g = of("#[no_mangle]\nfn other() {}\n", UnsafeKind::Attr);
        assert_ne!(c[0].fp, g[0].fp);
    }

    #[test]
    fn keys_ignore_lines_comments_and_attributes_but_not_the_contract() {
        let base = of("unsafe fn f(p: *const u8) -> u8 { *p }\n", UnsafeKind::Fn);
        let moved = of("// one\n/// # Safety\n// two\n\n#[inline]\npub unsafe fn f(p: *const u8) -> u8 { *p }\n", UnsafeKind::Fn);
        let sig = of("unsafe fn f(p: *mut u8) -> u8 { *p }\n", UnsafeKind::Fn);
        let body = of(
            "unsafe fn f(p: *const u8) -> u8 { *p + 1 }\n",
            UnsafeKind::Fn,
        );
        let renamed = of("unsafe fn g(p: *const u8) -> u8 { *p }\n", UnsafeKind::Fn);
        assert_eq!(base[0].fp, moved[0].fp);
        assert_ne!(base[0].fp, sig[0].fp);
        assert_ne!(base[0].fp, body[0].fp);
        assert_ne!(base[0].fp, renamed[0].fp);
        let i1 = of("unsafe impl Send for A {}\n", UnsafeKind::Impl);
        let i2 = of(
            "unsafe impl Send for A {\n    fn m(&self) { x(); }\n}\n",
            UnsafeKind::Impl,
        );
        let i3 = of("unsafe impl Send for B {}\n", UnsafeKind::Impl);
        assert_eq!(i1[0].fp, i2[0].fp);
        assert_ne!(i1[0].fp, i3[0].fp);
    }

    #[test]
    fn a_nested_unsafe_block_is_keyed_apart_from_its_unsafe_fn() {
        let one = "unsafe fn f() { a(); unsafe { b() } }\n";
        let inner = "unsafe fn f() { a(); unsafe { c() } }\n";
        let outer = "unsafe fn f() { d(); unsafe { b() } }\n";
        let key = |s: &str, k: UnsafeKind| of(s, k)[0].fp.clone();
        assert_eq!(key(one, UnsafeKind::Fn), key(inner, UnsafeKind::Fn));
        assert_ne!(key(one, UnsafeKind::Block), key(inner, UnsafeKind::Block));
        assert_ne!(key(one, UnsafeKind::Fn), key(outer, UnsafeKind::Fn));
        assert_eq!(key(one, UnsafeKind::Block), key(outer, UnsafeKind::Block));
    }

    #[test]
    fn an_unsafe_fn_and_a_block_with_the_same_text_have_different_keys() {
        let f = of("unsafe fn f() { x() }\n", UnsafeKind::Fn);
        let b = of("fn f() { unsafe { x() } }\n", UnsafeKind::Block);
        assert_ne!(f[0].fp, b[0].fp);
    }

    #[test]
    fn declarations_inside_an_extern_block_belong_to_the_block() {
        let s = "unsafe extern \"C\" { pub unsafe fn c(); pub safe fn d(); }\n";
        assert_eq!(count_all(s), [0, 0, 0, 0, 1, 0]);
        let moved = of(
            "unsafe extern \"C\" { pub unsafe fn c(); pub safe fn e(); }\n",
            UnsafeKind::Extern,
        );
        assert_ne!(of(s, UnsafeKind::Extern)[0].fp, moved[0].fp);
    }

    #[test]
    fn a_macro_body_is_read_as_written_and_an_invocation_is_not_seen() {
        let s = "macro_rules! m { () => { #[no_mangle] fn k() {} } }\nm!();\n";
        assert_eq!(of(s, UnsafeKind::Attr).len(), 1);
    }

    #[test]
    fn unbalanced_braces_are_counted_not_guessed() {
        let s = scan("fn a() { if x {\n");
        assert!(s.items.is_empty());
        assert_eq!(s.unparsed, 1);
    }
}

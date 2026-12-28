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

use crate::mask::{at, is_ident, mask, Masked};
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
    /// Places left unread because the file hit a work cap (see [`Limits`]): a source over the
    /// size cap (counted as 1), braces nested past the nesting cap, headers past the scan budget,
    /// and functions or `unsafe` items past the body budget or the `unsafe` item cap.
    pub skipped: usize,
    /// Names of out-of-line modules declared behind a test attribute (`#[cfg(test)] mod tests;`),
    /// in source order. The file each names is test code; the tree scan resolves that.
    pub test_mods: Vec<String>,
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

/// Deepest brace nesting that is paired. A `{` past it is not paired and what it opens is
/// counted as skipped, so no stack, walk or chain of enclosing items grows with hostile input.
const MAX_NEST: usize = 2048;

/// Most `unsafe` items kept from one file; later ones are counted as skipped.
const MAX_UNSAFE: usize = 20_000;

/// Caps on the work one file may cost. A file that hits one is read as far as the cap allows and
/// the rest is counted in [`FileScan::skipped`]; nothing is dropped without being counted.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Largest source read at all; a bigger file is skipped whole.
    pub max_source: usize,
    /// Total bytes that item-header scans (`fn`, `impl`, attribute targets) may cover in a file.
    pub head_work: usize,
    /// Total bytes of function and `unsafe` bodies that may be analysed in a file (a nested body
    /// is counted again for each item that holds it).
    pub body_work: usize,
}

impl Limits {
    pub const DEFAULT: Limits = Limits {
        max_source: 32 << 20,
        head_work: 16 << 20,
        body_work: 32 << 20,
    };
}

/// What the pairing of one `{` found.
enum Pair {
    Closed(usize),
    Unclosed,
    Capped,
}

/// Every `{` paired with its `}` in one pass over the masked source, so a lookup costs a binary
/// search and a hostile file cannot make the reader scan to the end again for each item.
struct Braces {
    pairs: Vec<(usize, usize)>,
    capped: Vec<usize>,
}

impl Braces {
    fn new(b: &[u8]) -> Braces {
        let mut stack: Vec<usize> = vec![];
        let mut pairs = vec![];
        let mut capped = vec![];
        let mut over = 0usize;
        for (k, &c) in b.iter().enumerate() {
            if c == b'{' {
                if stack.len() >= MAX_NEST {
                    capped.push(k);
                    over += 1;
                } else {
                    stack.push(k);
                }
            } else if c == b'}' {
                if over > 0 {
                    over -= 1;
                } else if let Some(o) = stack.pop() {
                    pairs.push((o, k));
                }
            }
        }
        pairs.sort_unstable();
        Braces { pairs, capped }
    }

    fn pair(&self, open: usize) -> Pair {
        if let Ok(i) = self.pairs.binary_search_by_key(&open, |p| p.0) {
            return self
                .pairs
                .get(i)
                .map_or(Pair::Unclosed, |p| Pair::Closed(p.1));
        }
        if self.capped.binary_search(&open).is_ok() {
            Pair::Capped
        } else {
            Pair::Unclosed
        }
    }

    /// The `}` that closes the `{` at `open`, if paired.
    fn closed(&self, open: usize) -> Option<usize> {
        match self.pair(open) {
            Pair::Closed(k) => Some(k),
            _ => None,
        }
    }
}

/// How an item header ends.
enum Head {
    Brace(usize),
    Semi(usize),
    Gone,
    Capped,
}

/// The pairing of one file plus what its reads have cost and left unread so far.
struct Cx<'a> {
    br: &'a Braces,
    head_left: usize,
    unparsed: usize,
    skipped: usize,
}

impl<'a> Cx<'a> {
    fn new(br: &'a Braces, head_left: usize) -> Cx<'a> {
        Cx {
            br,
            head_left,
            unparsed: 0,
            skipped: 0,
        }
    }

    /// The `}` for the `{` at `open`; a miss is counted (never closed, or past the nesting cap).
    fn pair(&mut self, open: usize) -> Option<usize> {
        match self.br.pair(open) {
            Pair::Closed(k) => Some(k),
            Pair::Unclosed => {
                self.unparsed += 1;
                None
            }
            Pair::Capped => {
                self.skipped += 1;
                None
            }
        }
    }

    /// The first `{` or `;` at bracket depth 0 at or after `from`. A `{` inside `<...>` (a const
    /// generic such as `Vec<{ N }>`) is part of the header: it is skipped with its contents. Each
    /// byte looked at is charged to the file's header budget.
    fn head(&mut self, b: &[u8], from: usize) -> Head {
        let (mut depth, mut angle, mut k) = (0usize, 0usize, from);
        while k < b.len() {
            if self.head_left == 0 {
                return Head::Capped;
            }
            self.head_left -= 1;
            let prev = if k == 0 { 0 } else { at(b, k - 1) };
            match at(b, k) {
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth = depth.saturating_sub(1),
                b'<' if depth == 0 => angle += 1,
                b'>' if depth == 0 && prev != b'-' => angle = angle.saturating_sub(1),
                b'{' if depth == 0 && angle == 0 => return Head::Brace(k),
                b'{' if depth == 0 => match self.br.pair(k) {
                    Pair::Closed(e) => k = e,
                    Pair::Unclosed => return Head::Gone,
                    Pair::Capped => return Head::Capped,
                },
                b';' if depth == 0 => return Head::Semi(k),
                _ => {}
            }
            k += 1;
        }
        Head::Gone
    }

    /// From the first `{` or `;` at bracket depth 0 at or after `from`: the `{` offset, if it is
    /// one. A header that ran out of budget is counted as skipped.
    fn body_open(&mut self, b: &[u8], from: usize) -> Option<usize> {
        match self.head(b, from) {
            Head::Brace(k) => Some(k),
            Head::Capped => {
                self.skipped += 1;
                None
            }
            _ => None,
        }
    }
}

/// The `]` that closes the `[` at `open`.
fn bracket_end(b: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (k, &c) in b.iter().enumerate().skip(open) {
        if c == b'[' {
            depth += 1;
        } else if c == b']' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

/// Does an attribute (its text between `#[` and `]`) mark test code? `test` and any path ending
/// in `::test` (`tokio::test`, `async_std::test`), and `cfg(...)` when it can only be true in a
/// test build.
fn is_test_attr(content: &[u8]) -> bool {
    let first = skip_space(content, 0);
    let mut seg = first;
    loop {
        let e = word_end(content, seg);
        let after = skip_space(content, e);
        if at(content, after) == b':' && at(content, after + 1) == b':' {
            seg = skip_space(content, after + 2);
        } else {
            let name = content.get(seg..e).unwrap_or_default();
            return name == b"test"
                || (name == b"cfg"
                    && seg == first
                    && at(content, after) == b'('
                    && cfg_needs_test(content.get(after + 1..).unwrap_or_default()));
        }
    }
}

/// One open `all(...)`, `any(...)`, `not(...)` or other call in a `cfg` predicate.
struct Frame {
    op: &'static str,
    n: usize,
    any_true: bool,
    all_true: bool,
}

impl Frame {
    fn new(op: &'static str) -> Frame {
        Frame {
            op,
            n: 0,
            any_true: false,
            all_true: true,
        }
    }

    fn add(&mut self, v: bool) {
        self.n += 1;
        self.any_true |= v;
        self.all_true &= v;
    }

    /// True only when every build that makes the predicate true is a test build.
    fn needs_test(&self) -> bool {
        match self.op {
            "all" | "cfg" => self.n > 0 && self.any_true,
            "any" => self.n > 0 && self.all_true,
            _ => false,
        }
    }
}

/// The text of a `cfg(` predicate, after its opening parenthesis. Is it true only in a test build?
/// `test` is; `all(...)` is when one part is; `any(...)` only when every part is (`any(test, x)`
/// is also true in a non-test build with `x`, so it is not test code); `not(...)` and everything
/// else (`feature = "..."`, `unix`) are not. Iterative, one frame per open parenthesis.
fn cfg_needs_test(text: &[u8]) -> bool {
    let mut stack = vec![Frame::new("cfg")];
    let mut i = 0usize;
    while i < text.len() {
        let byte = at(text, i);
        if byte == b')' {
            if stack.len() <= 1 {
                break;
            }
            let val = stack.pop().is_some_and(|f| f.needs_test());
            if let Some(top) = stack.last_mut() {
                top.add(val);
            }
            i += 1;
        } else if is_ident(byte) {
            let end = word_end(text, i);
            let word = text.get(i..end).unwrap_or_default();
            let next = skip_space(text, end);
            if at(text, next) == b'(' {
                let op = match word {
                    b"all" => "all",
                    b"any" => "any",
                    _ => "other",
                };
                stack.push(Frame::new(op));
                i = next + 1;
            } else {
                let leaf = word == b"test" && at(text, next) != b'=';
                if let Some(top) = stack.last_mut() {
                    top.add(leaf);
                }
                i = end;
            }
        } else {
            i += 1;
        }
    }
    stack.first().is_some_and(Frame::needs_test)
}

/// Words that start an item once its qualifiers are read. `const` and `unsafe` are both: either
/// a qualifier (`const fn`, `unsafe impl`) or the item itself (`const X`).
const ITEM_WORDS: [&[u8]; 12] = [
    b"fn",
    b"mod",
    b"impl",
    b"struct",
    b"enum",
    b"trait",
    b"union",
    b"static",
    b"const",
    b"type",
    b"use",
    b"macro_rules",
];

/// Most attributes stacked on one item that are read past.
const MAX_STACK: usize = 64;

/// What follows a test attribute.
#[derive(Debug, PartialEq, Eq)]
enum Target {
    /// An item whose keyword is at this offset.
    Item(usize),
    /// Not an item: a field, a variant, a match arm, a parameter or a statement.
    Other,
    /// More than `MAX_STACK` attributes in a row: left unread and counted.
    Stacked,
}

/// What the attribute ending at `from` sits on. Further attributes are skipped, then `pub`, `pub(..)`, `async`, `unsafe`, `default`, `safe` and
/// `extern "ABI"`; the next word must be an item word not followed by `:` (a field called `union`).
fn item_keyword(b: &[u8], from: usize) -> Target {
    let mut i = skip_space(b, from);
    let mut stacked = 0usize;
    while at(b, i) == b'#' && at(b, i + 1) == b'[' {
        let Some(e) = bracket_end(b, i + 1) else {
            return Target::Other;
        };
        stacked += 1;
        if stacked > MAX_STACK {
            return Target::Stacked;
        }
        i = skip_space(b, e + 1);
    }
    let mut seen_extern = false;
    for _ in 0..8 {
        let w = word_at(b, i);
        let after = skip_space(b, i + w.len());
        match w {
            b"pub" => i = pub_end(b, after),
            b"async" | b"unsafe" | b"default" | b"safe" => i = after,
            b"extern" => {
                seen_extern = true;
                i = skip_abi(b, after);
            }
            _ if w.is_empty() => return as_target(seen_extern && at(b, i) == b'{', i),
            _ => return as_target(ITEM_WORDS.contains(&w) && at(b, after) != b':', i),
        }
    }
    Target::Other
}

fn as_target(is_item: bool, at: usize) -> Target {
    if is_item {
        Target::Item(at)
    } else {
        Target::Other
    }
}

/// After `pub`: past a `(..)` restriction, if one is written.
fn pub_end(b: &[u8], after: usize) -> usize {
    if at(b, after) != b'(' {
        return after;
    }
    let close = b
        .get(after..)
        .and_then(|r| r.iter().take(256).position(|&c| c == b')'));
    close.map_or(after, |k| skip_space(b, after + k + 1))
}

/// What the test attributes of one file mark.
#[derive(Default)]
struct Tests {
    /// Disjoint sorted (start, end) offsets.
    regions: Vec<(usize, usize)>,
    /// `#[cfg(test)] mod NAME;` declarations, in source order.
    mods: Vec<String>,
}

/// Regions of test code (a module, function or other item behind a test attribute), and the
/// out-of-line test modules declared. An attribute marks only the item it sits on (`item_keyword`),
/// so one on a field, variant, arm or statement marks nothing. An inner `#![cfg(test)]` before
/// anything but other inner attributes makes the whole file test code.
fn test_regions(bare: &[u8], cx: &mut Cx) -> Tests {
    let mut t = Tests::default();
    let mut at_head = true;
    let mut i = 0usize;
    while i < bare.len() {
        let inner = at(bare, i) == b'#' && at(bare, i + 1) == b'!' && at(bare, i + 2) == b'[';
        if !inner && (at(bare, i) != b'#' || at(bare, i + 1) != b'[') {
            at_head &= at(bare, i).is_ascii_whitespace();
            i += 1;
            continue;
        }
        let open = if inner { i + 2 } else { i + 1 };
        let Some(end) = bracket_end(bare, open) else {
            break;
        };
        if is_test_attr(bare.get(open + 1..end).unwrap_or_default()) {
            if inner && at_head {
                t.regions.push((0, bare.len()));
            } else if !inner {
                outer_test_attr(bare, (i, end), cx, &mut t);
            }
        }
        at_head &= inner;
        i = end + 1;
    }
    t.regions = merged(t.regions);
    t
}

/// A test attribute `#[..]` at `(start, end)`: the region of the item behind it, or, for
/// `mod NAME;`, the name.
fn outer_test_attr(bare: &[u8], (start, end): (usize, usize), cx: &mut Cx, t: &mut Tests) {
    let kw = match item_keyword(bare, end + 1) {
        Target::Item(kw) => kw,
        Target::Other => return,
        Target::Stacked => {
            cx.skipped += 1;
            return;
        }
    };
    match cx.head(bare, kw) {
        Head::Brace(open) => t.regions.extend(cx.br.closed(open).map(|e| (start, e))),
        Head::Semi(_) if word_at(bare, kw) == b"mod" => {
            let name = word_at(bare, skip_space(bare, kw + 3));
            if !name.is_empty() {
                t.mods.push(String::from_utf8_lossy(name).into_owned());
            }
        }
        Head::Capped => cx.skipped += 1,
        _ => {}
    }
}

/// Sort and join overlapping regions.
fn merged(mut v: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    v.sort_unstable();
    let mut out: Vec<(usize, usize)> = vec![];
    for (a, z) in v {
        match out.last_mut() {
            Some(l) if a <= l.1 => l.1 = l.1.max(z),
            _ => out.push((a, z)),
        }
    }
    out
}

fn in_test(regions: &[(usize, usize)], off: usize) -> bool {
    let n = regions.partition_point(|&(a, _)| a <= off);
    n.checked_sub(1)
        .and_then(|k| regions.get(k))
        .is_some_and(|&(_, z)| off <= z)
}

/// Brace regions that nest properly, indexed by their position in the list they were built from.
/// `innermost` finds the smallest region around an offset by binary search and a short walk up
/// the chain of enclosing regions (never longer than `MAX_NEST`), not by looking at every region.
struct Nest {
    opens: Vec<usize>,
    ends: Vec<usize>,
    idx: Vec<usize>,
    parent: Vec<Option<usize>>,
}

impl Nest {
    fn new(regions: &[(usize, usize)]) -> Nest {
        let mut ord: Vec<usize> = (0..regions.len()).collect();
        ord.sort_by_key(|&i| regions.get(i).map_or(0, |r| r.0));
        let mut nest = Nest {
            opens: vec![],
            ends: vec![],
            idx: vec![],
            parent: vec![],
        };
        let mut stack: Vec<usize> = vec![];
        for (p, &i) in ord.iter().enumerate() {
            let (o, z) = regions.get(i).copied().unwrap_or_default();
            while stack
                .last()
                .is_some_and(|&t| nest.ends.get(t).copied().unwrap_or(0) < o)
            {
                stack.pop();
            }
            nest.parent.push(stack.last().copied());
            nest.opens.push(o);
            nest.ends.push(z);
            nest.idx.push(i);
            stack.push(p);
        }
        nest
    }

    /// The index (in the list given to `new`) of the smallest region with `open < off < end`.
    fn innermost(&self, off: usize) -> Option<usize> {
        let mut cur = self.opens.partition_point(|&o| o < off).checked_sub(1);
        while let Some(c) = cur {
            if off < self.ends.get(c).copied().unwrap_or(0) {
                return self.idx.get(c).copied();
            }
            cur = self.parent.get(c).copied().flatten();
        }
        None
    }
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

/// Is the call whose name starts right after `head` written as `Owner::`, the type of the
/// enclosing `impl`? A path in front of it (`m::Owner::`) or a method call on a value does not
/// count: it could be a different type of the same name.
fn owner_call(head: &[u8], owner: &[u8]) -> bool {
    let Some(path) = head.strip_suffix(b"::") else {
        return false;
    };
    if owner.is_empty() || !path.ends_with(owner) {
        return false;
    }
    let before = path
        .len()
        .checked_sub(owner.len() + 1)
        .map_or(0, |k| at(path, k));
    !is_ident(before) && before != b':' && before != b'.'
}

/// Does `body` call `name(` as a plain call, `self.name(`, `Self::name(` or, inside an `impl`,
/// `Owner::name(` with `Owner` the impl's own type (`owner`, empty outside an `impl`)?
fn calls_itself(body: &[u8], name: &str, owner: &[u8]) -> bool {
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
        if plain || head.ends_with(b"self.") || head.ends_with(b"Self::") || owner_call(head, owner)
        {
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

/// Is the identifier starting at `i` written with the `r#` prefix (a raw identifier)?
fn is_raw(b: &[u8], i: usize) -> bool {
    i >= 2 && at(b, i - 1) == b'#' && at(b, i - 2) == b'r'
}

/// Find every `fn` with a body.
fn spans(bare: &[u8], cx: &mut Cx) -> Vec<Span> {
    let mut fns = vec![];
    let mut i = 0usize;
    while i < bare.len() {
        if !is_ident(at(bare, i)) {
            i += 1;
            continue;
        }
        let e = word_end(bare, i);
        if bare.get(i..e).unwrap_or_default() == b"fn" && !is_raw(bare, i) {
            if let Some((name, ne)) = fn_name(bare, e) {
                push_span(bare, &mut fns, (i, ne, name), cx);
            }
        }
        i = e;
    }
    fns
}

/// The name after a `fn` keyword ending at `after_fn` and where it ends; `None` for a fn-pointer
/// type. A raw identifier keeps its `r#` (`r#fn`), a non-ASCII name is whole (`größe`).
fn fn_name(b: &[u8], after_fn: usize) -> Option<(String, usize)> {
    let s = skip_space(b, after_fn);
    let st = if at(b, s) == b'r' && at(b, s + 1) == b'#' {
        s + 2
    } else {
        s
    };
    let ne = word_end(b, st);
    let name = String::from_utf8_lossy(b.get(s..ne).unwrap_or_default()).into_owned();
    (ne > st && !at(b, st).is_ascii_digit()).then_some((name, ne))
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
struct Found<'a> {
    spans: Vec<USpan>,
    cx: Cx<'a>,
    unclassified: usize,
    /// The bodies of `macro_rules!` definitions (disjoint, sorted), where an `unsafe fn` may be
    /// written with a `$name` that cannot be read.
    macros: Vec<(usize, usize)>,
}

impl Found<'_> {
    /// Keep one item, up to `MAX_UNSAFE` of them; later ones are counted as skipped.
    fn add(&mut self, u: USpan) {
        if self.spans.len() < MAX_UNSAFE {
            self.spans.push(u);
        } else {
            self.cx.skipped += 1;
        }
    }

    /// An item with a braced body that starts its text at `head` and has its `{` at `open`.
    fn braced(&mut self, (kind, kw, head, open): (UnsafeKind, usize, usize, usize)) {
        if let Some(end) = self.cx.pair(open) {
            self.add(USpan {
                kind,
                kw,
                head,
                open,
                end,
                name: String::new(),
            });
        }
    }

    /// `unsafe fn NAME`, with a body or as a declaration (`;`).
    fn function(&mut self, b: &[u8], kw: usize, after_fn: usize) {
        let Some((name, from)) = fn_name(b, after_fn) else {
            // In a macro body the name may be `$name`: the item cannot be read, so it is counted.
            // Outside one it is a function-pointer type, which is not an item.
            self.unclassified += usize::from(in_test(&self.macros, kw));
            return;
        };
        let (open, end) = match self.cx.head(b, from) {
            Head::Semi(k) => (k, k),
            Head::Brace(k) => match self.cx.pair(k) {
                Some(end) => (k, end),
                None => return,
            },
            Head::Gone => {
                self.cx.unparsed += 1;
                return;
            }
            Head::Capped => {
                self.cx.skipped += 1;
                return;
            }
        };
        self.add(USpan {
            kind: UnsafeKind::Fn,
            kw,
            head: kw,
            open,
            end,
            name,
        });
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
                    self.braced((UnsafeKind::Extern, kw, s, t));
                } else {
                    self.unclassified += 1;
                }
            }
            b"impl" => self.header_item(b, UnsafeKind::Impl, kw, s),
            b"trait" => self.header_item(b, UnsafeKind::Trait, kw, s),
            b"auto" if word_at(b, skip_space(b, s + 4)) == b"trait" => {
                self.header_item(b, UnsafeKind::Trait, kw, s);
            }
            _ if at(b, s) == b'{' => self.braced((UnsafeKind::Block, kw, kw, s)),
            _ if at(b, s) == b'(' => {} // an `unsafe(...)` wrapper: read with its attribute
            _ => self.unclassified += 1,
        }
    }

    fn header_item(&mut self, b: &[u8], kind: UnsafeKind, kw: usize, from: usize) {
        match self.cx.head(b, from) {
            Head::Brace(open) => self.braced((kind, kw, kw, open)),
            Head::Capped => self.cx.skipped += 1,
            Head::Semi(_) | Head::Gone => self.cx.unparsed += 1,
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

/// Farthest an attribute's closing `]` is looked for when reading the item it sits on.
const ATTR_REACH: usize = 4096;

/// The name of the `fn` or `static` an attribute sits on (empty if none is near).
fn attr_target(b: &[u8], from: usize) -> String {
    let mut i = skip_space(b, from);
    for _ in 0..24 {
        if at(b, i) == b'#' {
            let Some(close) = b
                .get(i..)
                .and_then(|r| r.iter().take(ATTR_REACH).position(|&c| c == b']'))
            else {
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
fn attributes(bare: &[u8], found: &mut Found<'_>) {
    let mut i = 0usize;
    while i < bare.len() {
        if at(bare, i) != b'#' || at(bare, i + 1) != b'[' {
            i += 1;
            continue;
        }
        let Some(end) = bracket_end(bare, i + 1) else {
            found.cx.unparsed += 1;
            return;
        };
        if is_unsafe_attr(bare.get(i + 2..end).unwrap_or_default()) {
            found.add(USpan {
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

/// The offset just past the delimiter that closes the `(` or `[` at `open`.
fn delim_end(b: &[u8], open: usize) -> usize {
    let mut depth = 0usize;
    for (k, &c) in b.iter().enumerate().skip(open) {
        match c {
            b'(' | b'[' => depth += 1,
            b')' | b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return k;
                }
            }
            _ => {}
        }
    }
    b.len()
}

/// The bodies of the `macro_rules! name { ... }` definitions (the delimiter may also be `(` or
/// `[`), as sorted disjoint (start, end) offsets.
fn macro_bodies(bare: &[u8], br: &Braces) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut i = 0usize;
    while i < bare.len() {
        if !is_ident(at(bare, i)) {
            i += 1;
            continue;
        }
        let e = word_end(bare, i);
        let bang = skip_space(bare, e);
        if bare.get(i..e) == Some(b"macro_rules") && !is_raw(bare, i) && at(bare, bang) == b'!' {
            let open = skip_space(bare, word_end(bare, skip_space(bare, bang + 1)));
            match at(bare, open) {
                b'{' => out.extend(br.closed(open).map(|z| (open, z))),
                b'(' | b'[' => out.push((open, delim_end(bare, open))),
                _ => {}
            }
        }
        i = e;
    }
    merged(out)
}

/// Every `unsafe` item in the masked source.
fn unsafe_spans<'a>(bare: &[u8], br: &'a Braces, head_work: usize) -> Found<'a> {
    let mut found = Found {
        spans: vec![],
        cx: Cx::new(br, head_work),
        unclassified: 0,
        macros: macro_bodies(bare, br),
    };
    let mut i = 0usize;
    while i < bare.len() {
        if !is_ident(at(bare, i)) {
            i += 1;
            continue;
        }
        let e = word_end(bare, i);
        let word = bare.get(i..e).unwrap_or_default();
        let raw = is_raw(bare, i);
        if word == b"unsafe" && !raw {
            found.keyword(bare, i, e);
        } else if word == b"extern" && !raw && prev_word(bare, i) != b"unsafe" {
            let t = skip_abi(bare, skip_space(bare, e));
            if at(bare, t) == b'{' {
                found.braced((UnsafeKind::Extern, i, i, t));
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
    cx: &mut Cx,
) {
    if let Some(open) = cx.body_open(bare, ne) {
        if let Some(end) = cx.pair(open) {
            fns.push(Span {
                kw,
                open,
                end,
                name,
            });
        }
    }
}

/// An `impl` block: its braces and the name of the type it is for (empty when not readable).
struct Impl {
    open: usize,
    end: usize,
    ty: Vec<u8>,
}

/// Is an `impl` keyword at `i` at the start of an item (not `impl Trait` in a type)?
fn at_item_start(b: &[u8], i: usize) -> bool {
    let mut j = i;
    while j > 0 && at(b, j - 1).is_ascii_whitespace() {
        j -= 1;
    }
    j == 0
        || matches!(at(b, j - 1), b'}' | b'{' | b';' | b']')
        || matches!(prev_word(b, i), b"unsafe" | b"default")
}

/// The offset just past the `>` that closes the `<` at `i`.
fn angle_close(h: &[u8], i: usize) -> usize {
    let mut depth = 0usize;
    for (k, &c) in h.iter().enumerate().skip(i) {
        if c == b'<' {
            depth += 1;
        } else if c == b'>' && at(h, k.saturating_sub(1)) != b'-' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return k + 1;
            }
        }
    }
    h.len()
}

/// Where the type of `impl Trait for TYPE` starts (after the `for`), if the header has one.
fn after_for(hdr: &[u8], from: usize) -> Option<usize> {
    let (mut angle, mut i) = (0usize, from);
    while i < hdr.len() {
        let byte = at(hdr, i);
        if is_ident(byte) {
            let end = word_end(hdr, i);
            let word = hdr.get(i..end).unwrap_or_default();
            if word == b"where" {
                return None;
            }
            if word == b"for" && angle == 0 && at(hdr, skip_space(hdr, end)) != b'<' {
                return Some(end);
            }
            i = end;
        } else {
            match byte {
                b'<' => angle += 1,
                b'>' if at(hdr, i.saturating_sub(1)) != b'-' => angle = angle.saturating_sub(1),
                _ => {}
            }
            i += 1;
        }
    }
    None
}

/// The last segment of the first path in `t`, past `&`, `*`, lifetimes, `dyn`, `mut` and `const`.
fn path_last(t: &[u8]) -> Vec<u8> {
    let mut i = skip_space(t, 0);
    loop {
        match at(t, i) {
            b'&' | b'*' => i = skip_space(t, i + 1),
            b'\'' => i = skip_space(t, word_end(t, i + 1)),
            b'(' | b'[' | 0 => return vec![],
            _ => {
                let e = word_end(t, i);
                if matches!(t.get(i..e), Some(b"dyn" | b"mut" | b"const")) {
                    i = skip_space(t, e);
                } else {
                    break;
                }
            }
        }
    }
    let mut seg = i..word_end(t, i);
    loop {
        let n = skip_space(t, seg.end);
        if at(t, n) == b':' && at(t, n + 1) == b':' {
            let s = skip_space(t, n + 2);
            seg = s..word_end(t, s);
        } else {
            return t.get(seg).unwrap_or_default().to_vec();
        }
    }
}

/// The type an `impl` header is for: `impl<T> Tr for Foo<T> where ...` and `impl Foo` give `Foo`.
fn impl_type(h: &[u8]) -> Vec<u8> {
    let mut i = skip_space(h, 0);
    if at(h, i) == b'<' {
        i = skip_space(h, angle_close(h, i));
    }
    path_last(h.get(after_for(h, i).unwrap_or(i)..).unwrap_or_default())
}

/// Every `impl` block with a body.
fn impl_blocks(bare: &[u8], cx: &mut Cx) -> Vec<Impl> {
    let mut v = vec![];
    let mut i = 0usize;
    while i < bare.len() {
        if !is_ident(at(bare, i)) {
            i += 1;
            continue;
        }
        let e = word_end(bare, i);
        if bare.get(i..e) == Some(b"impl") && !is_raw(bare, i) && at_item_start(bare, i) {
            if let Some(open) = cx.body_open(bare, e) {
                if let Some(end) = cx.br.closed(open) {
                    let ty = impl_type(bare.get(e..open).unwrap_or_default());
                    v.push(Impl { open, end, ty });
                }
            }
        }
        i = e;
    }
    v
}

/// What is charged against the body budget of one file, and what that left unread.
struct Work {
    left: usize,
    skipped: usize,
}

impl Work {
    /// Charge `n` bytes of body; `false` (and counted) when the budget cannot pay.
    fn take(&mut self, n: usize) -> bool {
        if n > self.left {
            self.skipped += 1;
            false
        } else {
            self.left -= n;
            true
        }
    }
}

/// One masked file with the regions the item builders look things up in.
struct Reader<'a> {
    m: &'a Masked,
    starts: Vec<usize>,
    tests: Vec<(usize, usize)>,
    fns: Vec<Span>,
    nest: Nest,
}

impl Reader<'_> {
    /// The type of the `impl` a function is a method of (empty for a free or nested function).
    fn owner<'b>(&self, f: &Span, impls: &'b [Impl], inest: &Nest) -> &'b [u8] {
        let Some(im) = inest.innermost(f.kw).and_then(|k| impls.get(k)) else {
            return &[];
        };
        let nested = self
            .nest
            .innermost(f.kw)
            .and_then(|p| self.fns.get(p))
            .is_some_and(|p| p.open > im.open);
        if nested {
            &[]
        } else {
            &im.ty
        }
    }

    fn fn_item(&self, f: &Span, owner: &[u8]) -> Item {
        let body = self.m.bare.get(f.open..=f.end).unwrap_or_default();
        let code = self.m.code.get(f.open..=f.end).unwrap_or_default();
        let (fp, norm_len) = fingerprint(code);
        Item {
            kind: Kind::Fn,
            name: f.name.clone(),
            line: line_of(&self.starts, f.kw),
            end_line: line_of(&self.starts, f.end),
            fp,
            norm_len,
            test: in_test(&self.tests, f.kw),
            unwraps: count(body, b".unwrap(", false) + count(body, b".expect(", false),
            panics: ["panic!", "unreachable!", "todo!", "unimplemented!"]
                .iter()
                .map(|n| count(body, n.as_bytes(), true))
                .sum(),
            recursive: calls_itself(body.get(1..).unwrap_or_default(), &f.name, owner),
            shingles: shingles(code),
        }
    }

    fn fn_items(&self, impls: &[Impl], work: &mut Work, out: &mut FileScan) {
        let inest = Nest::new(&impls.iter().map(|i| (i.open, i.end)).collect::<Vec<_>>());
        for f in &self.fns {
            if work.take(f.end + 1 - f.open) {
                let owner = self.owner(f, impls, &inest);
                out.items.push(self.fn_item(f, owner));
            }
        }
    }

    fn unsafe_item(&self, u: &USpan, all: &[USpan]) -> Item {
        let owner = self
            .nest
            .innermost(u.open)
            .and_then(|k| self.fns.get(k))
            .map(|f| f.name.as_str())
            .unwrap_or_default();
        let code = &self.m.code;
        let (fp, norm_len) = unsafe_key(code, u, all, owner);
        let name = match u.kind {
            UnsafeKind::Block => owner.to_string(),
            UnsafeKind::Fn => u.name.clone(),
            UnsafeKind::Attr => format!("{} {}", display(code, u.head, u.end + 1), u.name),
            _ => display(code, u.head, u.open.max(u.head)),
        };
        Item {
            kind: Kind::Unsafe(u.kind),
            name,
            line: line_of(&self.starts, u.kw),
            end_line: line_of(&self.starts, u.end),
            fp,
            norm_len,
            test: in_test(&self.tests, u.kw),
            unwraps: 0,
            panics: 0,
            recursive: false,
            shingles: vec![],
        }
    }
}

/// Read one source file.
#[must_use]
pub fn scan(src: &str) -> FileScan {
    scan_with(src, &Limits::DEFAULT)
}

/// Read one source file under the given work caps.
#[must_use]
pub fn scan_with(src: &str, lim: &Limits) -> FileScan {
    if src.len() > lim.max_source {
        return FileScan {
            skipped: 1,
            ..FileScan::default()
        };
    }
    let m = mask(src);
    let br = Braces::new(&m.bare);
    let mut cx = Cx::new(&br, lim.head_work);
    let tests = test_regions(&m.bare, &mut cx);
    let test_mods = tests.mods;
    let tests = tests.regions;
    let fns = spans(&m.bare, &mut cx);
    let impls = impl_blocks(&m.bare, &mut cx);
    let rd = Reader {
        m: &m,
        starts: line_starts(src.as_bytes()),
        tests,
        nest: Nest::new(&fns.iter().map(|f| (f.open, f.end)).collect::<Vec<_>>()),
        fns,
    };
    let mut work = Work {
        left: lim.body_work,
        skipped: 0,
    };
    let mut out = FileScan {
        test_mods,
        ..FileScan::default()
    };
    rd.fn_items(&impls, &mut work, &mut out);
    let found = unsafe_spans(&m.bare, &br, lim.head_work);
    for u in &found.spans {
        if work.take((u.end + 1).saturating_sub(u.head)) {
            out.items.push(rd.unsafe_item(u, &found.spans));
        }
    }
    out.unparsed = cx.unparsed + found.cx.unparsed;
    out.unsafe_unclassified = found.unclassified;
    out.skipped = cx.skipped + found.cx.skipped + work.skipped;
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

    // ---- defects D1 to D3 of the 2026-12-25 reading guide ----

    fn test_flags(s: &str) -> Vec<(String, bool)> {
        fns(s).into_iter().map(|i| (i.name, i.test)).collect()
    }

    fn flag(s: &str, name: &str) -> bool {
        test_flags(s)
            .into_iter()
            .find(|(n, _)| n == name)
            .map(|(_, t)| t)
            .unwrap()
    }

    #[test]
    fn a_test_attribute_on_a_field_a_variant_an_arm_or_a_parameter_marks_no_function() {
        let field = "struct S {\n a: u8,\n #[cfg(test)]\n dbg: u8,\n b: u8,\n}\nfn real() {\n}\n";
        let tuple = "struct S(u8, #[cfg(test)] pub u8);\nfn real() {}\n";
        let variant = "enum E {\n A,\n #[cfg(test)]\n B,\n}\nfn real() {\n}\n";
        let arm = "fn g(x: u8) -> u8 { match x { #[cfg(test)] 1 => 2, _ => 3 } }\nfn real() {}\n";
        let param = "fn g(#[cfg(test)] a: u8, b: u8) { x(); }\nfn real() {}\n";
        let stmt = "fn g() { #[cfg(test)] let a = 1; h(); }\nfn real() {}\n";
        let pub_field =
            "struct S { #[test] pub(crate) type_: u8, #[cfg(test)] pub fn_x: u8 }\nfn real() {}\n";
        let named = "struct S { #[cfg(test)] union: u8, #[cfg(test)] r#fn: u8 }\nfn real() {}\n";
        for s in [field, tuple, variant, arm, param, stmt, pub_field, named] {
            assert!(!flag(s, "real"), "{s}");
        }
    }

    #[test]
    fn a_test_attribute_still_marks_the_item_it_precedes() {
        let cases = [
            "#[cfg(test)]\nmod tests {\n fn t() {}\n}\nfn real() {}\n",
            "#[test]\nfn t() {}\nfn real() {}\n",
            "#[tokio::test]\nasync fn t() {}\nfn real() {}\n",
            "#[cfg(all(test, feature = \"x\"))]\npub(crate) fn t() {}\nfn real() {}\n",
            "/// doc\n#[cfg(test)]\n/// more\n#[allow(dead_code)]\n#[inline]\npub unsafe fn t() {}\nfn real() {}\n",
            "#[test]\n#[should_panic]\npub const fn t() {}\nfn real() {}\n",
            "#[cfg(test)]\nimpl S {\n fn t() {}\n}\nfn real() {}\n",
            "#[cfg(test)]\nstruct S { a: u8 }\nfn real() {}\n",
            "#[cfg(test)]\nunsafe impl Send for S {}\nfn real() {}\n",
            "#[cfg(test)]\npub(in crate::a) fn t() {}\nfn real() {}\n",
            "#[cfg(test)]\nextern \"C\" fn t() {}\nfn real() {}\n",
        ];
        for s in cases {
            let v = test_flags(s);
            assert!(v.iter().all(|(n, t)| *t == (n != "real")), "{s} gave {v:?}");
        }
    }

    #[test]
    fn an_inner_test_attribute_at_the_head_of_a_file_makes_the_file_test_code() {
        for s in [
            "#![cfg(test)]\nfn helper() {\n}\n",
            "//! doc\n#![allow(dead_code)]\n#![cfg(test)]\nfn helper() {}\n",
            "#![cfg(all(test, unix))]\nfn helper() {}\n",
        ] {
            assert!(flag(s, "helper"), "{s}");
        }
        for s in [
            "#![allow(dead_code)]\nfn helper() {}\n",
            "fn a() {}\n#![cfg(test)]\nfn helper() {}\n",
            "#![cfg(not(test))]\nfn helper() {}\n",
        ] {
            assert!(!flag(s, "helper"), "{s}");
        }
    }

    #[test]
    fn an_out_of_line_test_module_is_recorded_by_name() {
        let s = "#[cfg(test)]\nmod tests;\n#[cfg(test)]\npub(crate) mod more;\nmod plain;\n#[cfg(test)]\nmod inline { fn a() {} }\n#[cfg(not(test))]\nmod prod;\nfn real() {}\n";
        let sc = scan(s);
        assert_eq!(sc.test_mods, ["tests", "more"]);
        assert!(!flag(s, "real"));
    }

    #[test]
    fn unsafe_written_in_a_macro_body_that_is_not_read_as_an_item_is_counted() {
        let s = "macro_rules! m { ($n:ident) => { pub unsafe fn $n() {} } }\n";
        let sc = scan(s);
        assert_eq!((sc.items.len(), sc.unsafe_unclassified), (0, 1));
        let two = "macro_rules! m { ($n:ident) => { pub unsafe fn $n() {} pub unsafe extern \"C\" fn $n() {} } }\n";
        assert_eq!(scan(two).unsafe_unclassified, 2);
        let brackets = "macro_rules! m ( ($n:ident) => ( unsafe fn $n() {} ); );\n";
        assert_eq!(scan(brackets).unsafe_unclassified, 1);
    }

    #[test]
    fn unsafe_in_a_macro_body_that_is_read_as_an_item_and_outside_one_is_not_double_counted() {
        let named = "macro_rules! m { () => { unsafe fn k() {} unsafe { z() } } }\n";
        let sc = scan(named);
        // the plain function, the `unsafe fn` and the block
        assert_eq!((sc.items.len(), sc.unsafe_unclassified), (3, 0));
        let outside = "unsafe fn a() {}\ntype P = unsafe fn();\nmacro_rules! m { () => { 1 } }\nfn f() { let p: unsafe fn() = g; }\n";
        assert_eq!(scan(outside).unsafe_unclassified, 0);
        let after = "macro_rules! m { () => { 1 } }\ntype P = unsafe fn();\n";
        assert_eq!(scan(after).unsafe_unclassified, 0);
    }

    #[test]
    fn unbalanced_braces_are_counted_not_guessed() {
        let s = scan("fn a() { if x {\n");
        assert!(s.items.is_empty());
        assert_eq!(s.unparsed, 1);
    }

    // ---- scheduled scanner defects 8, 9, 10, 11 ----

    #[test]
    fn braces_inside_generics_are_not_the_function_body() {
        let s = "fn f<T: Fn() -> Vec<{ N }>>() { a(); }\n\
                 fn g() where T: A<{ 1 + 2 }> { b(); }\n\
                 fn h<const N: usize>(x: [u8; { N }]) -> [u8; { N }] { c(); }\n\
                 fn k() -> Result<[u8; { N }], E> where [u8; { N }]: Sized { d(); }\n\
                 impl S<{ 3 }> { fn m(&self) { e(); } }\n";
        let v = fns(s);
        let names: Vec<_> = v.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["f", "g", "h", "k", "m"]);
        for (item, body) in v.iter().zip(["a", "b", "c", "d", "e"]) {
            let plain = fns(&format!("fn q() {{ {body}(); }}"));
            assert_eq!(item.fp, plain[0].fp, "{}", item.name);
        }
        let u = of(
            "unsafe fn u<T: A<{ N }>>() {\n    x();\n}\n",
            UnsafeKind::Fn,
        );
        assert_eq!(u[0].end_line, 3);
        let t = fns("#[test]\nfn t<T: A<{ N }>>() { x.unwrap(); }\nfn after() {}\n");
        assert!((t[0].test, t[0].unwraps) == (true, 1) && !t[1].test);
    }

    #[test]
    fn a_comparison_or_arrow_in_a_header_does_not_hide_the_body() {
        let s = "fn a() -> impl Fn(u8) -> u8 { b(); }\nfn c() -> Option<Box<dyn Fn() -> u8>> { d(); }\n\
                 const X: bool = 1 < 2;\nfn e() { f(); }\n";
        let v = fns(s);
        assert_eq!(v.len(), 3);
        assert_eq!(v[2].end_line, 4);
    }

    #[test]
    fn non_ascii_names_are_whole_and_raw_identifiers_are_read() {
        let s = "fn größe() { größe(); }\nfn r#fn() { r#fn(); }\nfn 名前(x: u8) { let é = 1; }\n\
                 unsafe fn ünsafe() {}\nfn after() {}\nlet x = r#fn + 1;\n";
        let v = fns(s);
        let names: Vec<_> = v.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["größe", "r#fn", "名前", "ünsafe", "after"]);
        assert!(v[0].recursive && v[1].recursive && !v[2].recursive);
        let u = of(s, UnsafeKind::Fn);
        assert_eq!(u[0].name, "ünsafe");
        // a name that merely ends in a keyword is not a keyword
        assert!(fns("fn a() { let éfn = 1; let s = 2; }").len() == 1);
        assert!(fns("fn a() { let ünsafe = 1; let b = { 2 }; }").len() == 1);
        assert!(scan("let ünsafe = { 1 };").items.is_empty());
    }

    #[test]
    fn c_raw_strings_hide_braces_and_unsafe() {
        let s = "fn a() { let s = cr#\"x \" { unsafe { y\"#; let t = cr\"}\"; let u = c\"{\"; }\nfn b() {}\n";
        let v = scan(s);
        let names: Vec<_> = v.items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["a", "b"]);
        assert_eq!(v.items[0].end_line, 1);
        assert_eq!((v.unparsed, v.unsafe_unclassified), (0, 0));
    }

    #[test]
    fn test_attributes_with_cfg_predicates_and_paths() {
        let s = "#[cfg(all(test, feature = \"x\"))]\nfn a() {}\n#[cfg( test )]\nfn b() {}\n\
                 #[tokio::test]\nasync fn c() {}\n#[tokio::test(flavor = \"multi_thread\")]\nasync fn d() {}\n\
                 #[async_std::test]\nfn e() {}\n#[cfg(not(test))]\nfn f() {}\n\
                 #[cfg(any(test, feature = \"x\"))]\nfn g() {}\n#[cfg(all(not(test), unix))]\nfn h() {}\n\
                 #[cfg(feature = \"test\")]\nfn i() {}\n#[cfg(any(test, test))]\nfn j() {}\n\
                 #[cfg(all(unix, any(test, windows)))]\nfn k() {}\n#[cfg(all(unix, all(test)))]\nfn l() {}\n\
                 #[cfg_attr(test, derive(Debug))]\nfn m() {}\n#[rstest]\nfn n() {}\n\
                 #[cfg(not(all(test, unix)))]\nfn o() {}\nfn z() {}\n";
        let v = fns(s);
        let got: Vec<(&str, bool)> = v.iter().map(|i| (i.name.as_str(), i.test)).collect();
        let want = [
            ("a", true),
            ("b", true),
            ("c", true),
            ("d", true),
            ("e", true),
            ("f", false),
            ("g", false),
            ("h", false),
            ("i", false),
            ("j", true),
            ("k", false),
            ("l", true),
            ("m", false),
            ("n", false),
            ("o", false),
            ("z", false),
        ];
        assert_eq!(got, want);
    }

    #[test]
    fn qualified_recursion_is_counted_only_for_the_own_type() {
        let s = "impl Foo { fn name(&self) { Foo::name(self); } fn two(&self) { Self::two(self); }\n\
                 fn three() { Bar::three(); } fn four() { Foo::four() } fn len(&self) -> usize { self.inner.len() }\n\
                 fn seven() { m::Foo::seven(); } fn eight() { fn nine() { Foo::nine(); } } }\n\
                 impl<T: Clone> Tr for &'a Wrapper<T> where T: Copy { fn five() { Wrapper::five() } }\n\
                 fn six() { Foo::six(); }\n\
                 impl Foo { fn ten(&self) { self.ten(); } fn eleven(&self) { x.eleven(); } }\n\
                 fn twelve(x: impl Fn()) { Foo::twelve(); }\n";
        let v = fns(s);
        let got: Vec<(&str, bool)> = v.iter().map(|i| (i.name.as_str(), i.recursive)).collect();
        let want = [
            ("name", true),
            ("two", true),
            ("three", false),
            ("four", true),
            ("len", false),
            ("seven", false),
            ("eight", false),
            ("nine", false),
            ("five", true),
            ("six", false),
            ("ten", true),
            ("eleven", false),
            ("twelve", false),
        ];
        assert_eq!(got, want);
    }

    // ---- scheduled scanner defect 7: work caps ----

    fn nested(depth: usize) -> String {
        let mut s = "fn a() {".repeat(depth);
        s.push_str(&"}".repeat(depth));
        s
    }

    #[test]
    fn a_body_budget_stops_nested_work_and_counts_what_it_left() {
        let s = nested(200);
        let small = Limits {
            body_work: 4_000,
            ..Limits::DEFAULT
        };
        let capped = scan_with(&s, &small);
        assert!(capped.skipped > 0 && !capped.items.is_empty());
        assert_eq!(capped.items.len() + capped.skipped, 200);
        let whole = scan(&s);
        assert_eq!(
            (whole.items.len(), whole.skipped, whole.unparsed),
            (200, 0, 0)
        );
    }

    #[test]
    fn nesting_past_the_cap_is_counted_not_followed() {
        let s = nested(MAX_NEST + 500);
        let small = Limits {
            body_work: 1 << 20,
            ..Limits::DEFAULT
        };
        let sc = scan_with(&s, &small);
        assert!(sc.skipped >= 500, "{}", sc.skipped);
        assert!(sc.items.len() <= MAX_NEST);
        assert_eq!(sc.unparsed, 0);
    }

    #[test]
    fn header_scans_have_a_budget() {
        // 20,000 unclosed `fn f(` would each scan to the end of the file: quadratic work.
        let s = "fn f( ".repeat(20_000);
        let small = Limits {
            head_work: 1 << 20,
            ..Limits::DEFAULT
        };
        let sc = scan_with(&s, &small);
        assert!(sc.skipped > 0 && sc.items.is_empty());
        // and a flood of attributes with no body behind them
        let t = "#[test] ".repeat(20_000);
        assert!(scan_with(&t, &small).skipped > 0);
        // with the default budget the same input still ends
        assert!(scan(&s).skipped > 0);
    }

    #[test]
    fn a_source_over_the_size_cap_is_skipped_whole_and_counted() {
        let lim = Limits {
            max_source: 10,
            ..Limits::DEFAULT
        };
        let sc = scan_with("fn a() {}\nfn b() {}\n", &lim);
        assert!(sc.items.is_empty());
        assert_eq!(sc.skipped, 1);
        assert_eq!(scan_with("fn a() {}", &lim).skipped, 0);
    }

    #[test]
    fn many_items_in_one_file_stay_linear() {
        let one = "fn a() { unsafe { x() } }\n";
        let s = one.repeat(10_000);
        let sc = scan(&s);
        assert_eq!(sc.items.len(), 20_000);
        assert_eq!(sc.skipped, 0);
        let over = "unsafe { x() }\n".repeat(MAX_UNSAFE + 5);
        let sc = scan(&over);
        assert_eq!((sc.items.len(), sc.skipped), (MAX_UNSAFE, 5));
    }

    // ---- no panic, no hang on hostile input ----

    struct Xorshift(u64);

    impl Xorshift {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            usize::try_from(self.next() % u64::try_from(n).unwrap()).unwrap()
        }
    }

    const FRAGMENTS: [&str; 44] = [
        "fn ",
        "unsafe ",
        "{",
        "}",
        "(",
        ")",
        "<",
        ">",
        "[",
        "]",
        "\"",
        "'",
        "r#\"",
        "\"#",
        "/*",
        "*/",
        "//",
        "#[test]",
        "#[cfg(",
        "all(test, x)",
        "not(test)",
        "impl ",
        "größe",
        "r#fn",
        "cr\"",
        "cr#\"",
        "c\"",
        "->",
        "::",
        ";",
        "\n",
        "#[no_mangle]",
        "extern \"C\" {",
        "名前",
        "unsafe fn f() { unsafe { x() } }",
        "fn a<T: Fn() -> Vec<{ N }>>() {",
        "impl<T> Tr for Foo<T> {",
        "Self::a(",
        "self.a(",
        "\\",
        "#[tokio::test]",
        "\u{fffd}",
        "é",
        "r#unsafe",
    ];

    fn fuzz_source(rng: &mut Xorshift) -> String {
        let mut bytes: Vec<u8> = vec![];
        for _ in 0..rng.below(120) {
            if rng.below(10) < 7 {
                bytes.extend_from_slice(FRAGMENTS[rng.below(FRAGMENTS.len())].as_bytes());
            } else {
                bytes.push(u8::try_from(rng.below(256)).unwrap());
            }
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }

    #[test]
    fn two_thousand_pseudo_random_sources_end_without_a_panic() {
        let mut rng = Xorshift(0x9e37_79b9_7f4a_7c15);
        let small = Limits {
            max_source: 4096,
            head_work: 5_000,
            body_work: 20_000,
        };
        for n in 0..2000 {
            let s = fuzz_source(&mut rng);
            let m = mask(&s);
            assert_eq!((m.bare.len(), m.code.len()), (s.len(), s.len()), "case {n}");
            for sc in [scan(&s), scan_with(&s, &small)] {
                for it in &sc.items {
                    assert!(it.line >= 1 && it.end_line >= it.line, "case {n}: {s:?}");
                }
            }
        }
    }
}

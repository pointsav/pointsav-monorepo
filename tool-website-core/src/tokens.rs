// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! `tokens check`: find values written out in a stylesheet that a token already defines. Read-only.
//!
//! A token is a CSS custom property (`--name: value;`) in the token file. A literal is a colour
//! (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `rgba()`, `hsl()`, `hsla()`) or a length with
//! the unit `px`, `rem` or `em`, written as a value outside the token file.
//!
//! This is a scanner, not a CSS parser. What it does:
//! - comments, the inside of strings and the inside of an unquoted `url(...)` are blanked first, so
//!   nothing in them is read;
//! - a declaration is the text from `{`, `;` or `}` to the next `;` or `}`, inside a block, with a
//!   `:` after a plain name. `@font-face`, `@media` and other blocks are entered the same way;
//! - the value is split at spaces, commas and `/` at the top level, and each piece is tested: a
//!   whole colour function, a hex colour, or a number with a unit. `!important` ends the value;
//! - `var(--a, fallback)` is entered: the name is a use, the fallback is read as more pieces;
//! - every `var(--x)` anywhere in a value is counted, also inside `calc()`.
//!
//! What it does not cover: the condition of `@media` and other at-rules (only declarations are
//! read), anything inside `calc()`, `color-mix()`, gradients or any other function than the colour
//! functions and `var()`, a token whose value is several pieces (`1px solid #000`: it matches no
//! single literal), selectors, and numbers written differently (`0.5em` and `.5em` are two values;
//! so are `rgb(1,2,3)` and `rgb(1 2 3)`). A custom property outside the token file counts as
//! defined for `var()` references; it is not a token for matching. The token file itself is not
//! scanned for literals. A file that is not UTF-8 is counted as unreadable and not scanned.

// A byte scanner: `i`, `j`, `k`, `m` are positions and the masked text. `inline(always)` keeps the
// byte helpers cheap in a debug build, where the 5 MB speed test runs.
#![allow(clippy::many_single_char_names, clippy::inline_always)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use tool_precedent_core::tree::Root;
use tool_precedent_core::walk::{walk, Opts};

/// Longest literal shown by `--names`.
const SHOW: usize = 80;

#[inline(always)]
fn at(b: &[u8], i: usize) -> u8 {
    b.get(i).copied().unwrap_or(0)
}

#[inline(always)]
fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'-' || c == b'_' || c >= 0x80
}

#[inline(always)]
fn starts_ci(b: &[u8], i: usize, word: &[u8]) -> bool {
    b.get(i..i + word.len())
        .is_some_and(|w| w.eq_ignore_ascii_case(word))
}

fn blank(out: &mut [u8], from: usize, to: usize) {
    if let Some(s) = out.get_mut(from..to) {
        for c in s {
            if *c != b'\n' {
                *c = b' ';
            }
        }
    }
}

/// Blank comments, the inside of strings and the inside of an unquoted `url(...)`. Same length,
/// newlines kept, so an offset in the result is an offset in the source.
fn mask(src: &[u8]) -> Vec<u8> {
    let mut out = src.to_vec();
    let n = src.len();
    let mut i = 0;
    while i < n {
        let c = at(src, i);
        if !matches!(c, b'/' | b'"' | b'\'' | b'u' | b'U') {
            i += 1;
        } else if c == b'/' && at(src, i + 1) == b'*' {
            let mut j = i + 2;
            while j < n && !(at(src, j) == b'*' && at(src, j + 1) == b'/') {
                j += 1;
            }
            let end = (j + 2).min(n);
            blank(&mut out, i, end);
            i = end;
        } else if c == b'"' || c == b'\'' {
            let mut j = i + 1;
            while j < n {
                let d = at(src, j);
                if d == b'\\' {
                    j += 2;
                    continue;
                }
                if d == c || d == b'\n' {
                    break;
                }
                j += 1;
            }
            let j = j.min(n);
            blank(&mut out, i + 1, j);
            i = if at(src, j) == c { j + 1 } else { j };
        } else if (c | 0x20) == b'u'
            && starts_ci(src, i, b"url(")
            && !(i > 0 && is_ident(at(src, i - 1)))
        {
            let mut j = i + 4;
            while at(src, j).is_ascii_whitespace() && j < n {
                j += 1;
            }
            if at(src, j) == b'"' || at(src, j) == b'\'' {
                i = j;
            } else {
                let mut k = j;
                while k < n && at(src, k) != b')' {
                    k += 1;
                }
                blank(&mut out, j, k);
                i = k;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Lower case, spaces collapsed, no space next to `(`, `)` or `,`; a whole `#rgb` or `#rgba` is
/// written as `#rrggbb` or `#rrggbbaa`.
fn normalise(text: &str) -> String {
    let mut out = String::new();
    let mut pending = false;
    for ch in text.trim().chars() {
        if ch.is_whitespace() {
            pending = true;
            continue;
        }
        let tight = matches!(ch, '(' | ')' | ',') || out.ends_with(['(', ',']);
        if pending && !tight && !out.is_empty() {
            out.push(' ');
        }
        pending = false;
        out.push(ch.to_ascii_lowercase());
    }
    if let Some(h) = out.strip_prefix('#') {
        if matches!(h.len(), 3 | 4) && h.bytes().all(|c| c.is_ascii_hexdigit()) {
            let mut long = String::from("#");
            for c in h.chars() {
                long.push(c);
                long.push(c);
            }
            return long;
        }
    }
    out
}

/// A hex colour or a length, already known to be one: lower case, `#rgb` written long.
fn norm_word(w: &[u8]) -> String {
    let long = matches!(w.len(), 4 | 5) && w.first() == Some(&b'#');
    let mut out: Vec<u8> = Vec::with_capacity(w.len() * 2);
    for (k, c) in w.iter().enumerate() {
        let c = c.to_ascii_lowercase();
        out.push(c);
        if long && k > 0 {
            out.push(c);
        }
    }
    String::from_utf8(out).unwrap_or_default()
}

fn hex_colour(w: &[u8]) -> bool {
    w.first() == Some(&b'#')
        && matches!(w.len(), 4 | 5 | 7 | 9)
        && w.iter().skip(1).all(u8::is_ascii_hexdigit)
}

fn length(w: &[u8]) -> bool {
    let mut i = 0;
    if matches!(at(w, 0), b'+' | b'-') {
        i = 1;
    }
    let (mut digits, mut dots) = (0, 0);
    while i < w.len() {
        let c = at(w, i);
        if c.is_ascii_digit() {
            digits += 1;
        } else if c == b'.' {
            dots += 1;
        } else {
            break;
        }
        i += 1;
    }
    let unit = w.get(i..).unwrap_or(&[]);
    digits > 0
        && dots <= 1
        && ["px", "rem", "em"]
            .iter()
            .any(|u| unit.eq_ignore_ascii_case(u.as_bytes()))
}

fn colour_fn(name: &[u8]) -> bool {
    ["rgb", "rgba", "hsl", "hsla"]
        .iter()
        .any(|f| name.eq_ignore_ascii_case(f.as_bytes()))
}

#[inline(always)]
fn is_stop(c: u8) -> bool {
    c.is_ascii_whitespace() || matches!(c, b',' | b'/' | b'(' | b')' | b'!' | b'"' | b'\'')
}

/// Index of the `)` that closes the `(` at `open`, before `end`.
fn match_paren(m: &[u8], open: usize, end: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = open;
    while i < end {
        match at(m, i) {
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn lossy(m: &[u8], from: usize, to: usize) -> String {
    String::from_utf8_lossy(m.get(from..to).unwrap_or(&[])).into_owned()
}

/// A literal found in a value: where it is, as written, and normalised.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lit {
    pub line: usize,
    pub shown: String,
    pub norm: String,
}

/// What one file holds.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Scan {
    /// Custom properties defined, with the value normalised (token file only).
    pub defs: Vec<(String, String)>,
    /// Names of custom properties defined in a file that is not the token file.
    pub local: Vec<String>,
    /// Every `var(--name)`: name and line.
    pub uses: Vec<(String, usize)>,
    /// Literals outside the token file.
    pub lits: Vec<Lit>,
}

struct Ctx<'a> {
    m: &'a [u8],
    nl: &'a [usize],
    /// Keep the line and the text as written. Off: only the counts are needed.
    detail: bool,
}

impl Ctx<'_> {
    fn line(&self, off: usize) -> usize {
        if self.detail {
            self.nl.partition_point(|&p| p < off) + 1
        } else {
            0
        }
    }

    fn lits(&self, s: usize, e: usize, out: &mut Vec<Lit>) {
        let m = self.m;
        let mut i = s;
        while i < e {
            let c = at(m, i);
            if c.is_ascii_whitespace() || matches!(c, b',' | b'/' | b')' | b'"' | b'\'') {
                i += 1;
                continue;
            }
            if c == b'!' {
                break;
            }
            let mut j = i;
            while j < e && !is_stop(at(m, j)) {
                j += 1;
            }
            if j < e && at(m, j) == b'(' {
                let name = m.get(i..j).unwrap_or(&[]);
                if name.is_empty() || name.eq_ignore_ascii_case(b"var") {
                    i = j + 1;
                    continue;
                }
                let Some(close) = match_paren(m, j, e) else {
                    break;
                };
                self.paren_lit(name, i, close, out);
                i = close + 1;
                continue;
            }
            self.word_lit(i, j, out);
            i = j.max(i + 1);
        }
    }

    /// Record a colour function such as `rgb(...)` spanning `i..=close`.
    fn paren_lit(&self, name: &[u8], i: usize, close: usize, out: &mut Vec<Lit>) {
        if colour_fn(name) {
            let text = lossy(self.m, i, close + 1);
            out.push(Lit {
                line: self.line(i),
                shown: if self.detail {
                    text.chars().take(SHOW).collect()
                } else {
                    String::new()
                },
                norm: normalise(&text),
            });
        }
    }

    /// Record the plain word `i..j` when it is a hex colour or a length.
    fn word_lit(&self, i: usize, j: usize, out: &mut Vec<Lit>) {
        let m = self.m;
        let w = m.get(i..j).unwrap_or(&[]);
        let first = at(w, 0);
        if (first == b'#'
            || first == b'.'
            || first == b'+'
            || first == b'-'
            || first.is_ascii_digit())
            && (hex_colour(w) || length(w))
        {
            out.push(Lit {
                line: self.line(i),
                norm: norm_word(w),
                shown: if self.detail {
                    lossy(m, i, j)
                } else {
                    String::new()
                },
            });
        }
    }

    fn uses(&self, s: usize, e: usize, out: &mut Vec<(String, usize)>) {
        let m = self.m;
        let mut i = s;
        while i + 4 <= e {
            if (at(m, i) | 0x20) == b'v'
                && starts_ci(m, i, b"var(")
                && !(i > s && is_ident(at(m, i - 1)))
            {
                let mut k = i + 4;
                while k < e && at(m, k).is_ascii_whitespace() {
                    k += 1;
                }
                if at(m, k) == b'-' && at(m, k + 1) == b'-' {
                    let mut x = k + 2;
                    while x < e && is_ident(at(m, x)) {
                        x += 1;
                    }
                    out.push((lossy(m, k, x), self.line(k)));
                    i = x;
                    continue;
                }
                i += 4;
                continue;
            }
            i += 1;
        }
    }

    fn decl(&self, s: usize, e: usize, token_file: bool, scan: &mut Scan) {
        let Some(seg) = self.m.get(s..e) else {
            return;
        };
        let Some(colon) = seg.iter().position(|&c| c == b':') else {
            return;
        };
        let prop = String::from_utf8_lossy(seg.get(..colon).unwrap_or(&[]))
            .trim()
            .to_string();
        if prop.is_empty() || !prop.bytes().all(is_ident) {
            return;
        }
        let (vs, ve) = (s + colon + 1, e);
        if prop.starts_with("--") {
            if token_file {
                let value = lossy(self.m, vs, ve);
                let value = value.split('!').next().unwrap_or("");
                scan.defs.push((prop, normalise(value)));
            } else {
                scan.local.push(prop);
            }
        }
        self.uses(vs, ve, &mut scan.uses);
        if !token_file {
            self.lits(vs, ve, &mut scan.lits);
        }
    }
}

/// Scan the bytes of one stylesheet. Never panics; a lone brace or an unterminated comment only
/// ends the useful text sooner.
#[must_use]
pub fn scan(src: &[u8], token_file: bool) -> Scan {
    scan_with(src, token_file, true)
}

/// As [`scan`]; with `detail` off no line number or written text is kept (lines read 0).
#[must_use]
pub fn scan_with(src: &[u8], token_file: bool, detail: bool) -> Scan {
    let m = mask(src);
    let nl: Vec<usize> = if detail {
        src.iter()
            .enumerate()
            .filter(|(_, &c)| c == b'\n')
            .map(|(i, _)| i)
            .collect()
    } else {
        Vec::new()
    };
    let cx = Ctx {
        m: &m,
        nl: &nl,
        detail,
    };
    let mut out = Scan::default();
    let (mut depth, mut paren, mut start) = (0usize, 0usize, 0usize);
    for (i, &c) in m.iter().enumerate() {
        match c {
            b'(' => paren += 1,
            b')' => paren = paren.saturating_sub(1),
            b'{' => {
                depth += 1;
                paren = 0;
                start = i + 1;
            }
            b'}' => {
                if depth > 0 {
                    cx.decl(start, i, token_file, &mut out);
                }
                depth = depth.saturating_sub(1);
                paren = 0;
                start = i + 1;
            }
            b';' if paren == 0 => {
                if depth > 0 {
                    cx.decl(start, i, token_file, &mut out);
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    if depth > 0 {
        cx.decl(start, m.len(), token_file, &mut out);
    }
    out
}

/// The counts of one check.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub files_read: usize,
    pub unreadable: usize,
    /// Files named by `--exclude` and so not read.
    pub excluded: usize,
    /// Custom property definitions in the token file, and distinct names among them.
    pub definitions: usize,
    pub distinct: usize,
    /// Names defined only outside the token file.
    pub local_only: usize,
    pub literals: usize,
    /// Literals that equal a token's value: they should be `var(--name)`.
    pub should_be_var: usize,
    pub no_token: usize,
    pub uses: usize,
    pub broken: usize,
    /// One line per finding, `file:line  text  -> answer`.
    pub names: Vec<String>,
}

impl Report {
    /// True when nothing should be changed.
    #[must_use]
    pub fn clean(&self) -> bool {
        self.should_be_var == 0 && self.broken == 0
    }

    #[must_use]
    pub fn text(&self, names: bool) -> String {
        let mut s = format!(
            "files read: {} ({} unreadable)\ncustom properties defined in the token file: {} ({} names)\n  defined only elsewhere: {}\nliterals: {}\n  equal to a token (should be var(--name)): {}\n  no matching token: {}\nvar() uses: {}\n  broken (name not defined): {}\n",
            self.files_read,
            self.unreadable,
            self.definitions,
            self.distinct,
            self.local_only,
            self.literals,
            self.should_be_var,
            self.no_token,
            self.uses,
            self.broken
        );
        if self.excluded > 0 {
            let _ = writeln!(s, "excluded by --exclude (not read): {}", self.excluded);
        }
        if names {
            for l in &self.names {
                let _ = writeln!(s, "  {l}");
            }
        }
        s
    }
}

fn files_of(dir: &Path) -> Result<Vec<String>, String> {
    let root = Root::new(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let opts = Opts {
        exts: &["css"],
        keep: &[],
    };
    walk(&root, "", &opts)
        .map(|w| w.files)
        .map_err(|e| e.to_string())
}

/// Map each defined value to its smallest token name, and collect all defined names.
fn index_defs(tscan: &Scan) -> (BTreeMap<String, String>, BTreeSet<String>) {
    let mut by_value: BTreeMap<String, String> = BTreeMap::new();
    let mut defined: BTreeSet<String> = BTreeSet::new();
    for (name, value) in &tscan.defs {
        defined.insert(name.clone());
        by_value
            .entry(value.clone())
            .and_modify(|n| {
                if name < n {
                    n.clone_from(name);
                }
            })
            .or_insert_with(|| name.clone());
    }
    (by_value, defined)
}

/// Scan every `.css` file under `dir` except the token file; count files read and unreadable.
fn scan_css_files(
    dir: &Path,
    token_canon: &Path,
    exclude: &[String],
    detail: bool,
    r: &mut Report,
) -> Result<Vec<(String, Scan)>, String> {
    let mut scans: Vec<(String, Scan)> = Vec::new();
    let files = files_of(dir)?;
    let wanted: BTreeSet<&str> = exclude
        .iter()
        .map(|e| e.strip_prefix("./").unwrap_or(e))
        .collect();
    // a name that matches no file is a typo, and a typo must not switch a check off quietly
    if let Some(bad) = wanted.iter().find(|w| !files.iter().any(|f| f == *w)) {
        return Err(format!(
            "--exclude {bad}: no such .css file under {} (give the path as the findings print it)",
            dir.display()
        ));
    }
    for rel in files {
        let path = dir.join(&rel);
        if fs::canonicalize(&path).is_ok_and(|c| c == token_canon) {
            continue;
        }
        if wanted.contains(rel.as_str()) {
            r.excluded += 1;
            continue;
        }
        match fs::read(&path) {
            Ok(b) if std::str::from_utf8(&b).is_ok() => {
                r.files_read += 1;
                scans.push((rel, scan_with(&b, false, detail)));
            }
            _ => r.unreadable += 1,
        }
    }
    Ok(scans)
}

/// Add one file's literals and `var()` uses to the report.
fn tally_file(
    file: &str,
    sc: &Scan,
    by_value: &BTreeMap<String, String>,
    defined: &BTreeSet<String>,
    local: &BTreeSet<&str>,
    detail: bool,
    r: &mut Report,
) {
    for l in &sc.lits {
        r.literals += 1;
        let answer = if let Some(t) = by_value.get(&l.norm) {
            r.should_be_var += 1;
            t.clone()
        } else {
            r.no_token += 1;
            "(no token)".to_string()
        };
        if detail {
            r.names
                .push(format!("{file}:{}  {}  -> {answer}", l.line, l.shown));
        }
    }
    for (name, line) in &sc.uses {
        r.uses += 1;
        if !defined.contains(name) && !local.contains(name.as_str()) {
            r.broken += 1;
            if detail {
                r.names
                    .push(format!("{file}:{line}  var({name})  -> not defined"));
            }
        }
    }
}

/// Check every `.css` file under `dir` against the tokens in `tokens` (default `dir/tokens.css`).
///
/// # Errors
/// The folder cannot be read, or the token file cannot be read as UTF-8 text.
pub fn check(dir: &Path, tokens: Option<&Path>) -> Result<Report, String> {
    check_with(dir, tokens, true)
}

/// As [`check`]; with `names` off the findings are only counted and `Report::names` stays empty.
///
/// # Errors
/// As [`check`].
pub fn check_with(dir: &Path, tokens: Option<&Path>, detail: bool) -> Result<Report, String> {
    check_excluding(dir, tokens, detail, &[])
}

/// As [`check_with`], not reading the `.css` files named in `exclude`. Each is a path under `dir`
/// written as the findings print it (`a/b.css`, forward slashes). A name that matches no `.css`
/// file under `dir` is an error, so a misspelt exclusion cannot quietly stop a file being checked.
/// The token file is never read as a stylesheet, whether named or not.
///
/// # Errors
/// As [`check`], or an `exclude` name matches no file.
pub fn check_excluding(
    dir: &Path,
    tokens: Option<&Path>,
    detail: bool,
    exclude: &[String],
) -> Result<Report, String> {
    let token_path = tokens.map_or_else(|| dir.join("tokens.css"), Path::to_path_buf);
    let token_canon = fs::canonicalize(&token_path)
        .map_err(|e| format!("token file {}: {e}", token_path.display()))?;
    let token_bytes =
        fs::read(&token_canon).map_err(|e| format!("token file {}: {e}", token_path.display()))?;
    if std::str::from_utf8(&token_bytes).is_err() {
        return Err(format!(
            "token file {}: not UTF-8 text",
            token_path.display()
        ));
    }
    let tscan = scan_with(&token_bytes, true, detail);
    let (by_value, defined) = index_defs(&tscan);
    let mut r = Report {
        files_read: 1,
        definitions: tscan.defs.len(),
        distinct: defined.len(),
        ..Report::default()
    };
    let mut scans = scan_css_files(dir, &token_canon, exclude, detail, &mut r)?;
    let label = token_path.display().to_string();
    scans.insert(0, (label, tscan));
    let mut local: BTreeSet<&str> = BTreeSet::new();
    for (_, sc) in &scans {
        local.extend(sc.local.iter().map(String::as_str));
    }
    r.local_only = local.iter().filter(|n| !defined.contains(**n)).count();
    for (file, sc) in &scans {
        tally_file(file, sc, &by_value, &defined, &local, detail, &mut r);
    }
    Ok(r)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::testutil::{put, scratch};

    /// CPU seconds of this thread where Linux says so, else wall seconds: a loaded machine
    /// stretches wall time, not the work.
    fn cpu_secs() -> f64 {
        fs::read_to_string("/proc/thread-self/schedstat")
            .ok()
            .and_then(|t| t.split_whitespace().next()?.parse::<f64>().ok())
            .map_or_else(
                || {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0.0, |d| d.as_secs_f64())
                },
                |ns| ns / 1e9,
            )
    }

    const TOK: &str =
        ":root { --accent: #1a4480; --pad: 8px; --bg: rgba(0, 0, 0, 0.5); --gap: 0.5em; }";

    fn run(css: &str) -> Report {
        let d = scratch();
        put(&d, "tokens.css", TOK);
        put(&d, "app.css", css);
        check(&d, None).unwrap()
    }

    fn lits(css: &str) -> Vec<String> {
        scan(css.as_bytes(), false)
            .lits
            .into_iter()
            .map(|l| l.norm)
            .collect()
    }

    #[test]
    fn a_literal_equal_to_a_token_should_be_var() {
        let r = run("a { color: #1a4480; padding: 8px; margin: 3px; }");
        assert_eq!((r.literals, r.should_be_var, r.no_token), (3, 2, 1));
        assert!(!r.clean());
    }

    #[test]
    fn another_form_of_the_same_value_matches() {
        let d = scratch();
        put(
            &d,
            "tokens.css",
            ":root{--w:#FFF;--c:RGBA( 0 , 0 , 0 , 0.5 );}",
        );
        put(&d, "a.css", "a{color:#ffffff;b:#FfF;c:rgba(0,0,0,0.5);}");
        let r = check(&d, None).unwrap();
        assert_eq!((r.literals, r.should_be_var), (3, 3));
        let again = check(&d, None).unwrap();
        assert!(again
            .names
            .iter()
            .all(|l| l.ends_with("--w") || l.ends_with("--c")));
    }

    #[test]
    fn colour_forms_and_lengths_are_recognised() {
        let v = lits("a{b:#abc;c:#abcd;d:#aabbcc;e:#aabbccdd;f:#abcde;g:rgb(1 2 3);h:hsl(1,2%,3%);i:hsla(1,2%,3%,.5);j:1px;k:-.5rem;l:2EM;m:0;n:1.5;o:10pt;p:50%;q:1.2.3px;}");
        assert_eq!(
            v,
            [
                "#aabbcc",
                "#aabbccdd",
                "#aabbcc",
                "#aabbccdd",
                "rgb(1 2 3)",
                "hsl(1,2%,3%)",
                "hsla(1,2%,3%,.5)",
                "1px",
                "-.5rem",
                "2em"
            ]
        );
    }

    #[test]
    fn a_broken_var_is_found_and_a_defined_one_is_not() {
        let r = run("a { color: var(--accent); b: var(--nope); c: var( --nope2 , 3px ); }");
        assert_eq!((r.uses, r.broken), (3, 2));
        assert!(!r.clean());
    }

    #[test]
    fn a_name_defined_outside_the_token_file_is_not_broken() {
        let r = run(":root { --local: 1; } a { b: var(--local); c: var(--pad); }");
        assert_eq!((r.broken, r.local_only), (0, 1));
        assert!(r.clean());
    }

    #[test]
    fn nested_var_with_fallback() {
        let r = run("a { b: var(--x, var(--accent, #123456)); c: var(--pad, 8px); }");
        assert_eq!(r.uses, 3);
        assert_eq!(r.broken, 1);
        assert_eq!((r.literals, r.should_be_var, r.no_token), (2, 1, 1));
    }

    #[test]
    fn comments_strings_and_urls_are_not_read() {
        let v = lits("/* color: #fff; var(--zz) */ a { content: \"#fff 8px\"; b: url(x#fff.png?8px); c: url( 'a#abc' ); d: #abc /* 3px */; }");
        assert_eq!(v, ["#aabbcc"]);
        let r = run("a { /* var(--gone) */ b: \"var(--gone)\"; }");
        assert_eq!((r.uses, r.broken), (0, 0));
    }

    #[test]
    fn important_and_font_face_are_handled() {
        let v = lits("@font-face { font-family: X; src: url(a.woff2) format(\"woff2\"); unicode-range: U+0-7F; font-size: 12px !important; margin: 4px!important 9px; }");
        assert_eq!(v, ["12px", "4px"]);
    }

    #[test]
    fn shorthand_pieces_are_each_tested() {
        let v = lits("a { border: 1px solid #000; font: 12px/1.5 Arial; margin: 0 4px, 5px; background: linear-gradient(#fff, #000); width: calc(1px + 2px); }");
        assert_eq!(v, ["1px", "#000000", "12px", "4px", "5px"]);
    }

    #[test]
    fn media_conditions_are_not_literals() {
        let v = lits("@media (min-width: 40px) { a { b: 2px; } } @import url(x.css);");
        assert_eq!(v, ["2px"]);
    }

    #[test]
    fn odd_input_does_not_panic() {
        for s in [
            "}",
            "{",
            "{{{{",
            "}}}}",
            "a{b:",
            "a{b:#",
            "a{b:rgb(",
            "a{b:rgb(1",
            "a{b:var(",
            "a{b:var(--",
            "/* never closed a{b:#fff}",
            "a{b:\"open #fff}",
            "a{b:url(",
            "a{b: ))) ((( 1px",
            ":",
            ";;;",
            "a{--:1}",
            "a{b:\u{e9}1px \u{e9}}",
            "",
        ] {
            let _ = scan(s.as_bytes(), false);
            let _ = scan(s.as_bytes(), true);
        }
        assert!(lits("/* never closed a{b:#fff}").is_empty());
        assert_eq!(lits("}} a{b:1px}"), ["1px"]);
    }

    #[test]
    fn lines_are_one_based_and_count_crlf_and_comments() {
        let r = run("a {\r\n  /* one\r\n two */\r\n  b: 3px;\r\n  c: var(--no);\r\n}\r\n");
        assert!(r
            .names
            .contains(&"app.css:4  3px  -> (no token)".to_string()));
        assert!(r
            .names
            .iter()
            .any(|l| l.starts_with("app.css:5  var(--no)")));
    }

    #[test]
    fn the_token_file_is_not_scanned_for_literals_but_its_vars_are_checked() {
        let d = scratch();
        put(
            &d,
            "tokens.css",
            ":root { --a: #fff; --b: var(--missing); --c: var(--a); }",
        );
        let r = check(&d, None).unwrap();
        assert_eq!((r.literals, r.uses, r.broken, r.files_read), (0, 2, 1, 1));
        assert_eq!((r.definitions, r.distinct), (3, 3));
    }

    #[test]
    fn a_token_defined_twice_counts_twice_and_names_the_first_by_name() {
        let d = scratch();
        put(
            &d,
            "tokens.css",
            ":root{--z:#111;--a:#111;--k:#222} [x]{--k:#333}",
        );
        put(&d, "a.css", "a{b:#111}");
        let r = check(&d, None).unwrap();
        assert_eq!((r.definitions, r.distinct), (4, 3));
        assert!(r.names.iter().any(|l| l.ends_with("-> --a")));
    }

    #[test]
    fn a_token_file_outside_the_folder_and_hidden_folders() {
        let d = scratch();
        let t = scratch();
        put(&t, "t.css", ":root{--a:1px}");
        put(&d, "a.css", "a{b:1px}");
        put(&d, ".hid/b.css", "a{b:1px}");
        put(&d, "sub/c.css", "a{b:var(--a)}");
        put(&d, "notes.txt", "1px");
        let r = check(&d, Some(&t.join("t.css"))).unwrap();
        assert_eq!((r.files_read, r.should_be_var, r.broken), (3, 1, 0));
    }

    #[test]
    fn a_file_that_is_not_utf8_is_unreadable_not_an_error() {
        let d = scratch();
        put(&d, "tokens.css", TOK);
        fs::write(d.join("bad.css"), [b'a', b'{', 0xff, 0xfe, b'}']).unwrap();
        let r = check(&d, None).unwrap();
        assert_eq!((r.files_read, r.unreadable), (1, 1));
        assert!(r.clean());
    }

    #[test]
    fn a_missing_or_bad_token_file_is_an_error() {
        let d = scratch();
        assert!(check(&d, None).is_err());
        fs::write(d.join("tokens.css"), [0xff, 0xfe]).unwrap();
        assert!(check(&d, None).is_err());
    }

    #[test]
    fn the_text_has_counts_and_names_only_on_request() {
        let r = run("a { color: #1a4480; }");
        let plain = r.text(false);
        assert!(plain.contains("literals: 1"));
        assert!(plain.contains("should be var(--name)): 1"));
        assert!(!plain.contains("app.css:1"));
        assert!(r.text(true).contains("app.css:1  #1a4480  -> --accent"));
    }

    #[test]
    fn five_megabytes_finish_in_three_seconds() {
        let unit = "a { color: #FFF; margin: 4px 8px; b: var(--c, #123); c: rgba(1,2,3,.5) } /* x #fff */\n";
        let big = unit.repeat(5_000_000 / unit.len());
        let t = cpu_secs();
        let s = scan_with(big.as_bytes(), false, false);
        assert!(s.lits.len() > 100_000);
        assert!(cpu_secs() - t < 3.0, "took {} s", cpu_secs() - t);
    }

    #[test]
    fn hostile_one_megabyte_inputs_finish_in_three_seconds() {
        let n = 250_000;
        let t = cpu_secs();
        for hard in [
            "a{b:".to_string() + &"1px ".repeat(n),
            "a{b:".to_string() + &"var(--a,".repeat(n / 2),
            "a{b:".to_string() + &"rgb(".repeat(n),
            "a{b:".to_string() + &"calc(".repeat(n),
            "/*".repeat(n * 2),
            "{".repeat(n * 4),
            "a{b:url(".repeat(n / 2),
            "a{b:\"".repeat(n / 2),
        ] {
            let _ = scan_with(hard.as_bytes(), false, false);
        }
        assert!(cpu_secs() - t < 3.0, "took {} s", cpu_secs() - t);
    }

    #[test]
    fn an_excluded_file_is_not_read_and_a_misspelt_name_is_an_error() {
        let d = scratch();
        put(&d, "tokens.css", TOK);
        put(&d, "a.css", ".x { color: #112233; }");
        put(
            &d,
            "sub/theme-local-overrides.css",
            ".y { color: #112233; width: 4px; }",
        );
        let all = check(&d, None).unwrap();
        let ex = ["sub/theme-local-overrides.css".to_string()];
        let r = check_excluding(&d, None, true, &ex).unwrap();
        assert_eq!((all.excluded, r.excluded), (0, 1));
        assert_eq!(r.files_read, all.files_read - 1);
        assert!(r.literals < all.literals);
        assert!(r
            .text(false)
            .contains("excluded by --exclude (not read): 1"));
        assert!(!all.text(false).contains("excluded"));
        // `./` is accepted; the token file named is not counted as excluded
        let ex2 = [
            "./sub/theme-local-overrides.css".to_string(),
            "tokens.css".to_string(),
        ];
        assert_eq!(check_excluding(&d, None, false, &ex2).unwrap().excluded, 1);
        // a name that matches nothing is refused, never ignored
        for bad in [
            "sub/theme-local-override.css",
            "A.css",
            "sub",
            "../a.css",
            "",
        ] {
            let e = check_excluding(&d, None, false, &[bad.to_string()]).unwrap_err();
            assert!(e.contains("no such .css file"), "{bad}: {e}");
        }
    }

    #[test]
    fn five_megabytes_through_check() {
        let d = scratch();
        put(&d, "tokens.css", TOK);
        let unit = "a { color: #1a4480; margin: 4px; b: var(--zz) }\n";
        put(&d, "big.css", &unit.repeat(5_000_000 / unit.len()));
        let t = cpu_secs();
        let r = check_with(&d, None, false).unwrap();
        assert!(r.should_be_var > 50_000 && r.broken > 50_000);
        assert!(cpu_secs() - t < 3.0, "took {} s", cpu_secs() - t);
    }
}

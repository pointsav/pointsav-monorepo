// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! Blank out comments and literals so braces and keywords can be found reliably.
//!
//! Two views of one source, both the same length in bytes as the source (newlines are kept, so
//! offsets and line numbers agree with the original):
//! - `code`: comments are blanked; string and character contents are kept (used for fingerprints,
//!   so two bodies that differ only in a comment are the same body).
//! - `bare`: comments and the insides of string and character literals are blanked (used to find
//!   keywords and match braces).
//!
//! A scanner, not a parser: it knows `//`, nested `/* */`, `"..."` (and the `b"..."` and `c"..."`
//! forms, which are plain strings behind a prefix), raw strings `r#"..."#` with the `b` and `c`
//! prefixes (`br#"..."#`, `cr#"..."#`), character literals and lifetimes. Nothing here recurses.

/// The two masked views of one source file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Masked {
    pub code: Vec<u8>,
    pub bare: Vec<u8>,
}

/// The byte at `i`, or 0 past the end.
#[must_use]
pub fn at(b: &[u8], i: usize) -> u8 {
    b.get(i).copied().unwrap_or(0)
}

#[must_use]
pub fn is_ident(c: u8) -> bool {
    // Any byte of a non-ASCII character counts as an identifier byte (`größe`, `名前`): a name is
    // then whole and never cut inside a character. Non-ASCII outside a literal or a comment is
    // an identifier character in Rust, so nothing else can occur there.
    c == b'_' || c.is_ascii_alphanumeric() || c >= 0x80
}

fn blank(v: &mut [u8], from: usize, to: usize) {
    let end = to.min(v.len());
    for x in v.iter_mut().take(end).skip(from) {
        if *x != b'\n' {
            *x = b' ';
        }
    }
}

fn line_end(b: &[u8], i: usize) -> usize {
    b.get(i..)
        .and_then(|s| s.iter().position(|&c| c == b'\n'))
        .map_or(b.len(), |p| i + p)
}

/// End (exclusive) of a block comment that starts at `i`; comments nest.
fn block_end(b: &[u8], i: usize) -> usize {
    let mut depth = 0usize;
    let mut j = i;
    while j < b.len() {
        if at(b, j) == b'/' && at(b, j + 1) == b'*' {
            depth += 1;
            j += 2;
        } else if at(b, j) == b'*' && at(b, j + 1) == b'/' {
            depth = depth.saturating_sub(1);
            j += 2;
            if depth == 0 {
                return j;
            }
        } else {
            j += 1;
        }
    }
    b.len()
}

/// End (exclusive) of a string literal whose opening quote is at `i`.
fn string_end(b: &[u8], i: usize) -> usize {
    let mut j = i + 1;
    while j < b.len() {
        match at(b, j) {
            b'\\' => j += 2,
            b'"' => return j + 1,
            _ => j += 1,
        }
    }
    b.len()
}

/// If a raw string starts at `i` (`r"`, `r#"`, `br"`, `cr"`, `cr#"`), its (end exclusive).
fn raw_string_end(b: &[u8], i: usize) -> Option<usize> {
    if i > 0 && is_ident(at(b, i - 1)) {
        return None;
    }
    let mut j = i;
    if matches!(at(b, j), b'b' | b'c') {
        j += 1;
    }
    if at(b, j) != b'r' {
        return None;
    }
    j += 1;
    let mut hashes = 0usize;
    while at(b, j) == b'#' {
        hashes += 1;
        j += 1;
    }
    if at(b, j) != b'"' {
        return None;
    }
    j += 1;
    while j < b.len() {
        if at(b, j) == b'"' && (1..=hashes).all(|k| at(b, j + k) == b'#') {
            return Some(j + 1 + hashes);
        }
        j += 1;
    }
    Some(b.len())
}

fn utf8_len(lead: u8) -> usize {
    match lead {
        0xF0..=0xF7 => 4,
        0xE0..=0xEF => 3,
        0xC0..=0xDF => 2,
        _ => 1,
    }
}

/// End (exclusive) of a character literal that starts at `i`, or `None` for a lifetime.
fn char_end(b: &[u8], i: usize) -> Option<usize> {
    if at(b, i + 1) == b'\\' {
        // An escape: `'\n'`, `'\''`, `'\u{10FFFF}'`. The closing quote is within 12 bytes.
        return (i + 3..i + 14).find(|&j| at(b, j) == b'\'').map(|j| j + 1);
    }
    let end = i + 1 + utf8_len(at(b, i + 1));
    (at(b, end) == b'\'').then_some(end + 1)
}

/// Build both masked views of `src`.
#[must_use]
pub fn mask(src: &str) -> Masked {
    let b = src.as_bytes();
    let mut code = b.to_vec();
    let mut bare = b.to_vec();
    let mut i = 0usize;
    while i < b.len() {
        let c = at(b, i);
        let next = if c == b'/' && at(b, i + 1) == b'/' {
            let j = line_end(b, i);
            blank(&mut code, i, j);
            blank(&mut bare, i, j);
            j
        } else if c == b'/' && at(b, i + 1) == b'*' {
            let j = block_end(b, i);
            blank(&mut code, i, j);
            blank(&mut bare, i, j);
            j
        } else if let Some(j) = raw_string_end(b, i) {
            blank(&mut bare, i, j);
            j
        } else if c == b'"' {
            let j = string_end(b, i);
            blank(&mut bare, i + 1, j.saturating_sub(1));
            j
        } else if c == b'\'' {
            let j = char_end(b, i).unwrap_or(i + 1);
            if j > i + 1 {
                blank(&mut bare, i + 1, j - 1);
            }
            j
        } else {
            i + 1
        };
        i = next.max(i + 1);
    }
    Masked { code, bare }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bare(s: &str) -> String {
        String::from_utf8(mask(s).bare).unwrap()
    }
    fn code(s: &str) -> String {
        String::from_utf8(mask(s).code).unwrap()
    }

    #[test]
    fn same_length_and_newlines_kept() {
        let s = "fn a() { // x\n let s = \"a\nb\"; /* q\n */ }\n";
        let m = mask(s);
        assert_eq!(m.bare.len(), s.len());
        assert_eq!(m.code.len(), s.len());
        let n = |v: &[u8]| v.split(|&c| c == b'\n').count();
        assert_eq!(n(&m.bare), n(s.as_bytes()));
    }

    #[test]
    fn line_and_nested_block_comments_are_blanked_in_both_views() {
        let s = "a // { b\nc /* { /* { */ } */ d";
        assert!(!bare(s).contains('{'));
        assert!(!code(s).contains('{'));
        assert!(bare(s).contains('a') && bare(s).contains('c') && bare(s).contains('d'));
    }

    #[test]
    fn string_contents_blank_in_bare_and_kept_in_code() {
        let s = "let x = \"a { b \\\" }\"; y";
        assert!(!bare(s).contains('{'));
        assert!(code(s).contains("a { b"));
        assert!(bare(s).ends_with("; y"));
    }

    #[test]
    fn raw_strings_with_hashes() {
        let s = "let x = r##\"a \" { \"# }\"##; z";
        assert!(!bare(s).contains('{'));
        assert!(bare(s).ends_with("; z"));
        let t = "let y = br\"{\"; w";
        assert!(!bare(t).contains('{'));
    }

    #[test]
    fn char_literals_versus_lifetimes() {
        let s = "let c = '{'; let d = '\\''; let e = 'é'; fn f<'a>(x: &'a str) {}";
        let b = bare(s);
        assert_eq!(b.matches('{').count(), 1, "{b}");
        assert!(b.contains("<'a>"));
        assert!(b.contains("&'a str"));
    }

    #[test]
    fn identifier_ending_in_r_is_not_a_raw_string() {
        let s = "let bar = 1; let s = \"{\"; k";
        assert!(!bare(s).contains('{'));
        assert!(bare(s).contains("bar"));
    }

    #[test]
    fn c_strings_are_masked_like_raw_and_plain_strings() {
        for s in [
            "let x = cr\"{ unsafe\"; k",
            "let x = cr#\"a \" { unsafe \"#; k",
            "let x = cr##\"{ \"# }\"##; k",
            "let x = c\"{ unsafe\"; k",
            "let x = c\"a\\\"{ unsafe\"; k",
            "let x = br#\"a \" { unsafe \"#; k",
        ] {
            let b = bare(s);
            assert!(!b.contains('{') && !b.contains('}'), "{s} -> {b}");
            assert!(!b.contains("unsafe"), "{s} -> {b}");
            assert!(b.ends_with("; k"), "{s} -> {b}");
        }
        assert!(bare("let scr = 1; let s = \"{\"; k").contains("scr"));
        assert!(bare("let xbr = 1; let s = \"{\"; k").contains("xbr"));
    }

    #[test]
    fn non_ascii_identifier_bytes_are_identifier_bytes() {
        assert!(is_ident("ö".as_bytes()[0]) && is_ident("名".as_bytes()[2]));
        let s = "let größe = r\"{\"; k";
        assert!(bare(s).contains("größe") && !bare(s).contains('{'));
    }

    #[test]
    fn unterminated_input_does_not_loop_or_panic() {
        for s in ["\"abc", "/* abc", "r#\"abc", "'", "'\\", "x'"] {
            let m = mask(s);
            assert_eq!(m.bare.len(), s.len());
        }
    }
}

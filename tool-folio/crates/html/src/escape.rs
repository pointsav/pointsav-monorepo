// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Escaping and the URL allow-list. Everything the renderer writes that came from the document
//! passes through here: text and attribute values through [`esc`], identifiers and class names
//! through [`token`], link targets through [`href`].

use tool_folio_core::{FolioError, Result};

/// Escape text for an element body or a double-quoted attribute value: `&`, `<`, `>`, `"` and
/// `'` become character references. A control character other than tab, line feed and carriage
/// return, and a Unicode non-character, is not allowed in HTML and becomes U+FFFD.
pub(crate) fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if c.is_control() || is_noncharacter(c) => out.push('\u{FFFD}'),
            c => out.push(c),
        }
    }
    out
}

fn is_noncharacter(c: char) -> bool {
    let n = u32::from(c);
    (0xFDD0..=0xFDEF).contains(&n) || n & 0xFFFE == 0xFFFE
}

/// Turn any text into a name safe in a class or an `id`: ASCII letters, digits and `-` stay, every
/// other byte becomes `_` and two lower-case hex digits. The mapping is one to one, so two
/// different inputs never give the same name.
pub(crate) fn token(s: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b == b'-' {
            out.push(char::from(b));
        } else {
            out.push('_');
            let hi = usize::from(b.wrapping_shr(4));
            let lo = usize::from(b & 15);
            out.push(HEX.get(hi).map_or('0', |h| char::from(*h)));
            out.push(HEX.get(lo).map_or('0', |h| char::from(*h)));
        }
    }
    out
}

/// The `id` of a named anchor.
pub(crate) fn anchor_id(name: &str) -> String {
    format!("a-{}", token(name))
}

/// True for `h-` and digits: the id of a body heading (`h-1` is the first one).
fn is_heading_ref(name: &str) -> bool {
    name.strip_prefix("h-")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The value of an `href` for a link `target`, not yet escaped.
///
/// Allowed: a fragment (`#name`, any text: it points at an anchor written by [`anchor_id`], except
/// `#h-<digits>`, which points at the body heading with that number), a relative
/// reference, and the schemes `http`, `https` and `mailto`. Anything else (`javascript:`,
/// `data:`, `vbscript:`, `file:`, a network-path `//host`, a backslash, whitespace or a control
/// character anywhere, an empty target) is `Invalid`.
pub(crate) fn href(target: &str) -> Result<String> {
    const BAD: FolioError = FolioError::Invalid("link target is not an allowed URL");
    if let Some(name) = target.strip_prefix('#') {
        // A fragment is mapped onto an anchor id, which `token` makes inert whatever it holds.
        if is_heading_ref(name) {
            return Ok(format!("#{name}"));
        }
        return Ok(if name.is_empty() {
            "#".to_string()
        } else {
            format!("#{}", anchor_id(name))
        });
    }
    if target.is_empty()
        || target.starts_with("//")
        || target
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return Err(BAD);
    }
    let end = target.find(['/', '?', '#']).unwrap_or(target.len());
    let head = target.get(..end).unwrap_or("");
    match head.split_once(':') {
        None => Ok(target.to_string()),
        Some((scheme, _)) => {
            let lower = scheme.to_ascii_lowercase();
            if matches!(lower.as_str(), "http" | "https" | "mailto") {
                Ok(target.to_string())
            } else {
                Err(BAD)
            }
        }
    }
}

/// True when [`href`] leaves the document (so the link gets `rel="noopener noreferrer"`).
pub(crate) fn is_external(href: &str) -> bool {
    href.split(['/', '?', '#'])
        .next()
        .is_some_and(|head| head.contains(':'))
}

#[cfg(test)]
mod tests {
    use super::{anchor_id, esc, href, is_external, token};

    // REQ: FOLIO-REQ-099
    #[test]
    fn the_five_characters_and_controls_are_escaped() {
        assert_eq!(esc("a&b<c>d\"e'f"), "a&amp;b&lt;c&gt;d&quot;e&#39;f");
        assert_eq!(
            esc("x\u{0}y\u{7}z\u{FFFF}\u{FDD0}"),
            "x\u{FFFD}y\u{FFFD}z\u{FFFD}\u{FFFD}"
        );
        assert_eq!(
            esc("\u{1FFFE}\u{10FFFF}\u{FFFE}\u{2FFFF}\u{10FFFE}x\u{10FFFD}"),
            "\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}x\u{10FFFD}"
        );
        assert_eq!(esc("tab\tnl\ncr\r\u{E9}"), "tab\tnl\ncr\r\u{E9}");
    }

    // REQ: FOLIO-REQ-099
    #[test]
    fn tokens_are_injective_and_inert() {
        assert_eq!(token("Body-1"), "Body-1");
        assert_eq!(token("a b"), "a_20b");
        assert_eq!(token("a_20b"), "a_5f20b");
        assert_ne!(token("a b"), token("a_20b"));
        assert_eq!(token("\"><s>"), "_22_3e_3cs_3e");
        assert_eq!(token("\u{E9}"), "_c3_a9");
        assert_eq!(anchor_id("x y"), "a-x_20y");
    }

    // REQ: FOLIO-REQ-099
    #[test]
    fn link_targets_follow_the_allow_list() {
        for ok in [
            "http://a.example/x?y=1&z=2",
            "HTTPS://a.example",
            "mailto:a@b.example",
            "relative/path.html",
            "../up.html",
            "page.html#frag",
            "a/b:c",
            "?q=1",
        ] {
            assert_eq!(href(ok).as_deref(), Ok(ok), "{ok}");
        }
        assert_eq!(href("#top").unwrap(), "#a-top");
        assert_eq!(href("#").unwrap(), "#");
        assert_eq!(href("#a b").unwrap(), "#a-a_20b");
        assert_eq!(href("#h-1").unwrap(), "#h-1");
        assert_eq!(href("#h-12").unwrap(), "#h-12");
        assert_eq!(href("#h-").unwrap(), "#a-h-");
        assert_eq!(href("#h-1x").unwrap(), "#a-h-1x");
        assert_eq!(href("#\"><script>").unwrap(), "#a-_22_3e_3cscript_3e");
        for bad in [
            "",
            "javascript:alert(1)",
            "JaVaScRiPt:alert(1)",
            "jav\tascript:alert(1)",
            "java\nscript:alert(1)",
            " javascript:alert(1)",
            "data:text/html,<script>",
            "vbscript:x",
            "file:///etc/passwd",
            "//evil.example/x",
            "\\\\evil.example",
            "/\\evil.example",
            "foo:bar",
            "http://a b",
            "http://a\u{0}b",
        ] {
            assert!(href(bad).is_err(), "{bad:?}");
        }
    }

    // REQ: FOLIO-REQ-099
    #[test]
    fn external_links_are_those_with_a_scheme() {
        assert!(is_external("https://a.example"));
        assert!(is_external("mailto:a@b.example"));
        assert!(!is_external("#a-x"));
        assert!(!is_external("page.html"));
        assert!(!is_external("a/b:c"));
    }
}

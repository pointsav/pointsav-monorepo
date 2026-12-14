// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! A small XML reader for the tests: elements with attributes and children (text is kept for
//! elements without children). The writer's output is machine-made, so this does not handle
//! comments, CDATA or DTDs, and entities are the five predefined ones.

#![allow(
    clippy::arithmetic_side_effects,
    dead_code,
    clippy::unwrap_used,
    clippy::indexing_slicing
)]

/// One element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct El {
    pub(crate) name: String,
    pub(crate) attrs: Vec<(String, String)>,
    pub(crate) kids: Vec<El>,
    pub(crate) text: String,
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

impl El {
    /// The attribute `name` (with its prefix, e.g. `w:val`).
    pub(crate) fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// The first child called `name`.
    pub(crate) fn child(&self, name: &str) -> Option<&El> {
        self.kids.iter().find(|k| k.name == name)
    }

    /// The names of the children, in order.
    pub(crate) fn kid_names(&self) -> Vec<&str> {
        self.kids.iter().map(|k| k.name.as_str()).collect()
    }

    /// Every descendant called `name`, in document order.
    pub(crate) fn all<'a>(&'a self, name: &str, out: &mut Vec<&'a El>) {
        for k in &self.kids {
            if k.name == name {
                out.push(k);
            }
            k.all(name, out);
        }
    }

    pub(crate) fn find_all(&self, name: &str) -> Vec<&El> {
        let mut v = Vec::new();
        self.all(name, &mut v);
        v
    }
}

fn attrs(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = s.trim();
    while let Some(eq) = rest.find('=') {
        let name = rest[..eq].trim().to_string();
        let after = &rest[eq + 1..];
        let q = after.chars().next().unwrap();
        let end = after[1..].find(q).unwrap() + 1;
        out.push((name, unescape(&after[1..end])));
        rest = after[end + 1..].trim_start();
    }
    out
}

/// Parse a document; the root element is returned.
pub(crate) fn parse(xml: &str) -> El {
    let mut stack: Vec<El> = Vec::new();
    let mut root: Option<El> = None;
    let mut rest = xml;
    if let Some(i) = rest.find("?>") {
        rest = &rest[i + 2..];
    }
    while let Some(i) = rest.find('<') {
        let text = &rest[..i];
        if let Some(top) = stack.last_mut() {
            if top.kids.is_empty() {
                top.text.push_str(&unescape(text));
            }
        }
        let after = &rest[i + 1..];
        let j = after.find('>').unwrap();
        let tag = &after[..j];
        rest = &after[j + 1..];
        if let Some(name) = tag.strip_prefix('/') {
            let el = stack.pop().unwrap();
            assert_eq!(el.name, name.trim(), "unbalanced tag");
            match stack.last_mut() {
                Some(p) => p.kids.push(el),
                None => root = Some(el),
            }
            continue;
        }
        let self_close = tag.ends_with('/');
        let body = tag.trim_end_matches('/');
        let (name, attr_text) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
        let el = El {
            name: name.to_string(),
            attrs: attrs(attr_text),
            kids: Vec::new(),
            text: String::new(),
        };
        if self_close {
            match stack.last_mut() {
                Some(p) => p.kids.push(el),
                None => root = Some(el),
            }
        } else {
            stack.push(el);
        }
    }
    assert!(stack.is_empty(), "unclosed element");
    root.unwrap()
}

/// True when `names` follow `order`: every name is in it and they never go backwards.
pub(crate) fn in_order(names: &[&str], order: &[&str]) -> bool {
    let mut at = 0;
    for n in names {
        match order[at..].iter().position(|o| o == n) {
            Some(p) => at += p,
            None => return false,
        }
    }
    true
}

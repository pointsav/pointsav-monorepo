// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! An independent, attribute-aware checker for the HTML the `html` fuzz kind renders. It shares no
//! code with the renderer: it re-parses the text and states, from the specification of the
//! output, what may appear in it.

use crate::fuzz_html_check_form::{class_known as form_class, Form};
use std::collections::BTreeSet;

/// The one policy the output may carry.
const CSP: &str = "default-src 'none'; img-src data:; style-src 'unsafe-inline'";
const VOID: [&str; 5] = ["meta", "br", "img", "col", "hr"];

/// True when every `&` in `s` starts one of the five references the renderer writes.
fn refs_ok(s: &str) -> bool {
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        let tail = rest.get(i.saturating_add(1)..).unwrap_or("");
        let Some(len) = ["amp;", "lt;", "gt;", "quot;", "#39;"]
            .iter()
            .find(|r| tail.starts_with(**r))
            .map(|r| r.len())
        else {
            return false;
        };
        rest = tail.get(len..).unwrap_or("");
    }
    true
}

/// Text between tags: no raw markup or quote characters, only the known references.
fn text_ok(t: &str) -> bool {
    !t.contains(['<', '>', '"', '\'']) && refs_ok(t)
}

/// The scheme rule for a link: a fragment, a relative reference, or `http`, `https`, `mailto`.
fn href_ok(v: &str) -> bool {
    if v.starts_with('#') {
        return true;
    }
    if v.is_empty() || v.starts_with("//") || v.contains(['\\', ' ']) {
        return false;
    }
    let end = v.find(['/', '?', '#']).unwrap_or(v.len());
    match v.get(..end).unwrap_or("").split_once(':') {
        None => true,
        Some((scheme, _)) => matches!(scheme, "http" | "https" | "mailto"),
    }
}

/// `width:` then a plain decimal and `pt` or `%`.
fn width_ok(v: &str) -> bool {
    let Some(n) = v.strip_prefix("width:") else {
        return false;
    };
    let digits = n
        .strip_suffix("pt")
        .or_else(|| n.strip_suffix('%'))
        .unwrap_or("");
    !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit() || c == '.')
}

/// True when `c` is a class the renderer can write: the shell classes, a role (`r-` and an
/// encoded name), a spacer (`sp-` and EMU), a cell indent (`ci-` 1 to 8), a paragraph alignment
/// (`al-`), a row role (`rr-`), a rule (`ru`, `rd`), a paragraph box (`bx`, `bx-` and EMU), or a
/// page-chrome rule, slot line or blank (see `fuzz_html_check_form`).
fn class_known(c: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.chars().all(|d| d.is_ascii_digit());
    if form_class(c) {
        return true;
    }
    if let Some(n) = c.strip_prefix("toc-l") {
        return matches!(n, "1" | "2" | "3" | "4" | "5" | "6");
    }
    if let Some(n) = c.strip_prefix("ci-") {
        return matches!(n, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8");
    }
    if let Some(n) = c.strip_prefix("sp-") {
        return digits(n);
    }
    if let Some(n) = c.strip_prefix("bx-") {
        return digits(n);
    }
    if let Some(n) = c.strip_prefix("al-") {
        return matches!(n, "left" | "right" | "center" | "justify");
    }
    if let Some(n) = c.strip_prefix("rr-") {
        return matches!(n, "opening" | "subtotal" | "total" | "banner");
    }
    if let Some(n) = c.strip_prefix('s') {
        if digits(n) {
            return true;
        }
    }
    c.starts_with("r-")
        || matches!(
            c,
            "sec"
                | "doc"
                | "chrome"
                | "img"
                | "toc"
                | "right"
                | "center"
                | "kwn"
                | "pbb"
                | "nosplit"
                | "page-break"
                | "ru"
                | "rd"
                | "bx"
        )
}

/// The properties a declaration in the stylesheet may set.
const PROPERTIES: [&str; 42] = [
    "color-scheme",
    "--text",
    "--link",
    "--rule",
    "--head-fill",
    "--mark",
    "margin",
    "margin-top",
    "margin-bottom",
    "margin-left",
    "padding",
    "padding-left",
    "background",
    "color",
    "font-family",
    "font-size",
    "font-weight",
    "font-style",
    "line-height",
    "text-align",
    "text-indent",
    "text-decoration",
    "max-width",
    "width",
    "height",
    "border",
    "border-collapse",
    "border-top",
    "border-bottom",
    "table-layout",
    "vertical-align",
    "overflow-wrap",
    "list-style",
    "break-after",
    "page-break-after",
    "break-before",
    "page-break-before",
    "break-inside",
    "page-break-inside",
    "size",
    "display",
    "flex",
];

/// The declarations of a stylesheet: each is `property:value` with a known property and a value
/// of plain characters (no quote, backslash, `;`, `@` or `url(`; the generic checks already ban
/// markup).
fn css_declarations_ok(css: &str) -> Result<(), String> {
    let mut buf = String::new();
    let check = |d: &str| -> Result<(), String> {
        let d = d.trim();
        if d.is_empty() {
            return Ok(());
        }
        let (prop, value) = d
            .split_once(':')
            .ok_or(format!("declaration without value: {d:?}"))?;
        let prop = prop.trim();
        if !PROPERTIES.contains(&prop) && prop != "page" {
            return Err(format!("property not allowed in the stylesheet: {prop:?}"));
        }
        let plain = |c: char| c.is_ascii_alphanumeric() || " ,.%#()-".contains(c);
        if !value.chars().all(plain) || value.contains("expression") || value.contains("javascript")
        {
            return Err(format!("value not plain: {d:?}"));
        }
        Ok(())
    };
    for c in css.chars() {
        match c {
            '{' => buf.clear(),
            ';' | '}' => {
                check(&buf)?;
                buf.clear();
            }
            _ => buf.push(c),
        }
    }
    check(&buf)
}

fn name_ok(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '~'
}

/// One attribute value against the rules for its name.
fn value_ok(tag: &str, name: &str, v: &str, seen: &mut State) -> Result<(), String> {
    if v.contains(['<', '>', '"']) || !refs_ok(v) {
        return Err(format!("raw markup in {name}={v:?}"));
    }
    if v.contains('\'') && !(name == "content" && v == CSP) {
        return Err(format!("raw apostrophe in {name}={v:?}"));
    }
    match name {
        "href" if !href_ok(v) => return Err(format!("href not allowed: {v:?}")),
        "src"
            if !(v.starts_with("data:image/png;base64,")
                || v.starts_with("data:image/jpeg;base64,")) =>
        {
            return Err(format!("src not an allowed data URI: {tag}"));
        }
        "style" if !(matches!(tag.split(' ').next(), Some("table" | "col")) && width_ok(v)) => {
            return Err(format!("style not a plain width: {v:?}"));
        }
        "id" if v.is_empty() || !v.chars().all(name_ok) || !seen.ids.insert(v.to_string()) => {
            return Err(format!("bad or duplicate id {v:?}"));
        }
        "class" if !v.chars().all(|c| name_ok(c) || c == ' ') => {
            return Err(format!("class not inert: {v:?}"));
        }
        "class" if !v.split(' ').all(class_known) => {
            return Err(format!("class the renderer cannot write: {v:?}"));
        }
        "http-equiv" if v == "Content-Security-Policy" => {
            seen.policies = seen.policies.saturating_add(1);
        }
        _ => {}
    }
    Ok(())
}

#[derive(Default)]
struct State {
    ids: BTreeSet<String>,
    policies: usize,
}

/// Parse `name="value" ...` after the tag name.
fn attrs(tag: &str, mut s: &str, seen: &mut State) -> Result<(), String> {
    loop {
        s = s.trim_start_matches(' ');
        if s.is_empty() {
            return Ok(());
        }
        let name: String = s.chars().take_while(|c| name_ok(*c) || *c == ':').collect();
        if name.is_empty() || name.starts_with("on") || name == "srcdoc" {
            return Err(format!("attribute not allowed: {name:?} in {tag}"));
        }
        s = s.get(name.len()..).unwrap_or("");
        let Some(r) = s.strip_prefix("=\"") else {
            return Err(format!("attribute {name} has no quoted value"));
        };
        let end = r.find('"').ok_or("unterminated value")?;
        value_ok(tag, &name, r.get(..end).unwrap_or(""), seen)?;
        s = r.get(end.saturating_add(1)..).unwrap_or("");
        if !(s.is_empty() || s.starts_with(' ')) {
            return Err(format!("no space after {name}"));
        }
    }
}

/// Check the whole document.
///
/// # Errors
/// A description of the first violation.
pub(crate) fn check(html: &str) -> Result<(), String> {
    let mut stack: Vec<String> = Vec::new();
    let mut seen = State::default();
    let mut form = Form::default();
    let mut css_text = String::new();
    let mut rest = html.strip_prefix("<!doctype html>\n").ok_or("no doctype")?;
    while let Some(i) = rest.find('<') {
        if !text_ok(rest.get(..i).unwrap_or("")) {
            return Err(format!("bad text before tag: {:?}", rest.get(..i)));
        }
        let after = rest.get(i.saturating_add(1)..).unwrap_or("");
        let end = after.find('>').ok_or("unterminated tag")?;
        let tag = after.get(..end).unwrap_or("");
        rest = after.get(end.saturating_add(1)..).unwrap_or("");
        if let Some(name) = tag.strip_prefix('/') {
            if stack.pop().as_deref() != Some(name) {
                return Err(format!("unbalanced </{name}>"));
            }
            form.close(name, stack.len())?;
            continue;
        }
        let name: String = tag
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        if name.is_empty() || name == "script" {
            return Err(format!("bad or script tag {tag:?}"));
        }
        attrs(tag, tag.get(name.len()..).unwrap_or(""), &mut seen)?;
        form.open(&name, tag, stack.len(), rest)?;
        if name == "style" {
            let end = rest.find("</style>").ok_or("unclosed style")?;
            let css = rest.get(..end).unwrap_or("");
            if css.contains(['<', '"', '\\']) || css.contains("url(") || css.contains("@import") {
                return Err("style holds markup or an external reference".into());
            }
            css_declarations_ok(css)?;
            css_text.push_str(css);
            rest = rest.get(end.saturating_add(8)..).unwrap_or("");
        } else if !VOID.contains(&name.as_str()) {
            stack.push(name);
        }
    }
    if !(stack.is_empty() && text_ok(rest) && seen.policies == 1) {
        return Err(format!(
            "unclosed {stack:?} or policy count {}",
            seen.policies
        ));
    }
    form.finish(&css_text)?;
    if html.matches(CSP).count() != 1 || html.matches("Content-Security-Policy").count() != 1 {
        return Err("policy text is not exactly once".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{check, class_known, css_declarations_ok};

    /// A minimal document the checker accepts, with `extra` added to the body and `css` in the
    /// stylesheet.
    fn page(css: &str, body: &str) -> String {
        format!(
            "<!doctype html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data:; style-src 'unsafe-inline'\">\n<style>\n{css}</style>\n</head>\n<body>\n{body}</body>\n</html>\n"
        )
    }

    // REQ: FOLIO-REQ-123
    #[test]
    fn the_formatting_classes_and_declarations_are_accepted() {
        let body = "<table>\n<tr class=\"nosplit rr-total\"><td class=\"right ru rd ci-2\">1</td></tr>\n</table>\n<div class=\"sp-180340\" aria-hidden=\"true\"></div>\n<p class=\"al-justify r-legal\">x</p>\n";
        let css = ".ru{border-top:0.5pt solid #000000}\n.rd{border-bottom:2pt double #000000}\n.ci-2{padding-left:21pt}\n.sp-180340{height:14.2pt}\n.r-legal{text-align:justify;margin-left:14.2pt;text-indent:-7pt;font-family:Times New Roman,Times,serif;}\n@media print{body{padding:0}\na{color:inherit}}\n";
        assert_eq!(check(&page(css, body)), Ok(()));
    }

    // REQ: FOLIO-REQ-123
    #[test]
    fn a_class_or_property_the_renderer_cannot_write_is_refused() {
        for class in [
            "ci-0", "ci-9", "sp-", "sp-x", "al-top", "rr-body", "toc-l7", "evil", "r",
        ] {
            assert!(!class_known(class), "{class}");
        }
        for class in [
            "ci-8",
            "sp-0",
            "al-left",
            "rr-banner",
            "toc-l6",
            "r-x_41",
            "s12",
            "ru",
        ] {
            assert!(class_known(class), "{class}");
        }
        let bad = |css: &str, body: &str| check(&page(css, body)).is_err();
        assert!(bad("", "<p class=\"evil\">x</p>\n"));
        assert!(bad("p{position:fixed}\n", ""));
        assert!(bad("p{behavior:x}\n", ""));
        assert!(bad("p{color:red;background:expression(alert)}\n", ""));
        assert!(bad("p{margin-left:1pt;content:x}\n", ""));
        assert!(bad("p{font-family:'x'}\n", ""));
        assert!(
            bad("", "<p style=\"height:1pt\">x</p>\n"),
            "no inline style but a width"
        );
        assert!(css_declarations_ok("p{margin:0 0 6pt}\n").is_ok());
        assert!(css_declarations_ok(".a{--rule:#808080;}\n").is_ok());
    }
}

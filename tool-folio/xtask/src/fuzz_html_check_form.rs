// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The part of the independent HTML checker that knows the page-chrome and form output: rule
//! lines (`<hr class="hr-light|medium|heavy">`), lines of slots (a `div.sl` holding exactly the
//! three spans `sl-l`, `sl-c`, `sl-r` in that order) and fill-in blanks (an empty
//! `<span class="bl-<emu>">`). It reads the tags and the stylesheet text only and shares no code
//! with the renderer.

use std::collections::BTreeSet;

const WEIGHTS: [&str; 3] = ["light", "medium", "heavy"];
const PARTS: [&str; 3] = ["sl-l", "sl-c", "sl-r"];
/// EMU in a point, and the widest blank in EMU (720 points): restated here on purpose.
const POINT: i64 = 12_700;
const MAX_BLANK: i64 = 720 * POINT;

/// True when `s` is a non-empty run of ASCII digits.
fn digits(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

/// True for the classes of this part of the output: `sl`, its three parts, `bl-<digits>`, `hr-<weight>`.
pub(crate) fn class_known(c: &str) -> bool {
    c == "sl"
        || PARTS.contains(&c)
        || c.strip_prefix("bl-").is_some_and(digits)
        || c.strip_prefix("hr-").is_some_and(|w| WEIGHTS.contains(&w))
}

/// The classes of a tag text such as `div class="sl r-x"`.
fn classes(tag: &str) -> Vec<&str> {
    let Some((_, after)) = tag.split_once(" class=\"") else {
        return Vec::new();
    };
    after
        .split('"')
        .next()
        .unwrap_or("")
        .split(' ')
        .filter(|c| !c.is_empty())
        .collect()
}

/// A length such as `12`, `12.5` or `12.50` (as `pt` text without the unit) in hundredths.
fn hundredths(s: &str) -> Option<i64> {
    let (whole, frac) = s.split_once('.').unwrap_or((s, ""));
    if !digits(whole) || frac.len() > 2 || !(frac.is_empty() || digits(frac)) {
        return None;
    }
    let frac = format!("{frac:0<2}");
    format!("{whole}{frac}").parse().ok()
}

/// What the checker has seen of rules, slots and blanks while walking the tags.
#[derive(Default)]
pub(crate) struct Form {
    /// The open slot line: stack depth of its `div` and how many parts it has had.
    slot: Option<(usize, usize)>,
    slots: bool,
    rules: BTreeSet<String>,
    blanks: BTreeSet<i64>,
}

impl Form {
    /// A start tag `name` (tag text `tag`) at stack depth `depth`; `rest` is the text after it.
    ///
    /// # Errors
    /// A description of the first violation.
    pub(crate) fn open(
        &mut self,
        name: &str,
        tag: &str,
        depth: usize,
        rest: &str,
    ) -> Result<(), String> {
        let cl = classes(tag);
        if name == "hr" {
            return self.rule(tag, &cl);
        }
        if cl.iter().any(|c| c.starts_with("hr-")) {
            return Err(format!("rule class on <{name}>"));
        }
        self.part(name, depth, &cl)?;
        if cl.contains(&"sl") {
            return self.start_slot(name, depth, &cl);
        }
        if cl.iter().any(|c| c.starts_with("bl-")) {
            return self.blank(name, &cl, rest);
        }
        Ok(())
    }

    /// An end tag `name`, the stack being `depth` deep after it.
    ///
    /// # Errors
    /// A slot line that closes without its three parts.
    pub(crate) fn close(&mut self, name: &str, depth: usize) -> Result<(), String> {
        if let Some((d, n)) = self.slot {
            if name == "div" && d == depth {
                if n != 3 {
                    return Err(format!("slot line closed after {n} parts"));
                }
                self.slot = None;
            }
        }
        Ok(())
    }

    fn rule(&mut self, tag: &str, cl: &[&str]) -> Result<(), String> {
        let weight = match cl {
            [one] => one.strip_prefix("hr-").filter(|w| WEIGHTS.contains(w)),
            _ => None,
        };
        let w = weight.ok_or(format!("rule is not a plain weight class: {tag:?}"))?;
        if tag != format!("hr class=\"hr-{w}\"") {
            return Err(format!("rule carries more than its class: {tag:?}"));
        }
        self.rules.insert(w.to_string());
        Ok(())
    }

    /// The direct children of a slot line are its three parts in order, and a part is nowhere else.
    fn part(&mut self, name: &str, depth: usize, cl: &[&str]) -> Result<(), String> {
        if let Some((d, n)) = self.slot {
            if depth == d.saturating_add(1) {
                let want = PARTS.get(n).copied().unwrap_or("");
                if name != "span" || cl != [want] {
                    return Err(format!("slot line child {name} {cl:?}, wanted span {want}"));
                }
                self.slot = Some((d, n.saturating_add(1)));
                return Ok(());
            }
        }
        if cl.iter().any(|c| PARTS.contains(c)) {
            return Err(format!("slot part outside a slot line: {cl:?}"));
        }
        Ok(())
    }

    fn start_slot(&mut self, name: &str, depth: usize, cl: &[&str]) -> Result<(), String> {
        let role_ok = match cl {
            ["sl"] => true,
            ["sl", role] => role.starts_with("r-"),
            _ => false,
        };
        if name != "div" || self.slot.is_some() || !role_ok {
            return Err(format!("bad slot line: {name} {cl:?}"));
        }
        self.slot = Some((depth, 0));
        self.slots = true;
        Ok(())
    }

    fn blank(&mut self, name: &str, cl: &[&str], rest: &str) -> Result<(), String> {
        let width = match cl {
            [one] => one.strip_prefix("bl-").filter(|d| digits(d)),
            _ => None,
        };
        let emu: i64 = width
            .and_then(|d| d.parse().ok().filter(|n: &i64| n.to_string() == d))
            .ok_or(format!("blank class is not a canonical width: {cl:?}"))?;
        if name != "span" || !(POINT..=MAX_BLANK).contains(&emu) || !rest.starts_with("</span>") {
            return Err(format!(
                "bad blank: {name} width {emu}, not empty or out of range"
            ));
        }
        self.blanks.insert(emu);
        Ok(())
    }

    /// The stylesheet against what the tags used: a rule, the slot rules and a blank rule exist
    /// exactly when used, and a blank's width is its class in points.
    ///
    /// # Errors
    /// A description of the first violation.
    pub(crate) fn finish(&self, css: &str) -> Result<(), String> {
        if self.slot.is_some() {
            return Err("slot line never closed".into());
        }
        if css.contains(".sl{display:flex;") != self.slots {
            return Err("slot rules and slot lines disagree".into());
        }
        let parts = [
            ".sl>span{flex:1 1 0}",
            ".sl-c{text-align:center}",
            ".sl-r{text-align:right}",
        ];
        if self.slots && !parts.iter().all(|r| css.contains(r)) {
            return Err("slot line without its three-part layout rules".into());
        }
        for w in WEIGHTS {
            self.rule_css(css, w)?;
        }
        let defined = blank_rules(css)?;
        if defined != self.blanks {
            return Err(format!(
                "blank rules {defined:?} but blanks {:?}",
                self.blanks
            ));
        }
        Ok(())
    }

    fn rule_css(&self, css: &str, w: &str) -> Result<(), String> {
        let head = format!("hr.hr-{w}{{border:0;border-top:");
        let found = css.split_once(head.as_str());
        if found.is_some() != self.rules.contains(w) {
            return Err(format!("rule rule for {w} and rules used disagree"));
        }
        if let Some((_, tail)) = found {
            let len = tail.split("pt solid #").next().unwrap_or("");
            if hundredths(len).is_none_or(|h| h <= 0) || !tail.contains("pt solid #") {
                return Err(format!("rule {w} has no positive thickness: {len:?}"));
            }
        }
        Ok(())
    }
}

/// The widths (EMU) the stylesheet gives blank classes, each checked against its own length.
fn blank_rules(css: &str) -> Result<BTreeSet<i64>, String> {
    let mut found = BTreeSet::new();
    for part in css.split(".bl-").skip(1) {
        let (num, body) = part.split_once('{').ok_or("blank rule without body")?;
        let emu: i64 = num.parse().map_err(|_| format!("blank class {num:?}"))?;
        let width = body
            .strip_prefix("display:inline-block;width:")
            .and_then(|b| b.split_once("pt;border-bottom:"))
            .and_then(|(w, _)| hundredths(w))
            .ok_or(format!("blank rule body: {body:?}"))?;
        if width.saturating_mul(127).saturating_sub(emu).unsigned_abs() > 64 {
            return Err(format!(
                "blank class {emu} has width {width} hundredths of a point"
            ));
        }
        found.insert(emu);
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::{class_known, Form};

    fn walk(tags: &[(&str, &str, usize, &str)]) -> Result<(), String> {
        let mut f = Form::default();
        for (name, tag, depth, rest) in tags {
            f.open(name, tag, *depth, rest)?;
        }
        Ok(())
    }

    // REQ: FOLIO-REQ-191
    #[test]
    fn rules_slots_and_blanks_are_told_from_look_alikes() {
        for c in [
            "sl", "sl-l", "sl-c", "sl-r", "bl-12700", "hr-light", "hr-heavy",
        ] {
            assert!(class_known(c), "{c}");
        }
        for c in ["sl-x", "bl-", "bl-x", "hr-thin", "hr-", "sl2"] {
            assert!(!class_known(c), "{c}");
        }
        assert!(walk(&[("hr", "hr class=\"hr-medium\"", 1, "")]).is_ok());
        assert!(walk(&[("hr", "hr class=\"hr-thin\"", 1, "")]).is_err());
        assert!(walk(&[("hr", "hr class=\"hr-light\" id=\"x\"", 1, "")]).is_err());
        assert!(walk(&[("hr", "hr", 1, "")]).is_err());
        assert!(walk(&[("p", "p class=\"hr-light\"", 1, "")]).is_err());
        assert!(walk(&[("span", "span class=\"bl-12700\"", 2, "</span>x")]).is_ok());
        assert!(walk(&[("span", "span class=\"bl-12700\"", 2, "x</span>")]).is_err());
        assert!(walk(&[("span", "span class=\"bl-12699\"", 2, "</span>")]).is_err());
        assert!(walk(&[("span", "span class=\"bl-007\"", 2, "</span>")]).is_err());
        assert!(walk(&[("div", "div class=\"bl-12700\"", 2, "</div>")]).is_err());
    }

    // REQ: FOLIO-REQ-191
    #[test]
    fn a_slot_line_has_its_three_parts_in_order() {
        let div = ("div", "div class=\"sl r-x\"", 1, "");
        let l = ("span", "span class=\"sl-l\"", 2, "");
        let c = ("span", "span class=\"sl-c\"", 2, "");
        let r = ("span", "span class=\"sl-r\"", 2, "");
        assert!(walk(&[div, l, c, r]).is_ok());
        assert!(walk(&[div, c, l, r]).is_err());
        assert!(walk(&[div, l, l]).is_err());
        assert!(walk(&[div, ("p", "p", 2, "")]).is_err());
        assert!(walk(&[l]).is_err());
        assert!(walk(&[("p", "p class=\"sl\"", 1, "")]).is_err());
        let mut f = Form::default();
        for t in [div, l, c] {
            assert!(f.open(t.0, t.1, t.2, t.3).is_ok());
        }
        assert!(f.close("div", 1).is_err(), "closed after two parts");
    }

    // REQ: FOLIO-REQ-191
    #[test]
    fn the_stylesheet_must_match_the_rules_slots_and_blanks_used() {
        let mut f = Form::default();
        assert!(f.open("hr", "hr class=\"hr-heavy\"", 1, "").is_ok());
        assert!(f
            .open("span", "span class=\"bl-254000\"", 2, "</span>")
            .is_ok());
        let rule = "hr.hr-heavy{border:0;border-top:1pt solid #808080;height:0;margin:0 0 6pt}\n";
        let blank =
            ".bl-254000{display:inline-block;width:20pt;border-bottom:0.5pt solid var(--text)}\n";
        assert!(f.finish(&format!("{rule}{blank}")).is_ok());
        assert!(f.finish(blank).is_err(), "rule missing");
        assert!(f.finish(rule).is_err(), "blank rule missing");
        assert!(f
            .finish(&format!("{rule}{}", blank.replace("20pt", "21pt")))
            .is_err());
        assert!(f
            .finish(&format!("{rule}{}", blank.replace("width:20pt;", "")))
            .is_err());
        assert!(f
            .finish(&format!("{rule}{blank}.sl{{display:flex;margin:0}}\n"))
            .is_err());
        assert!(f
            .finish(&format!(
                "{rule}{blank}hr.hr-light{{border:0;border-top:1pt solid #000000}}\n"
            ))
            .is_err());
        assert!(f
            .finish(&format!("{}{blank}", rule.replace("1pt", "0pt")))
            .is_err());
        let mut g = Form::default();
        assert!(g.open("div", "div class=\"sl\"", 1, "").is_ok());
        for part in ["sl-l", "sl-c", "sl-r"] {
            assert!(g
                .open("span", &format!("span class=\"{part}\""), 2, "")
                .is_ok());
        }
        assert!(g.close("div", 1).is_ok());
        let sl = ".sl{display:flex;margin:0 0 6pt}\n.sl>span{flex:1 1 0}\n.sl-c{text-align:center}\n.sl-r{text-align:right}\n";
        assert!(g.finish(sl).is_ok());
        assert!(g
            .finish(&sl.replace(".sl-r{text-align:right}\n", ""))
            .is_err());
    }
}

// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! What the `html` fuzz kind expects of rules, slot lines and blanks: the markers a document must
//! produce, in document order, read from the IR (never from the renderer), against the markers
//! found in the output. A rule that is dropped, a blank of the wrong width, or slots written in
//! another order change the list.

use tool_folio_ir::{Block, Body, CellValue, Document, Inline, RuleWeight};

fn inlines(items: &[Inline], out: &mut Vec<String>) {
    for i in items {
        if let Inline::Blank(w) = i {
            out.push(format!("bl-{}", w.raw()));
        }
    }
}

fn block(b: &Block, out: &mut Vec<String>) {
    match b {
        Block::Rule(w) => out.push(match w {
            RuleWeight::Light => "hr-light".to_string(),
            RuleWeight::Medium => "hr-medium".to_string(),
            RuleWeight::Heavy => "hr-heavy".to_string(),
        }),
        Block::Slots(s) => {
            for (part, items) in [("l", &s.left), ("c", &s.centre), ("r", &s.right)] {
                out.push(format!("sl-{part}"));
                inlines(items, out);
            }
        }
        Block::Para(p) => inlines(&p.inlines, out),
        Block::Heading(h) => inlines(&h.inlines, out),
        Block::List(l) => l.items.iter().for_each(|i| inlines(i, out)),
        Block::Table(t) => {
            for c in t.rows.iter().flat_map(|r| &r.cells) {
                if let CellValue::Blank(w) = c.value {
                    out.push(format!("bl-{}", w.raw()));
                }
            }
        }
        _ => {}
    }
}

/// The markers of `doc` in document order: the header, the body and the footer of each section.
pub(crate) fn expected(doc: &Document) -> Vec<String> {
    let mut out = Vec::new();
    if let Body::Flow(sections) = &doc.body {
        for s in sections {
            for b in s.header.iter().chain(&s.blocks).chain(&s.footer) {
                block(b, &mut out);
            }
        }
    }
    out
}

/// The markers in rendered `html`, in order: `<hr class="hr-..">`, `<span class="sl-..">` and
/// `<span class="bl-..">`.
pub(crate) fn found(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    for piece in html.split('<').skip(1) {
        let class = piece
            .strip_prefix("hr class=\"")
            .or_else(|| piece.strip_prefix("span class=\""))
            .and_then(|r| r.split('"').next());
        if let Some(c) = class.filter(|c| ["hr-", "sl-", "bl-"].iter().any(|p| c.starts_with(p))) {
            out.push(c.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::found;

    // REQ: FOLIO-REQ-191
    #[test]
    fn markers_are_read_in_order_and_other_classes_are_not() {
        let html = "<p class=\"hr-light\">x</p><hr class=\"hr-heavy\"><div class=\"sl\"><span class=\"sl-l\"><span class=\"bl-12700\"></span></span><span class=\"r-x\"></span></div>";
        assert_eq!(found(html), ["hr-heavy", "sl-l", "bl-12700"]);
    }
}

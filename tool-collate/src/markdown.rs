// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! Structural elements of a Markdown body: headings, links, fenced code blocks and pipe tables.
//! Plain Markdown only. Wiki links and generated blocks are read by the tools for those kinds.

/// One ATX heading (`#` through `######`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    pub level: u8,
    pub text: String,
    /// Byte offset of the heading line's start within the body, for callers that need to
    /// report a location (e.g. "heading at byte 412").
    pub offset: usize,
}

/// A standard `[text](url)` link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkdownLink {
    pub text: String,
    pub url: String,
    pub offset: usize,
}

/// A fenced code block, with its optional language tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeBlock {
    pub language: Option<String>,
    pub content: String,
    /// Byte offset of the opening fence line's start.
    pub offset: usize,
    /// Byte offset just past the closing fence line (inclusive of its trailing newline) —
    /// callers that need to remove the whole block, fences included, use `offset..end`
    /// rather than reconstructing it from `content.len()` (which covers only the inner
    /// lines, not the ` ``` ` delimiters themselves).
    pub end: usize,
}

/// A pipe table's shape (columns and body rows), not its cell content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub columns: usize,
    pub rows: usize,
    pub offset: usize,
}

/// ATX headings outside fenced code blocks (a `#` comment in a shell example is not a heading).
#[must_use]
pub fn headings(body: &str) -> Vec<Heading> {
    let fences = code_blocks(body);
    let mut out = Vec::new();
    let mut offset = 0usize;
    for line in body.split_inclusive('\n') {
        if fences.iter().any(|b| offset >= b.offset && offset < b.end) {
            offset += line.len();
            continue;
        }
        let trimmed = line.trim_end_matches(['\n', '\r']);
        let stripped = trimmed.trim_start();
        if let Some(hashes) = leading_hashes(stripped) {
            // `leading_hashes` returns 1..=6, so the conversion cannot fall back.
            let level = u8::try_from(hashes).unwrap_or(u8::MAX);
            let text = stripped[hashes..].trim().to_string();
            if !text.is_empty() {
                out.push(Heading {
                    level,
                    text,
                    offset,
                });
            }
        }
        offset += line.len();
    }
    out
}

fn leading_hashes(s: &str) -> Option<usize> {
    let count = s.chars().take_while(|&c| c == '#').count();
    if count == 0 || count > 6 {
        return None;
    }
    // Must be followed by a space (or be the whole line) to count as a real ATX heading,
    // not e.g. a stray "###" inside prose.
    match s.as_bytes().get(count) {
        Some(b' ') | None => Some(count),
        _ => None,
    }
}

/// Links `[text](destination)` outside inline code spans. The destination is read as a Markdown
/// reader does: `<...>` form, balanced parentheses, an optional title after a space dropped. It must
/// close on the same line within 2,048 bytes. The scan is linear in the size of the page.
#[must_use]
pub fn markdown_links(body: &str) -> Vec<MarkdownLink> {
    let mut out = Vec::new();
    let bytes = body.as_bytes();
    let mut i = 0;
    // The first `]` found from an earlier `[`: still the first `]` for every later `[` before it.
    let mut close_cache: Option<Option<usize>> = None;
    while i < bytes.len() {
        match bytes[i] {
            b'`' => i = skip_code_span(bytes, i),
            // `[[...]]` would otherwise be misread as `[` + a nested `[...]`.
            b'[' if bytes.get(i + 1) == Some(&b'[') => i += 2,
            b'[' => {
                let close = match close_cache {
                    Some(Some(c)) if c > i => Some(c),
                    Some(None) => None,
                    _ => {
                        let found = bytes[i + 1..]
                            .iter()
                            .position(|&b| b == b']')
                            .map(|p| i + 1 + p);
                        close_cache = Some(found);
                        found
                    }
                };
                if let Some(text_end) = close {
                    if bytes.get(text_end + 1) == Some(&b'(') {
                        if let Some((url, next)) = destination(body, text_end + 2) {
                            out.push(MarkdownLink {
                                text: body[i + 1..text_end].to_string(),
                                url,
                                offset: i,
                            });
                            i = next;
                            continue;
                        }
                    }
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    out
}

/// After a run of backticks at `i`: the position after the closing run of the same length on the
/// same line, or after the opening run when there is none.
fn skip_code_span(bytes: &[u8], i: usize) -> usize {
    let run = bytes[i..].iter().take_while(|&&b| b == b'`').count();
    let after = i + run;
    let line_end = bytes[after..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(bytes.len(), |p| after + p);
    let mut j = after;
    while j < line_end {
        if bytes[j] == b'`' {
            let r = bytes[j..line_end]
                .iter()
                .take_while(|&&b| b == b'`')
                .count();
            if r == run {
                return j + r;
            }
            j += r;
        } else {
            j += 1;
        }
    }
    after
}

/// The destination of a link whose `(` is just before `start`: (destination, position after the
/// closing parenthesis). `None` when it does not close on the same line within 2,048 bytes.
fn destination(body: &str, start: usize) -> Option<(String, usize)> {
    let bytes = body.as_bytes();
    let limit = (start + 2048).min(bytes.len());
    let mut depth = 0usize;
    let mut j = start;
    while j < limit {
        match bytes[j] {
            b'\n' => return None,
            b'\\' => j += 1,
            b'(' => depth += 1,
            b')' if depth == 0 => {
                let inner = body[start..j].trim();
                let url = match inner.strip_prefix('<') {
                    Some(r) => r.split('>').next().unwrap_or(""),
                    None => inner.split_whitespace().next().unwrap_or(""),
                };
                return Some((url.to_string(), j + 1));
            }
            b')' => depth -= 1,
            _ => {}
        }
        j += 1;
    }
    None
}

#[must_use]
pub fn code_blocks(body: &str) -> Vec<CodeBlock> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    let mut lines = body.split_inclusive('\n').peekable();
    while let Some(line) = lines.next() {
        let trimmed = line.trim_end_matches(['\n', '\r']);
        if let Some(lang) = trimmed.strip_prefix("```") {
            let language = if lang.trim().is_empty() {
                None
            } else {
                Some(lang.trim().to_string())
            };
            let block_offset = offset;
            offset += line.len();
            let mut content = String::new();
            for inner in lines.by_ref() {
                let inner_trimmed = inner.trim_end_matches(['\n', '\r']);
                offset += inner.len();
                if inner_trimmed.trim_start() == "```" {
                    break;
                }
                content.push_str(inner);
            }
            out.push(CodeBlock {
                language,
                content,
                offset: block_offset,
                end: offset,
            });
            continue;
        }
        offset += line.len();
    }
    out
}

#[must_use]
pub fn tables(body: &str) -> Vec<Table> {
    let mut out = Vec::new();
    let mut lines: Vec<&str> = Vec::new();
    let mut line_offsets = Vec::new();
    let mut offset = 0usize;
    for raw in body.split_inclusive('\n') {
        line_offsets.push(offset);
        lines.push(raw.trim_end_matches(['\n', '\r']));
        offset += raw.len();
    }
    let mut i = 0;
    while i + 1 < lines.len() {
        let header = lines[i].trim();
        let sep = lines[i + 1].trim();
        if is_pipe_row(header) && is_separator_row(sep) {
            let columns = header.trim_matches('|').split('|').count();
            let mut rows = 0;
            let mut j = i + 2;
            while j < lines.len() && is_pipe_row(lines[j].trim()) {
                rows += 1;
                j += 1;
            }
            out.push(Table {
                columns,
                rows,
                offset: line_offsets[i],
            });
            i = j;
            continue;
        }
        i += 1;
    }
    out
}

fn is_pipe_row(line: &str) -> bool {
    line.starts_with('|') && line.len() > 1
}

fn is_separator_row(line: &str) -> bool {
    is_pipe_row(line)
        && line.trim_matches('|').split('|').all(|cell| {
            !cell.trim().is_empty() && cell.trim().chars().all(|c| c == '-' || c == ':')
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_by_level() {
        let hs = headings("# H1\n\nSome text\n\n## H2 One\n\ntext\n\n### H3\n");
        assert_eq!(hs.len(), 3);
        assert_eq!(
            hs[0],
            Heading {
                level: 1,
                text: "H1".into(),
                offset: 0
            }
        );
        assert_eq!((hs[1].level, hs[1].text.as_str()), (2, "H2 One"));
        assert_eq!(hs[2].level, 3);
    }

    #[test]
    fn hashes_without_a_space_are_not_headings() {
        let hs = headings("This is #notaheading in prose.\n## Real Heading\n");
        assert_eq!(hs.len(), 1);
        assert_eq!(hs[0].text, "Real Heading");
    }

    #[test]
    fn links_text_and_url() {
        let ls = markdown_links("See [Guide](docs/guide.md) and [Site](https://example.org/).");
        assert_eq!(ls.len(), 2);
        assert_eq!(
            (ls[0].text.as_str(), ls[0].url.as_str()),
            ("Guide", "docs/guide.md")
        );
        assert_eq!(ls[1].url, "https://example.org/");
    }

    #[test]
    fn double_brackets_are_not_read_as_links() {
        let ls = markdown_links("[[some-target|Shown]] and [Real](/real/).");
        assert_eq!(ls.len(), 1);
        assert_eq!(ls[0].url, "/real/");
    }

    #[test]
    fn fenced_block_with_language_and_span() {
        let body = "Some text.\n\n```bash\ngit status\ngit push\n```\n\nMore text.\n";
        let bs = code_blocks(body);
        assert_eq!(bs.len(), 1);
        assert_eq!(bs[0].language, Some("bash".into()));
        assert_eq!(bs[0].content, "git status\ngit push\n");
        assert!(body[bs[0].offset..bs[0].end].ends_with("```\n"));
    }

    #[test]
    fn pipe_table_shape() {
        let ts = tables("| a | b | c |\n|---|---|---|\n| 1 | 2 | 3 |\n| 4 | 5 | 6 |\n");
        assert_eq!(ts.len(), 1);
        assert_eq!((ts[0].columns, ts[0].rows), (3, 2));
    }

    #[test]
    fn a_hash_line_inside_a_fence_is_not_a_heading() {
        let hs = headings("```bash\n# install deps\nmake\n```\n# Real\n");
        assert_eq!(hs.len(), 1);
        assert_eq!((hs[0].text.as_str(), hs[0].offset), ("Real", 32));
    }

    #[test]
    fn table_offsets_are_true_with_crlf_lines() {
        let lead = "a\r\nb\r\nc\r\n";
        let body = format!("{lead}| a | b |\r\n|---|---|\r\n| 1 | 2 |\r\n");
        let ts = tables(&body);
        assert_eq!(ts.len(), 1);
        assert_eq!(ts[0].offset, lead.len());
        assert_eq!((ts[0].columns, ts[0].rows), (2, 1));
    }

    #[test]
    fn the_link_scan_is_linear() {
        // before the fix the first pattern alone took about 8 seconds
        let t0 = std::time::Instant::now();
        let n = markdown_links(&"[x ".repeat(160_000)).len()
            + markdown_links(&"[a](".repeat(30_000)).len()
            + markdown_links(&format!("{}]", "[x ".repeat(160_000))).len();
        assert_eq!(n, 0);
        assert!(t0.elapsed().as_secs() < 3, "{:?}", t0.elapsed());
    }

    #[test]
    fn destinations_with_a_title_angle_brackets_or_parentheses() {
        let ls =
            markdown_links("[a](b.md \"title\") [c](<d e.md>) [f](g(h).md) [i](j.md 'x') [k](l.md");
        let urls: Vec<&str> = ls.iter().map(|l| l.url.as_str()).collect();
        assert_eq!(urls, ["b.md", "d e.md", "g(h).md", "j.md"]);
    }

    #[test]
    fn a_link_inside_an_inline_code_span_is_not_a_link() {
        let ls = markdown_links(
            "use `[x](y.md)` or ``[p](q.md)`` but [r](s.md) and `unclosed [t](u.md)",
        );
        let urls: Vec<&str> = ls.iter().map(|l| l.url.as_str()).collect();
        assert_eq!(urls, ["s.md", "u.md"]);
    }
}

# tool-collate

The shared page reader. It walks a folder of Markdown pages, reads each page's frontmatter (optional: ok, missing or invalid) and structure (headings, links, tables, fenced code blocks), and reports counts. Read-only; it writes nothing and holds no rule about any one kind of page.

```
tool-collate scan <folder> [--keep <hidden-folder>]...
```

The report is counts only: pages found and read, unreadable files, frontmatter ok / missing / invalid, relative links checked and broken, links not checked (a scheme, a `#anchor` or a `/site/path`), and folders skipped by rule. Hidden folders, `target`, `node_modules` and `vendor-*` are skipped unless `--keep` names the hidden folder.

Tools for particular kinds of page (wiki, research, agents) depend on this crate for the reading and bring their own rules. The folder walk is the shared `walk` of `tool-precedent-core`. The only third-party dependency is `yaml-rust2` (its optional character-set feature is off), because real frontmatter (nested lists, block scalars, escapes) is misread by a hand-written parser. It replaces `serde_yaml`, which is deprecated and wraps a C parser ported to unsafe Rust. The crate's own code is `#![forbid(unsafe_code)]`; `yaml-rust2` has no unsafe code in its own source, but four small collection crates under it (`arraydeque`, `hashlink`, `hashbrown`, `foldhash`) still do. By `cargo geiger`, the dependency tree went from 226 unsafe functions and 16,971 unsafe expressions to 15 and 2,706. It is reduced, not zero.

Tests use made-up pages in `tests/fixtures/pages` only.

Licence: Apache-2.0.

How a page is read (after the 2026-12-22 audit):

- Frontmatter closes at the first line that is `---` with optional trailing spaces. That line may directly follow the opening one (an empty block, which reads as ok with no fields) or be the last line of the file with no newline.
- A `#` line inside a fenced code block is not a heading. A link inside a fenced block or an inline code span (on one line) is not a link.
- A link destination is read as Markdown does: `<...>`, balanced parentheses, and a title after a space dropped. It must close on the same line within 2,048 bytes. A `%20` and the like in a relative target is decoded before the file is looked for.
- Table offsets are true byte positions with LF or CRLF lines. The link scan is linear in the size of the page.

Frontmatter values (changed 2026-12-23 when `serde_yaml` was replaced):

- `Frontmatter::get` now returns this crate's own `Value` (null, bool, whole number, decimal as written, string, list, map) instead of a `serde_yaml` type. `get_str`, `title`, `field_names` and `parse` are unchanged. Nothing outside this crate used `get`.
- A block that is not a map, or is empty or only comments, reads as ok with no fields. A key that is not a string is left out. A block with more than one YAML document, a repeated key, or nesting deeper than 64 levels is invalid. An alias reads as the value it names.
- Known differences from the old reader, found by running both on 20,056 blocks (50 of them written by hand): a tab right after a `:` (`key:<TAB>value`) is now invalid, where YAML allows it; a quoted value continued on a line that starts in column 0 is now invalid, which the YAML rules require; a stray leading tab or an empty key (`: x`) is now accepted; `Null` and `0b11` read as strings; a block scalar at the very end of a block keeps its final newline. About 5 blocks in 100 of the generated, partly broken, test set differ in some way; most differences are on text that is not sensible YAML.
- Not done: the old reader is not kept as a fallback, and a tab after a colon is not repaired.
- Checked on real pages: `scan` with the old and the new reader on the five public wiki content repos (1,188 pages: documentation 596, projects 382, corporate 178, the two journals 32) gave identical reports (frontmatter ok, missing and bad, and the link counts). The difference with a tab after a colon did not occur in them.

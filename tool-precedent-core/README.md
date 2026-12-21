# tool-precedent-core

The generic flat-file precedent shard. Zero dependencies. It holds what every `tool-precedent-*` needs, so each tool gets every addition: change log (`precedent/changes.csv`), version lineage (`precedent/versions.csv`), terms (`precedent/terms.csv`), Draw Register (`precedent/draws.csv`), and hash-fenced tokens (FNV-1a 64). No master register.

Staged in project-documents (built and tested 2026-10-23); the intended home is project-precedent, which takes it over. Document-specific code (`.psdoc`, the Annex, `stamp`) stays in tool-precedent-documents; chart-specific code stays in tool-precedent-orgcharts.

Commands (all take `--root DIR`, default `.`, and `--file` to name another CSV): `changes-add`, `changes`, `versions [--dir outputs] [--out F]`, `terms`, `terms-add`, `draws`, `draw-add`, `apply <file.html> [--check]`, `catalog`, `registry <check|classes|css|dtcg|lint>`, `shared-hash`.

Sibling: `tool-forecasting-core` (project-forecasting) does not carry copies of these modules. It depends on this crate by path and re-exports `changes`, `csv`, `draws`, `fence`, `terms` and `versions`. `shared-hash` prints the FNV-1a 64 of the five modules that are still files of this crate (`changes`, `draws`, `fence`, `terms`, `versions`); `csv` moved to `tool-flatfile-core`. The command is kept for compatibility; it no longer compares two copies.

Status: tool-precedent-documents (2026-10-29) and tool-precedent-orgcharts (2026-11-01) depend on this core and have deleted their copies of these modules; so do tool-precedent-drawings and tool-forecasting-core. The modules `error`, `csv`, `span`, `tree` and `walk` now live in `tool-flatfile-core`, the zero-dependency bottom; this crate re-exports them, so every `tool_precedent_core::csv::...` path still works.

## registry module (2026-11-06)

`src/registry.rs` is the unified typesetting registry of project-documents (operator decisions P-34..P-51) in Rust. It reads the eight data tables `precedent/registry/ts-*.csv` (classes, geometry, labels, glyphs, sections, families, engine, changes), zero dependencies, read-only (it never writes into a template or a document):

- `registry check [--root DIR] [--registry DIR]` referential integrity: statuses from closed sets; every geometry class, alias, label and glyph link resolves in the closed class list; family names exist; `components.csv` files exist and their FNV-1a hash (over the trimmed file, as `tool-precedent-documents` tokens) matches; a generated own-file component (ts-engine key `css.own-file-components`, today `ca-classes`) still contains the block the table generates and its evidence line numbers point at the right rules. Exit 1 on any error.
- `registry classes [--family F]` the closed class list (tab-separated: class, element, kind, status, aliases, families).
- `registry css --component C | --out DIR` the generated geometry block / the generated component CSS files; byte-identical to `bin/script-typeset-reference.py css`.
- `registry dtcg [--family F] [--out FILE]` design-token JSON (W3C DTCG draft: dimension / typography / fontWeight tokens, pt and Word twips in `$extensions`); byte-identical to `script-typeset-reference.py dtcg`.
- `registry lint FILE... [--family F] [--legacy] [--strict] [--all-lines]` the class rules of `bin/script-typeset-lint.py` on authored HTML (unknown-class, retired-class including classes retired for one family by a `ts-changes.csv` row, inline-style, alias-use, strong-def-term, label-space, family-scope, proposed-class). Counts and line numbers equal the Python lint on all 745 HTML files of project-documents (2026-11-06). Python-only for now: label-seq, label-form, circle-outside-mark, bullet-outside-label, folio-dup, h-jump. `tool-precedent-documents lint-html` is the same command.

`registry.rs` is not one of the shared modules. tool-precedent-documents uses it through its path dependency on this crate; it does not carry a copy.

Tests: `tests/fixtures/registry` (a small real subset of the registry, a generated own-file component, and goldens made by the Python scripts: css per component, dtcg all / canada / letter) and `tests/registry_parity.rs` (live parity against the real project-documents registry and Python scripts when present; skips elsewhere). The workspace build (`cargo build -p tool-precedent-core` from the archive root) is the one that resolves offline-free.

## Commands

Generated from one table in `src/commands.rs` (`tool-precedent-core describe --markdown`); `help`, `<command> --help`, `man` and `describe --json` come from the same table, and a test keeps the table and the dispatcher in step. Every command takes `--root DIR`.

| Command | Verb | What it does | Access |
|---|---|---|---|
| `find` | Find | Where is this used? A cross-document glossary of defined terms, one term, one entity code, or a phrase. Wordings are grouped and shown, never flagged. | read |
| `lineage-report` | Find | How the files grow from each other, read from the version names (and draw rows when present): instruments, versions, authors, heads, forks, gaps. Counts only. | read |
| `language-report` | Find | What language the current documents hold: headings, paragraphs, exact and near repeats, defined terms, entity codes. Counts only. | read |
| `catalog` | Find | List the CSV registers (shards) in a folder with their columns and row counts. | read |
| `changes` | Find | Show the change log: what text was replaced by what, in which version, under which decision. | read |
| `terms` | Find | Show the defined-term register: which term each document version uses, what it replaced, live or retired. | read |
| `draws` | Find | Show the draw register: which earlier version (of this or another document) each version grew from. | read |
| `changes-add` | File | Record one change: the old text, the new text, the section, a tag, and the decision it follows. | append |
| `terms-add` | File | Record that a document version uses a defined term, and which term it replaced. | append |
| `draw-add` | File | Record that a version grew from an earlier one (in this or another document). | append |
| `versions` |  | Rebuild the version index from the files present (it is an index, recomputed each time). | write |
| `apply` |  | Bring a document's style block into line with its family token and components; --check only reports. | write |
| `registry` |  | The typesetting registry: check it, list its classes, generate CSS or DTCG tokens from it, lint a document against it. | write |
| `shared-hash` |  | Print a fingerprint of each shared module, to compare two copies of the code. | read |
| `help` |  | Show the command list, or one command in full. | read |
| `describe` |  | Describe every command for a program or an AI: names, flags, whether it reads or writes, and when it may run. | read |
| `man` |  | Print the manual page (troff) for the whole tool. | read |

- **read** never writes; **append** adds a row to a register under `precedent/`; **write** creates or rewrites a file. Note: `registry` is labelled write because `registry css` and `registry dtcg` write a file when `--out` is given (the other subcommands only read); an AI runs it at a person's instruction.
- Customer verbs: **Find** (read what the files already say), **File** (record a row), and, once built, **Continue** (carry a document into its next version) and **Issue** (mark a version final, `_FIN`).

## The approval gate (SYS-ADR-07)

The gate is procedural at the command line. Append and write commands run at a person's instruction, and the person approving the command in the session is the gate: a CLI cannot tell a person from a model, so it does not pretend to. The library path is different: `store::EditStore::commit` applies `adr07::check` to the approver. What the CLI is meant to enforce mechanically is confinement: every write target stays inside `--root`: `--file`, `--out` and the `apply` target are relative to `--root`, and a path outside it is refused with "path escapes root". Read flags (`--registry`, `--entities`, `--parties-file`) may name files outside the root by design.

## For an AI

Run `tool-precedent-core describe --json` to read every command, its flags, and whether it only reads or also writes. Read commands may be run freely. Append and write commands are run at a person's instruction: the person instructing the session is the person acting. `lineage-report`, `language-report` and `find --counts` print counts only and are safe to show. Words taken from file names (author initials, variant words, renditions, document types) are listed only with `--names`; without it these reports print numbers only.

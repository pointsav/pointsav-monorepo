# tool-folio

An owned, native-Rust rendering engine family with no third-party crates. A caller builds a typed document (the IR) and tool-folio writes the bytes: PDF, DOCX, HTML, XLSX and CSV. It replaces `tool-typeset` gradually.

## Status

Working, version 0.1.0 for every crate; breaking changes to the IR are possible before 1.0 and are listed in `assurance/REQUIREMENTS.md`.

| Output | Crate | State |
|---|---|---|
| PDF | `tool-folio-pdf` | Tagged, PDF/A structure, embedded Tinos serif face, deterministic compression, images, paragraph boxes, page chrome, cover pages, and links (a page reference is an internal link to its anchor); merging of PDF files tool-folio wrote; a binder of such files with slip sheets, an INDEX button on every section page, a binder outline and viewer settings |
| DOCX | `tool-folio-docx` | Styles, tables, headers and footers, images, per-section margins |
| HTML | `tool-folio-html` | Themed output with loss notes |
| XLSX | `tool-folio-xlsx` | Workbooks with styles and formulas; hidden sheets; optional recalculate on load |
| CSV | `tool-folio-csv` | Tables |
| Formula check | `tool-folio-calc` | Exact decimal evaluator and cached-value verifier for sheet formulas |

The facade crate at the root (`src/lib.rs`) is `render(&Document, Target) -> Result<Artifact>` over the five output crates (one dependency; the output crates can still be called directly). It is on canonical from batch 4 (`4c512840a3`); `CONSUMING.md` gives the offline pinned-checkout recipe. Not yet available: an embedded sans face, charts, and reading PDFs that tool-folio did not write. Word itself has not been available to verify DOCX output; LibreOffice and python-docx open it. PDF/A and PDF/UA validators have not been run.

## Using it

Read `CONSUMING.md`: supported entry points, which crates are internal, how to pin a canonical commit, versions, migration from `tool-typeset`, and how to send requests.

## Layout

A nested standalone workspace, excluded from the monorepo workspace like `service-slm`. Library code is in `crates/`; the requirements, trace and verification records are in `assurance/`; `compat/typeset` converts a `tool-typeset` document into the IR; `xtask` runs the project gates (`cargo xtask all`).

## Licence

Apache-2.0. The bundled Tinos fonts are Apache-2.0; provenance and licence text are in `crates/fonts-tinos/`.

# Consuming tool-folio

For a project that wants a document, workbook or table out of tool-folio. Read this before you add a dependency. Status words below ("supported", "internal") are the project-source position of 2026-12-10 and change only through a dated edit here.

## 1. What you give it and what you get

You build a typed document (the IR, crate `tool-folio-ir`: `Document { meta, body }`, where `body` is `Body::Flow` for paged documents or `Body::Workbook` for sheets). tool-folio writes bytes. It does not read Markdown, HTML or Word. A reader that turns your source (Markdown, HTML, a registry) into the IR lives in your own project, so your source format never becomes a tool-folio dependency.

## 2. Supported entry points

| Output | Crate | Function |
|---|---|---|
| PDF | `tool-folio-pdf` | `render_pdf(&Document, &Fonts, &Theme, &RenderOptions) -> Result<Vec<u8>>` |
| DOCX | `tool-folio-docx` | `render_docx_themed(&Document, &Theme, &Limits, Level)` (use this one); `render_docx` and `render_docx_with` stay byte-stable and are for callers that need the old output |
| HTML | `tool-folio-html` | `render_html(&Document, &Theme, &RenderOptions) -> Result<String>`; `render_html_with_notes` also returns the loss notes |
| XLSX | `tool-folio-xlsx` | `render_xlsx(&Document, &StyleMap, &Limits)`; `render_xlsx_with` |
| CSV | `tool-folio-csv` | `render_csv(...)` |
| Formula check | `tool-folio-calc` | `verify(&[Sheet], &CalcLimits) -> Vec<Mismatch>` (every formula cell whose cached value differs from its evaluation); `evaluate(&[Sheet], sheet, "B3", &CalcLimits)`; `evaluate_formula(&[Sheet], sheet, text, &CalcLimits)`; `workbook_sheets(&Document)` |

Supporting types you will touch: `tool-folio-ir` (the document model, validation, capability matrix), `tool-folio-layout` (`Theme`, `Fonts`, `check_target_themed`), `tool-folio-fonts-tinos` (the bundled serif face; `Fonts::tinos`). `tool-folio-calc` is supported from the next promotion batch (it is on the cluster branch now) and depends on `tool-folio-ir` only; it never writes a document, so it is optional for every renderer. Everything else (`codec`, `core`, `font`, `text`, `raster`, `draw`, `tokens`, `conform`, `xtask`) is **internal**: no stability promise, do not depend on it.

Capability notes: before rendering, `check_target_themed` tells you which IR features a target writes natively, degrades (with a loss note) or refuses. Use it instead of discovering a loss in the output.

## 3. How to depend on it

Never by a path into the working copy of project-source (known-bug pattern). Declare a git dependency pinned to a canonical commit, or vendor a tagged snapshot:

```toml
tool-folio-pdf = { git = "<canonical pointsav-monorepo URL>", rev = "<canonical commit>" }
```

tool-folio is a nested standalone workspace (`pointsav-monorepo/tool-folio/`, excluded from the monorepo workspace), so name the crate you want. Check the pin against the "Last promoted" line in section 4 before you use a commit.

## 4. Versions and promotion

- Every crate is `0.1.0`. There is no semantic-versioning promise before `1.0.0`.
- The pin is the canonical commit, not the crate version. Breaking changes to IR struct literals have happened (new fields on `Row`, `Cell`, `Para`, `Table`) and will happen again before 1.0; each one is listed in the requirement that introduces it (`assurance/REQUIREMENTS.md`).
- Promotion is a Command batch (Stage 6). Last promoted: batch 2, canonical `f31f36771d`, tool-folio at `65fca9f52`. Later work (HTML backend, formatting core, page chrome, DOCX images) is on the cluster branch and waits for batch 3.
- Boxes and unequal margins (F5.12): a theme role with `ParaStyle::boxed` is drawn as a stroked box in PDF and HTML as well as DOCX (REQ-135 to 138; the weight and colour are the theme's table rule, the clear space 4 points; paragraphs of a boxed role that follow one another share one box, and a box cut by a page is one closed box per page). `Section.margins: Option<Margins>` gives each side its own margin (REQ-140); `PageSetup` and its single `margin` are unchanged. `Section` gained that field, so a `Section { .. }` struct literal must add `margins: None` (`Section::new` and `Section::with_cover` need no change); `layout::Page` gained `margins`. A DOCX box is drawn by Word outside the text indent, so it is wider than the PDF box by the clear space on each side.
- Sheet print setup, dates and more formula functions (F6.5, REQ-149 to 154): `Sheet.print: PrintSetup` (orientation, fit, print area, title rows, centring, margins in thousandths of an inch, paper) and `CellValue::Date("YYYY-MM-DD")` (an Excel serial with a date format in a sheet, ISO text elsewhere). Unavoidable source breaks: a `Sheet { .. }` literal must add `print: PrintSetup::default()` (or end with `..Sheet::default()`); an exhaustive `match` on `CellValue` must add `Date`, and one on `Feature` must add `DateCell` and `PrintSetup`; `FORMULA_FUNCTIONS` is `[&str; 18]` (SUMIF, SUMIFS, COUNTIF, COUNTA, ROUNDDOWN, UPPER, IFERROR, NOT added). A formula string literal is now limited to 255 characters, which Excel also enforces. Still refused: an author-written `_xlnm.` defined name (REQ-053); print area and titles come from the typed fields only.
- Formula verifier (F6.3, REQ-155 to 162): `tool-folio-calc` evaluates the whitelisted formulas over `Body::Workbook` sheets in exact decimal arithmetic (about 38 significant digits; a result that does not fit is an error, never a wrapped value) and `verify` lists the cells whose cached value is not what the formula text gives. A cached integer or short decimal against an exactly produced result must match exactly (tolerance 0). An evaluation that had to drop digits (a quotient such as 1/3, a product past 38 fractional digits) and a cache written with more than 15 significant digits (an Excel double in its 17-digit form, `0.30000000000000004` for `0.1+0.2`) are compared at 15 significant digits; `Mismatch::comparison` says which rule applied and `Mismatch::inexact` whether digits were lost. Numeric text in arithmetic trims spaces only; `"5%"` and `"1,000"` give `#VALUE!` here (Excel reads them). Hard errors, not values: `1E400`, `2^200`, literals past about 1.7E38, number-to-text of 1E15 or more or under 1E-4. A value below about 1E-38 becomes a flagged zero. Duplicate sheet names resolve to the first sheet. `max_depth` is clamped to 512 and deep formulas can exhaust a small stack (126 nested calls pass on a 1 MB debug thread, fail on 512 KB); long texts are charged one work unit per 64 bytes per read. An Excel error is cached as its code text (`#DIV/0!`) because the IR has no error cell. A mismatch with `evaluated: Err(..)` means the cache could not be confirmed (a cycle, a limit, an unsupported construct), not that it is wrong. Not evaluated: a non-integer exponent (`2^0.5`), number text in scientific form (values of 1E15 or more, or under 0.0001, concatenated to text), dates written as text, 3-D references. Approximations: text ordering (`<`, `>` on text) is by upper-cased code point, not Excel's locale collation; `UPPER` maps one character to one character (so `ß` stays); `IF` with a cycle in the untaken branch reports the cycle; when both operands of an operator are errors or the left cannot be coerced, the left operand's error is reported first (Excel behaviour not confirmed). The validator still refuses `'` in a formula, so a quoted sheet name reaches the evaluator only through `evaluate_formula` or a workbook built without `validate`. Excel was not available to check any of this; expected values are from its documented behaviour. Defaults (`CalcLimits`): 8192 bytes of formula text, depth 128, 16 384 nodes, range area 2^24 cells (whole columns pass, whole sheets are refused), 2^18 cells read per range, 50 000 000 work units per run. Output stability: no renderer depends on the crate and no byte changes.
- Output stability: documents that use no newer feature keep byte-identical output; the pins are in `crates/conform/tests/baseline.rs`. A change to those pins is a breaking change and is announced here.

## 5. Migration from tool-typeset

`compat/typeset` converts a tool-typeset `Doc` into the IR (`convert`), with loss notes. Use it as a bridge, not as a destination: new documents should be built as IR directly.

| tool-typeset | tool-folio |
|---|---|
| HTML and PDF only, Helvetica only | PDF (tagged, PDF/A structure, embedded Tinos serif, deterministic DEFLATE), DOCX, HTML, XLSX, CSV |
| per-document row kinds | `RowRole` (opening, subtotal, total, banner) with rules from a chosen column |
| no page chrome fields | header and footer lines with rules and left, centre, right slots; page fields |
| no images in DOCX | PNG and JPEG in PDF and DOCX |

Not yet in tool-folio (planned or open): embedded sans face (sans is the standard Helvetica, not embedded), per-part page totals, PDF merge and assembly, charts and drawing. Word itself has not been available to verify DOCX; LibreOffice and python-docx open the output.

## 6. Licence

Apache-2.0 for every crate. The Tinos fonts are Apache-2.0 (v1.23); provenance and licence text are in `crates/fonts-tinos/`. A font under another licence (for example SIL OFL) would be its own crate with its own licence text and PROVENANCE file, never mixed into an Apache-2.0 crate.

## 7. Where requests go

Send requests to project-source by mailbox. One feature per request, with a synthetic example (never real names or amounts: this repository's purity rule). A patch may be sent as a small diff with tests against a stated base commit; project-source applies it in its own tree and records it in the requirement trail. Nobody commits into project-source's tree.

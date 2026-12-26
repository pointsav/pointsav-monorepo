# tool-folio assurance

Lightweight, in-repo assurance process (Power of Ten adapted to Rust plus NASA-STD-8739.8 practice).
Checked by `cargo xtask` (task F0.4). No external tooling.

| File | Purpose |
|---|---|
| `REQUIREMENTS.md` | Numbered `FOLIO-REQ-nnn`, each with a safety class and owning crate |
| `TRACE.tsv` | REQ to test names; `cargo xtask trace` fails on an orphan REQ or an unknown tag |
| `VERIFICATION.md` | REQ by method by level matrix |
| `REVIEW-LOG.md` | Independent review per merged phase (reviewer is not the author) |
| `HAZARDS.md` | Hazard list with mitigations and the REQs that cover them |

Test tagging: a test names the requirement it covers with a doc line `// REQ: FOLIO-REQ-nnn` directly above `#[test]`.
Safety classes: `untrusted-parse`, `determinism`, `fidelity`, `process`.
Operator approval is needed for: re-baselining goldens, licence changes, promotion to canonical, graduation of each consumer.

Fuzzing: `cargo xtask fuzz [--iters N] [--seed S]` mutates the seed files in `assurance/fuzz-corpus/<kind>/` (kinds: zip, inflate, zlib, png, jpeg, ttf, deflate, html; `deflate` seeds are plain data that is compressed and inflated back; `html` seed bytes are a program for a small IR document generator, which is rendered and checked) with an in-house xorshift PRNG and fails on any panic, printing a hex reproducer. The `pdf` kind (not listed above) offers each mutant as a part to `merge_pdfs` and as the only section of a binder (`assemble_binder`); its seeds include a binder output (`pdf/binder.bin`) and a binder built with the option paths (`pdf/binder-options.bin`: front matter, a slip list, a retargeted destination); each mutant is also offered as the cover and two sections of a binder that uses those options. Add a seed file when a parser is added. A robustness loop never replaces a positive-decode test.

Determinism: `cargo xtask determinism [--print]` renders the synthetic corpus (`xtask/src/corpus.rs`, all content invented) to every target twice in one process and requires equal bytes (REQ-186), then compares the length and SHA-256 of each output with the pinned table `golden/determinism.tsv` (columns `id`, `target`, `bytes`, `sha256`; REQ-187). It never returns N/A. The table has 26 rows: the first tier (11 outputs of four documents, with default options, and the merge of three PDFs) and a second tier of varied options (REQ-190, below). `--print` writes a fresh table to standard output (the gate lines go to standard error) for re-baselining; it refuses, with an error and no table, when the repeat check found a difference. `--print` and `--bless` are accepted only with their own single gate (`determinism`, `golden`), never with `all`. Replacing the pinned table, like any golden, needs operator approval and is a breaking change announced in `CONSUMING.md` (Output stability).

Second tier (varied options, one shared flow document and one workbook, so the pin reaches more writer paths without many documents): PDF with Tinos defaults, PDF/A-2b, PDF/A-3b with the PDF/UA checks, the standard 14 faces, tagged off with content compression and creation date, subject, keywords and creator set, and the formal theme; DOCX at `Level::Store` and `Level::Fast`; HTML with the formal theme; XLSX at the default level, `Store` and `Fast` with a `StyleMap` and a print setup (orientation, fit, print area, title rows, margins, paper); CSV with a byte-order mark, formula neutralising off and `csv_sheet` 1; a merge of a PDF/A part and a PDF/UA part with the PDF/A and PDF/UA switches and a full information dictionary. The flow document has heading levels 1 to 6, a table of contents field, a fill-in blank, a table cell blank, a line break, a heavy rule, a baseline JPEG, a left edge band and per-side margins.

Not covered by the pin (still untested): `FontChoice::Std14WithTinos`; `MissingGlyph` policies other than the default; `Limits` other than the default; PDF/A with images that have an alpha plane; progressive, grey-scale and CMYK JPEG and other PNG colour types (the fuzz corpus and crate tests read them, the pin does not write them); `EdgeSide::Right` (the first tier pins `Outer`, the second `Left`); other themes than standard and formal; conditional formats, data validation and defined names in XLSX; sheets of more than a few rows; right-to-left and non-Latin text; layout width differences between hosts for fonts other than Tinos.

Layout goldens (`golden/corpus/*.layout.txt`) use the standard 14 faces, while the pinned PDFs use Tinos: the line breaks that depend on Tinos widths, the edge band and the resolved `PageRef` text are inside the PDF digests only, not in a readable dump.

Toolchain record: the table was pinned on `rustc 1.95.0 (59807616e 2026-04-14)`, host and baseline target `x86_64-unknown-linux-gnu`, stable toolchain, 64-bit little-endian. The first line of `golden/determinism.tsv` is a comment saying so (lines starting with `#` are skipped by the parser, a unit test covers it). A re-baselining or a second-host result records `rustc -vV` and the target triple in `REVIEW-LOG.md`. 32-bit and big-endian hosts are untested.

Debug against release (REQ-187): the one table is checked under both profiles. **`cargo xtask all` is a debug build and checks the debug profile only**; it prints a note saying so. The release half of REQ-187 is covered by both of these, run from `tool-folio/` and both required to PASS with the same row count (26):

```
cargo run --release -p tool-folio-xtask -- all
cargo test --workspace --release
```

`cargo test --workspace` and `cargo test --workspace --release` run the same comparison as a unit test (`the_corpus_matches_the_pinned_table`), and the golden comparison as `the_committed_goldens_match_a_fresh_render`. The release gate run (`cargo run --release -p tool-folio-xtask -- all`) is part of every review runbook; a review that has not run it has not checked the release profile.

Two hosts (REQ-003): **UNVERIFIED**, a draft requirement. Only one machine has run the gate. To verify, on a second host (a different CPU or operating system) use the same git commit and a stable Rust toolchain with no extra crates; record `rustc -vV` and the target triple; run `cargo run --release -p tool-folio-xtask -- determinism` from `tool-folio/` without `--print` and with the committed table. PASS on that host is the evidence; a FAIL lists the rows that differ. 32-bit and big-endian hosts are untested and may fail for reasons the pin cannot separate from a defect. Record the host, `rustc -vV`, the triple and the result in `REVIEW-LOG.md` before changing REQ-003 from draft.

Golden: `cargo xtask golden [--bless]` compares the IR dump of each dumped corpus document (the first tier and the varied flow document and workbook of the second: 10 files) and the layout dump of each such flow document (standard 14 faces) with `golden/corpus/`, keyed by path relative to that directory (REQ-189). The groups `golden/layout` (`crates/layout/tests/golden.rs`) and `golden/tt` (`compat/typeset/tests/tt_corpus.rs`) have their own tests and `FOLIO_BLESS=1`; the gate does not repeat them. `--bless` needs operator approval.

# Verification matrix

Methods: T = unit/integration test, G = golden comparison, F = fuzz/watchdog, I = inspection.
Levels: L1 text, L2 geometry, L3 XML skeleton, L4 pixel.

| REQ | Method | Level | Gate |
|---|---|---|---|
| 001 | T, G | L1 | `determinism` |
| 002 | I, T | n/a | clippy deny set, review |
| 003 | T | bytes | `determinism` on a second host against the same table: **UNVERIFIED** (only one host has run it; recipe in `assurance/README.md`) |
| 004 | T, F, I | n/a | tests, `cargo xtask fuzz` (codec parsers done; font and PDF reader to add), REVIEW-LOG |
| 005 | T | n/a | tests at limit and limit+1 |
| 006 | T | n/a | tests |
| 007 | T | n/a | tests, clippy `arithmetic_side_effects` |
| 008 | T, G | L1, L2 | golden |
| 009 | T | L3 | tests |
| 010 | T | n/a | known-answer vectors |
| 011 | I | n/a | `vendor-check`, lockfile scan |
| 012 | I | n/a | compiler, grep gate |
| 013 | T | n/a | `vendor-check` |
| 014 | I | n/a | `purity` |
| 015 | T | n/a | known-answer, reference and split tests |
| 016 | T | n/a | `tests/zip.rs` determinism and name tests |
| 017 | T | n/a | `tests/zip.rs` truncation, corruption, limit tests; independent review pending (REVIEW-LOG) |
| 018 | T | n/a | `tests/inflate.rs` vectors from Python zlib, caps at limit and limit+1, truncation and corruption; independent review pending |
| 019 | T | n/a | `tests/png.rs` 17 vectors (independent Python encoder, PIL cross-check), limits, bomb, truncation, corruption; independent review pending |
| 020 | T | n/a | `tests/jpeg.rs` hand-built headers, limits, truncation, corruption; independent review pending |
| 075 | T, I | bytes | `tests/deflate.rs` corpus and 2000 property cases, independent block walker; manual oracle with CPython zlib, gzip, pigz |
| 076 | T | bytes | `tests/deflate.rs` golden SHA-256 digests (debug and release), repeat and history tests |
| 077 | T | n/a | `tests/deflate.rs` walker (Kraft, limits), `deflate_huff.rs` unit tests |
| 078 | T | n/a | `tests/deflate.rs` limit boundaries, adversarial and 4 MiB timing tests |
| 079 | T | n/a | `tests/deflate.rs` 2% ratio guard against recorded zlib sizes, pinned lengths |
| 080 | T | n/a | `tests/zip_deflate.rs`; manual oracle `zipfile.testzip`, `unzip -t` |
| 081 | T | bytes | `tests/zip_deflate.rs`, `tests/zip.rs` |
| 082 | T | bytes | `crates/pdf/tests/compress.rs`; manual oracle pdfinfo, pdftotext, gs |
| 083 | T | bytes | docx and xlsx `deflated_package_reads_back_identically...`; manual oracle python-docx, openpyxl, LibreOffice |
| 084 | F | n/a | `cargo xtask fuzz` kind `deflate` |
| 085 | T | bytes | `crates/pdf/tests/pdfa.rs`; manual oracle pdfinfo (Metadata Stream), pdftotext, pdffonts, gs |
| 086 | T | bytes | `crates/pdf/tests/pdfa.rs`, `icc.rs` unit test; manual oracle Pillow ImageCms (littleCMS), strict Python parser |
| 087 | T | L3 | `crates/pdf/tests/pdfa.rs` test XML parser; manual oracle xmllint, pdfinfo -meta |
| 088 | T | n/a | `crates/pdf/tests/pdfa.rs` |
| 089 | T | n/a | `crates/pdf/tests/pdfa.rs`; manual oracle pdffonts |
| 090 | T | n/a | `crates/pdf/tests/pdfa.rs` |
| 091 | T | bytes | `crates/pdf/tests/pdfa.rs` SHA-256 of the pre-F5.7 output |
| 092 | T | n/a | `crates/pdf/tests/pdfa.rs` |
| 093 | T | n/a | `crates/ir/tests/columns.rs` resolution rule at the unit, floor, alignment precedence, dump, capability |
| 094 | T, G | L2 | `crates/layout/tests/columns.rs` (hand-computed edges and text positions), golden `15-table-column-specs` |
| 095 | T | L2 | `crates/layout/tests/columns.rs` 400 random documents against an independent resolver and alignment rule |
| 096 | T | L3, bytes | `crates/docx/tests/columns.rs` (grid, jc, no-spec bytes pinned to the pre-F5.9 build), `crates/conform/tests/columns.rs` (layout against DOCX); manual oracle python-docx and LibreOffice read-back |
| 097 | T, G | n/a | `compat/typeset/tests/columns.rs`, tt goldens (run: cd compat/typeset && cargo test) |
| 098 | T | L3 | `crates/html/tests/blocks.rs` shell goldens, workbook refusal, error pass-through |
| 099 | T, F | L3 | `crates/html/tests/safety.rs` (payloads in every text position, link allow-list, no active content), `crates/html/src/escape.rs`, `cargo xtask fuzz` html kind |
| 100 | T | bytes | `crates/html/tests/image.rs` (independent base64 decoder recovers the JPEG and PNG bytes), `crates/html/src/base64.rs` RFC 4648 vectors |
| 101 | T | L3 | `crates/html/tests/css.rs` stylesheet goldens and token-change test, `crates/html/src/units.rs` |
| 102 | T | n/a | `crates/html/tests/bounds.rs` cap exact at the byte, contents-field blow-up, 3000-row document |
| 103 | T | bytes | `crates/html/tests/bounds.rs` repeat renders, role order, date; `cargo xtask rules` |
| 104 | T, I | L3 | `crates/html/tests/blocks.rs` hand-written goldens; manual oracle python html.parser (balance, unique ids, links resolve), xmllint --html |
| 105 | T | L3 | `crates/html/tests/table.rs` goldens for header rows, spans, widths, alignment |
| 106 | T | n/a | `crates/html/tests/capability.rs`, `crates/ir/tests/capability.rs`, `crates/ir/tests/columns.rs` |
| 107 | F | n/a | `cargo xtask fuzz` html kind, seeds `assurance/fuzz-corpus/html` |
| 108 | T, I | n/a | `crates/fonts-tinos/tests/data.rs`, fontTools and sha256sum on the vendored files, PROVENANCE.md |
| 109 | T, I | L1 | `crates/pdf/tests/render.rs`, manual oracle poppler `pdffonts`/`pdftotext`; Std14 hashes in `crates/pdf/tests/pdfa.rs` |
| 110 | T | L2 | `crates/layout/tests/tinos.rs` |
| 111 | T | n/a | `crates/fonts-tinos/tests/data.rs`, `crates/docx/tests/format.rs`, `crates/layout/tests/format_text.rs` |
| 112 | T | bytes | `crates/conform/tests/baseline.rs` digests taken on dc83792d6 before any change |
| 113 | T | n/a | `crates/ir/tests/format.rs` defaults, bounds, refusals, dump |
| 114 | T | n/a | `crates/ir/tests/format.rs`, `crates/layout/tests/format_theme.rs`, `crates/conform/tests/sheets.rs` |
| 115 | T | n/a | `crates/layout/tests/format_text.rs`, `crates/layout/tests/format_theme.rs` |
| 116 | T, I | L2 | `crates/layout/tests/format_text.rs`, `crates/font/tests/std14_oblique.rs`, `crates/pdf/tests/format.rs`; manual oracle pdffonts |
| 117 | T | L2 | `crates/layout/tests/format_text.rs` measured on the placed items |
| 118 | T | L2 | `crates/layout/tests/format_rows.rs` accountants' test 1 on hand-computed geometry and 250 random tables against an independent resolver |
| 119 | T, I | bytes, L2 | `crates/pdf/tests/format.rs`, `crates/conform/tests/formatting.rs`; manual oracle pdftotext -layout, pdftoppm, pdffonts |
| 120 | T, I | L3, bytes | `crates/docx/tests/format.rs` (XML parsed with the test reader, child order checked); `crates/conform/tests/baseline.rs`; manual oracle python-docx and LibreOffice |
| 121 | T, I | L3 | `crates/docx/tests/format.rs`, `crates/conform/tests/formatting.rs`; manual oracle python-docx reads tcBorders by row role, LibreOffice conversion and pdftoppm |
| 122 | T | L3 | `crates/html/tests/format.rs`, `crates/conform/tests/formatting.rs`, `crates/conform/tests/baseline.rs`; manual oracle python html.parser |
| 123 | T, F | n/a | `xtask/src/fuzz_html_check.rs` tests, `cargo xtask fuzz` html kind |
| 124 | T | L2, L3 | `crates/conform/tests/formatting.rs` |
| 125 | T, G | n/a | `compat/typeset/tests/` (run: cd compat/typeset && cargo test); goldens `assurance/golden/tt` re-blessed |
| 126 | T | L2 | `crates/layout/tests/chrome.rs` |
| 127 | T | L2 | `crates/layout/tests/chrome.rs`, `crates/ir/tests/chrome.rs` |
| 128 | T | L2 | `crates/layout/tests/chrome.rs` |
| 129 | T, I | L3 | `crates/docx/tests/form.rs`; python-docx and LibreOffice run once on `FOLIO_ORACLE_DIR` output |
| 130 | T, I | L3 | `crates/docx/tests/form.rs`; LibreOffice run once |
| 131 | T | L3 | `crates/html/tests/form.rs` |
| 132 | T | n/a | `crates/ir/tests/chrome.rs` |
| 133 | T | bytes | `crates/conform/tests/baseline.rs` (pins), `crates/docx/tests/form.rs` |
| 134 | T, I | L1, L2, L3 | `crates/conform/tests/chrome.rs`, `crates/conform/tests/oracle.rs` (run by hand with `FOLIO_ORACLE_DIR`) |
| 135 | T, I | L2 | `crates/layout/tests/boxes.rs`, `crates/layout/tests/boxes_pagination.rs` (exact fit and one point short) on the placed rectangles and lines; manual oracle pdftoppm on the binder document |
| 136 | T, I | L2 | `crates/layout/tests/boxes.rs`, `crates/layout/tests/boxes_pagination.rs` (page-height sweeps for widow control per paragraph, keep rules, header and footer heights; each checked against a mutant) (groups, page cut, keep rules, header and footer); manual oracle pdftoppm |
| 137 | T, I | L1, L2 | `crates/pdf/tests/boxes.rs` on the content stream; manual oracle pdftotext, pdftoppm |
| 138 | T, F, I | L3 | `crates/html/tests/boxes.rs`, `cargo xtask fuzz` html kind; manual oracle Chrome screenshot of the binder document |
| 139 | T | n/a | `crates/ir/tests/margins.rs`, `crates/conform/tests/boxes.rs` |
| 140 | T | n/a | `crates/ir/tests/margins.rs` defaults, bounds, minimum text area, dump, features |
| 141 | T | L2 | `crates/layout/tests/margins.rs`, `crates/pdf/tests/boxes.rs` |
| 142 | T, I | L3 | `crates/docx/tests/margins.rs`; manual oracle python-docx (sections, margins, distances) and LibreOffice conversion |
| 143 | T, I | L3 | `crates/html/tests/boxes.rs`; manual oracle Chrome print to PDF |
| 144 | T | L2, L3 | `crates/conform/tests/boxes.rs` |
| 145 | T | L2, L3 | `crates/conform/tests/boxes.rs` |
| 146 | T | bytes | `crates/conform/tests/boxes.rs`, `crates/conform/tests/baseline.rs` (existing pins unchanged) |
| 147 | T | bytes | `crates/conform/tests/boxes.rs` (`PINNED_BINDER`) |
| 148 | T | n/a | `compat/typeset/tests/convert.rs` (run: cd compat/typeset && cargo test) |
| 149 | T | n/a | `crates/ir/tests/print.rs`, `crates/xlsx/tests/print_date.rs` (whitelist, 255-character literals, escaped criteria, cached values); openpyxl read back every formula text and cached value |
| 150 | T, I | L3 | `crates/ir/tests/print.rs` (bounds, hostile ranges and margins), `crates/xlsx/tests/print_date.rs` (element order, defined names); openpyxl read back orientation, paper, fit, centring, margins, print area and title rows; LibreOffice could not load any file in this environment, Excel was not available |
| 151 | T, I | n/a | `crates/ir/tests/print.rs` (serials across 1900-02-28/03-01, 2000-02-29, 9999-12-31; non-dates), `crates/xlsx/tests/print_date.rs`; openpyxl read the cells back as datetimes |
| 152 | T | L1, L3 | `crates/conform/tests/dates.rs` |
| 153 | T | bytes | `crates/xlsx/tests/print_date.rs`, `crates/conform/tests/baseline.rs` (existing pins unchanged) |
| 154 | T | bytes | `crates/csv/tests/csv.rs` |
| 155 | T | n/a | `crates/calc/tests/ops.rs` (operators, precedence, coercion, error propagation, references, quoted sheets, names), `crates/calc/tests/decimal.rs`; Excel was not available: expected values are from Excel's documented behaviour |
| 156 | T | n/a | `crates/calc/tests/funcs.rs` (whitelist and evaluator compared as sets; every function called in upper and lower case; aggregate, logic, text cases) |
| 157 | T | n/a | `crates/calc/tests/funcs.rs` (operator and wildcard tables, `~` escapes, text numbers, bulk empty count over a whole column) |
| 158 | T | n/a | `crates/calc/tests/funcs.rs` (half away from zero, down, negative digits, 1.005) |
| 159 | T | n/a | `crates/calc/tests/decimal.rs` (overflow table, inexact flag, tolerance 0 and 15-digit comparison, number text) |
| 160 | T | n/a | `crates/calc/tests/verify.rs` (18-function ledger clean, one wrong cache per function flagged, chains, errors as text, missing and duplicate cells) |
| 161 | T, F | n/a | `crates/calc/tests/bounds.rs` (cycles, 100 000-cell chains, huge ranges, depth, nodes, work, text growth, malformed text), `cargo xtask fuzz` formula kind (`--iters 3000 --seed 3`: 123 000 mutants of 41 seeds, none panicked; the formula seeds are 4 of the 41) |
| 162 | T | bytes | `crates/conform/tests/formulas.rs`, `crates/conform/tests/baseline.rs` (existing pins unchanged) |
| 163 | T, I | bytes | `tests/facade.rs` (each target on a synthetic document: `%PDF-` header, `word/document.xml`, HTML text, `xl/workbook.xml`, CSV rows), offline consumer build outside the repository (`CONSUMING.md` section 3) |
| 164 | T | n/a | `tests/facade.rs` (every wrong body/target pair, bad sheet index, bad date, file-size limit) |
| 165 | T | bytes | `tests/facade.rs` (two renders of the same call equal, five targets, default and non-default options; equality of repeated renders is what is proved, not the absence of clock or environment reads) |
| 166 | T | bytes | `tests/facade.rs` (facade bytes and notes equal the backend's for all five targets with default and non-default limits, all three font choices, PDF options, style map, CSV sheet 1, a non-default theme, Store level and CSV BOM, each shown to change the bytes; Options.limits replaces pdf.limits; a limit reaches every backend; Error::Fonts, Display and source), `crates/conform/tests/baseline.rs` (existing pins unchanged) |
| 167 | T | n/a | `crates/ir/tests/parts.rs` |
| 168 | T | L2 | `crates/layout/tests/parts.rs` (per-part totals, an empty restarting section starts no part), `crates/layout/src/lib.rs` (unit test) |
| 169 | T | L2 | `crates/layout/tests/parts.rs` |
| 170 | T | L3 | `crates/docx/tests/fields.rs` (every header and footer slot asks Word to update), `crates/ir/tests/parts.rs` (SECTIONPAGES loss note); Word not available, cached `1` until fields update |
| 171 | T | n/a | `crates/html/tests/blocks.rs` (page reference dropped without a dangling space) |
| 172 | T | L1, L3 | `crates/conform/tests/parts.rs` |
| 173 | T | bytes | `crates/conform/tests/baseline.rs` (existing pins unchanged), `crates/layout/tests/parts.rs` |
| 174 | T | n/a | `crates/ir/tests/edge_band.rs` |
| 175 | T | L2 | `crates/draw/src/lib.rs`, `crates/conform/tests/edge_band.rs`, `crates/pdf/tests/edge_band.rs`; `Outer` after a merge follows the part's own page index (documented, not corrected) |
| 176 | T | L1 | `crates/pdf/tests/edge_band.rs`, `tests/facade.rs` (fill rectangle operands and colour) |
| 177 | T | bytes | `crates/conform/tests/edge_band.rs`, `crates/conform/tests/baseline.rs` (existing pins unchanged) |
| 178 | T | n/a | `crates/ir/tests/edge_band.rs`, `crates/conform/tests/edge_band.rs` |
| 179 | T, I | L1 | `crates/pdf/tests/merge.rs` (page labels with offsets); poppler and Ghostscript once on merged files (project-source), pypdf also run by custody |
| 180 | T, F | n/a | `crates/pdf/tests/merge.rs` (forged files with a recomputed `/ID`, aggregate size and the limits), `crates/pdf/src/objects.rs`; the trailer `/ID` is a checksum against accidental damage only, not authentication: the structural parse is the gate |
| 181 | T, I | L1 | `crates/pdf/tests/merge.rs` (outline, grouping above 8191 pages); poppler and Ghostscript once, pypdf also run by custody |
| 182 | T | L1 | `crates/pdf/tests/merge.rs` |
| 183 | T | L1 | `crates/pdf/tests/merge.rs` |
| 184 | T | L1 | `crates/pdf/tests/merge.rs` |
| 185 | F, T | n/a | `cargo xtask fuzz` (pdf kind), `crates/pdf/tests/merge.rs` |
| 186 | T | bytes | `cargo xtask determinism` (two renders in process), `xtask/src/determinism.rs` tests |
| 187 | T | bytes | `cargo xtask determinism` and `cargo test --workspace`, each in debug and in release, against `assurance/golden/determinism.tsv`. Runbook for the release half: `cargo run --release -p tool-folio-xtask -- all` and `cargo test --workspace --release`; `cargo xtask all` alone is debug only and prints a note saying so |
| 188 | T | n/a | `xtask/src/determinism.rs` tests (negative rows, malformed table, target coverage, `run` against a temporary root) |
| 189 | G | L1, L2 | `cargo xtask golden` against `assurance/golden/corpus/` (10 files); `xtask/src/golden.rs` tests, including `the_committed_goldens_match_a_fresh_render` |
| 190 | T | bytes | the 26-row table `assurance/golden/determinism.tsv`; `cargo xtask determinism`; `xtask/src/corpus.rs` test |
| 191 | T, F | n/a | `cargo xtask fuzz` html kind, seeds `assurance/fuzz-corpus/html/{rules,slots,blanks,chrome}.bin`; `xtask/src/fuzz_html*.rs` tests |
| 192 | T, I | L3 | `crates/xlsx/tests/recalc_hidden.rs`, `tests/facade.rs`; openpyxl read `wb.calculation.fullCalcOnLoad` |
| 193 | T, I | L3 | `crates/ir/tests/hidden.rs`, `crates/xlsx/tests/recalc_hidden.rs`, `crates/csv/tests/csv.rs`; openpyxl read `sheet_state` |
| 194 | T, I | L2, L3 | `crates/layout/tests/parts.rs`, `crates/pdf/tests/pageref_links.rs`; `pdfinfo -dests`, `pdftotext`, Ghostscript on the written files (`FOLIO_ORACLE_DIR`); no PDF/A or PDF/UA validator |
| 195 | T, I | L3 | `crates/pdf/tests/pageref_links.rs`; `pdfinfo -dests` and Ghostscript on the merged file |
| 196 | T | n/a | `crates/ir/tests/consumer_feedback.rs`, `crates/ir/tests/columns.rs` |
| 197 | T | n/a | `crates/ir/tests/consumer_feedback.rs` |
| 198 | T | n/a | `crates/ir/tests/consumer_feedback.rs` |
| 199 | T | n/a | `tests/facade.rs` |
| 200 | T, I | L1, L3 | `crates/pdf/tests/binder.rs`, `crates/pdf/tests/merge.rs`; `determinism` (26 rows unchanged); `pdfinfo` and Ghostscript on the written binder |
| 201 | T, I | L1, L2, L3 | `crates/pdf/tests/binder.rs`; pdftoppm render of a slip sheet |
| 202 | T, I | L2 | `crates/pdf/src/stamp.rs`, `crates/pdf/tests/binder.rs`; pdftoppm render of the three rotated pages (upright button at the visual lower right) |
| 203 | T | L2, L3 | `crates/pdf/tests/binder.rs`, `crates/pdf/src/stamp.rs` |
| 204 | T | L3 | `crates/pdf/tests/binder.rs` |
| 205 | T | L3 | `crates/pdf/tests/binder.rs` |
| 206 | T, I | L3 | `crates/pdf/tests/binder.rs`; Ghostscript on the PDF/A binder; no PDF/A or PDF/UA validator |
| 207 | T | L3 | `crates/pdf/tests/binder.rs` |
| 208 | T, F | L3 | `crates/pdf/tests/binder.rs`, `crates/pdf/src/stamp.rs` |
| 209 | T | L3 | `crates/pdf/tests/binder.rs` |
| 210 | T | n/a | `tests/facade.rs` |
| 211 | T, F | L3 | `crates/pdf/tests/binder.rs`, `crates/pdf/tests/merge.rs`; `cargo xtask fuzz` |
| 212 | T | L3 | `crates/pdf/tests/binder.rs`, `crates/pdf/src/scan.rs` |
| 213 | T | L3 | `crates/pdf/tests/binder.rs` |
| 214 | T | n/a | `crates/pdf/tests/binder.rs`, `crates/pdf/src/binder.rs` |
| 215 | T | n/a | `crates/pdf/tests/binder.rs`, `crates/pdf/src/binder.rs` |
| 216 | T | n/a | `crates/pdf/tests/binder.rs` |
| 217 | T, F | L3 | `crates/pdf/tests/binder.rs`, `crates/pdf/src/stamp.rs`; `cargo xtask fuzz` |
| 218 | T | bytes | `crates/pdf/tests/binder_options.rs` (SHA-256 pins of five binders), `crates/pdf/src/binder.rs`, `crates/pdf/src/stamp.rs`; `determinism` (26 rows unchanged) |
| 219 | T | L1, L2, L3 | `crates/pdf/tests/binder_options.rs` (text positions and rules read from the slip content streams, links counted), `crates/pdf/src/binder.rs` |
| 220 | T | L1, L3 | `crates/pdf/tests/binder_options.rs` |
| 221 | T | L2 | `crates/pdf/tests/binder_options.rs`, `crates/pdf/src/stamp.rs` |
| 222 | T | L2 | `crates/pdf/tests/binder_options.rs`, `crates/pdf/src/stamp.rs` (rotations 0, 90, 180, 270) |
| 223 | T | L3 | `crates/pdf/tests/binder_options.rs` |
| 224 | T | L1, L2 | `crates/pdf/tests/binder_options.rs` (content stream operators and positions) |
| 225 | T | L3 | `crates/pdf/tests/binder_options.rs`, `crates/pdf/src/binder.rs` |
| 226 | T | L3 | `crates/pdf/tests/binder_options.rs` (name tree entries and link targets read back) |
| 227 | T, F | n/a | `crates/pdf/tests/binder_options.rs`; `cargo xtask fuzz` (pdf kind, binder_options arm) |
| 228 | T | L3 | `crates/pdf/tests/binder_options.rs`; no PDF/A or PDF/UA validator, no viewer followed a link |
| 229 | T | n/a | `tests/facade.rs` |
| 230 | T, F | L3 | `crates/pdf/tests/binder_options.rs`, `crates/pdf/tests/merge.rs`; `cargo xtask fuzz` |
| 240 | T | L2 | `crates/layout/tests/tabs.rs` |
| 241 | T | L2 | `crates/layout/src/text.rs`, `crates/layout/tests/tabs.rs` |
| 242 | T | L2 | `crates/layout/tests/tabs.rs` (layout dump equal to the space form) |
| 243 | T | L2 | `crates/layout/tests/tabs.rs` |
| 244 | T, F | L2 | `crates/layout/tests/tabs.rs` |
| 245 | T | L2, L3 | `tests/tab_parity.rs`; Word not run |
| 246 | G, T | bytes | `determinism`, `golden` |
| 250 | T | L3 | `crates/docx/src/options.rs`, `crates/docx/tests/options.rs` |
| 251 | T | L3 | `crates/docx/tests/options.rs`, `tests/facade.rs`; `determinism` (26 rows unchanged) |
| 252 | T | L3 | `crates/docx/src/options.rs`, `crates/docx/tests/options.rs` |
| 253 | T, I | L3 | `crates/docx/tests/options.rs`; the consumer's style-set rule shape re-implemented over a probe file |
| 254 | T | L3 | `crates/docx/src/options.rs`, `crates/docx/tests/options.rs` |
| 255 | T, I | L3 | `crates/docx/tests/options.rs`; the consumer's direct-formatting rule shape re-implemented over a probe file |
| 256 | T | L3 | `crates/docx/tests/options.rs` |
| 257 | T | L3 | `crates/docx/tests/options.rs`, `tests/facade.rs` |
| 258 | T | L3 | `crates/docx/tests/options.rs` |
| 259 | T | L3 | `crates/docx/src/options.rs`, `crates/docx/tests/options.rs`; the name list is a list, not a schema (no Word or schema validator on this VM) |
| 260 | T | L2, L3 | `crates/docx/tests/options.rs` (the indent against a layout run with the Tinos faces) |
| 261 | T | L3 | `crates/docx/tests/options.rs` |
| 262 | T | L1, L2 | `crates/layout/src/text.rs`, `crates/layout/tests/tabs.rs` (layout dump); `determinism` (26 rows) and `golden` (10 dumps) unchanged |
| 263 | T | n/a | `crates/docx/src/options.rs` |
| 264 | T | L1, L3 | `crates/pdf/tests/binder_options.rs` |
| 265 | T | n/a | `crates/pdf/src/binder.rs`, `crates/pdf/tests/binder_options.rs` |
| 266 | T | n/a | `crates/pdf/tests/binder_options.rs` |
| 267 | T | L3 | `crates/pdf/tests/binder_options.rs` (destinations read back with the test reader; no viewer) |
| 268 | T | L1, L3 | `crates/pdf/src/binder.rs`, `crates/pdf/tests/binder_options.rs` |
| 269 | F | n/a | `cargo xtask fuzz` (pdf kind) |

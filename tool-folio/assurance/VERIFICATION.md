# Verification matrix

Methods: T = unit/integration test, G = golden comparison, F = fuzz/watchdog, I = inspection.
Levels: L1 text, L2 geometry, L3 XML skeleton, L4 pixel.

| REQ | Method | Level | Gate |
|---|---|---|---|
| 001 | T, G | L1 | `determinism` |
| 002 | I, T | n/a | clippy deny set, review |
| 003 | T | bytes | `determinism` (debug vs release, cross-host) |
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

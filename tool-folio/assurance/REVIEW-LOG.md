# Independent review log

One entry per merged phase. The reviewer must not be the author of the code under review.
Mandatory for anything that parses untrusted input (codec, font, PDF reader). Findings need a disposition: fixed, accepted (with reason) or deferred (with owner).

| Date | Phase | Reviewer | Scope | Findings | Disposition |
|---|---|---|---|---|---|
| 2026-11-21 | F1 (codec: ZIP, inflate/zlib, PNG, JPEG header, SHA-256, CRC-32, Adler-32; core Limits) | Fresh agent session (read-only; no prior context; own scratch dir) | Full read plus differential tests against zlib, hashlib, Python zipfile, unzip, PIL and an independent PNG oracle (3000 images); CRC-repairing mutation fuzz (5 x 60k); 49 source mutants against the test suite (all killed) | 11 findings: 1 high, 2 medium, 6 low, 2 info (details below) | See disposition table |

## F1 review findings and dispositions (2026-11-21)

| # | Sev | Finding | Disposition |
|---|---|---|---|
| 1 | high | `to_rgba8` quadratic in tRNS length (key rebuilt per pixel; tRNS length unchecked) | FIXED: tRNS length validated per colour type at decode; key parsed once to `Option<[u16;3]>`; test `a_huge_trns_chunk_is_rejected_at_decode_time` |
| 2 | medium | PNG chunk-order rules unenforced | FIXED: state machine (IHDR first, PLTE once and only where allowed, tRNS once after PLTE, consecutive IDAT, empty IEND, chunk-type letters and reserved bit); tests in `tests/png.rs` |
| 3 | med/low | Fixed Huffman tables rebuilt for every fixed block | FIXED: built once per stream; test `many_empty_fixed_blocks_decode_in_linear_time` |
| 4 | low | ZIP writer accepted names over 65,535 bytes (corrupt output) | FIXED: rejected regardless of `Limits`; test |
| 5 | low | Writer emitted 0xFFFF entries / 0xFFFFFFFF sizes and offsets that the reader treats as zip64 | FIXED: entries capped at 65,534, sizes and offsets below `u32::MAX`; boundary round-trip test |
| 6 | low | Entry data could overlap the central directory or other entries | FIXED: data end must not pass the central directory start; sorted span check rejects overlapping entries; tests |
| 7 | low | Duplicate JPEG SOF accepted (last wins) | FIXED: error on a second frame header |
| 8 | low | Incomplete single-symbol code of any length accepted | FIXED: matches zlib (incomplete only when the longest code is 1 bit); vectors verified against zlib |
| 9 | info | EOCD inside an archive comment is read as the archive | DOCUMENTED on `ZipArchive::parse`; test pins the behaviour (matches common tools) |
| 10 | low | Memory about 3x the entry cap; writer buffered past `max_file_bytes` | PARTLY FIXED: writer now checks `max_file_bytes` per entry. PNG path still holds IDAT, inflated and unfiltered copies. ACCEPTED for now; revisit with in-place unfilter and capacity hints in F5 when images are embedded (owner: project-source) |
| 11 | info | Names: drive letters and control characters; JPEG `Lf` and sampling factors; `Limits` setters missing | FIXED: names, JPEG length and sampling checks, setters for depth, glyphs, cells. NOT CHANGED, by design: names without the UTF-8 flag are read as UTF-8; central directory is authoritative over local headers; trailing bytes after the zlib trailer are ignored; CINFO window not enforced; several `unwrap_or(0)` defences remain (unreachable by construction) |
| T | gap | Test gaps: no CRC-repairing fuzz; no time watchdog; JPEG truncation asserted nothing; REQ-006 partly unmet | FIXED: `cargo xtask fuzz` repairs PNG CRCs on half the mutants and fails any input over 2 s; JPEG truncation now asserts an error; reader name limit tested; remaining REQ-006 fields (depth, glyphs, cells) have setters but no consumer yet, so REQ-006 stays `draft` until the font and layout crates use them |
| 2026-11-21 | F1.8 re-verification (commit 8de324972) | Same reviewer session (resumed) | Re-ran its own reproducers, CRC-repairing fuzz (5 formats x 30k), zlib/ZIP/PNG oracle suites, PIL and ImageMagick images; 22 new source mutants of the added code | Findings 1-8 and 11: all FIXED. No blocking new defects. 71 of 71 mutants killed (49 earlier + 22 new). Reviewer judges REQ-017..020 verifiable | REQ-017, 018, 019, 020 set to `verified`. Notes accepted: (a) decoder is stricter than libpng (refuses tRNS on alpha types, duplicate PLTE/tRNS, PLTE in gray) by design; (b) gray/RGB tRNS key below 16 bits is compared unmasked (libpng masks): only affects malformed encoders, revisit if a real file needs it; (c) drive-letter rule also rejects names like `a:b`, acceptable. Finding 10 (PNG memory ~3x cap) stays a known limit, owner project-source, revisit in F5 |


## Review 2: TrueType parser, subsetter, metrics (2026-11-22, independent agent, read-only)

Method: line-by-line read; 600,000 structure-aware fuzz cases (about 1.0M subset calls) with allocation tracking and watchdog; cross-check against fontTools on 48 system fonts; fontTools validation of 576 subsets.

| # | Severity | Finding | Disposition |
|---|---|---|---|
| 1 | blocking | subset(): loca aliasing gave 339x output amplification (397 KB font to 134 MB; 64 KB glyphs aborted the process) | Fixed: Font::parse requires loca non-decreasing and inside glyf; build_glyf enforces a max_file_bytes budget; both reproductions now rejected at parse; REQ-054 tests |
| 2 | should-fix | closure work stack could hold 256 entries per glyph | Fixed: only unvisited glyphs are pushed |
| 3 | should-fix | cmap format 4 linear scan (125 us per character on a 65 KB font) | Fixed: endCode sortedness validated at parse; binary search |
| 4 | should-fix | check_embedding failed open on a short OS/2 | Fixed: OS/2 under 10 bytes is rejected at parse; missing OS/2 remains allowed (documented) |
| 5 | should-fix | postscript_name allowed PDF delimiters and any length | Fixed: delimiters rejected, 63 characters at most |
| 6 | note | parse accepted head tables subset rejected | Fixed: head must be 54 bytes or more |
| 7 | note | max_depth applied to non-composite glyphs | Fixed: only when following a component |
| 8 | note | truncated composites were copied | Fixed: rejected as Malformed |
| 9 | note | whole-font rejection on cmap oddities | Accepted: strict by design; revisit if real fonts hit it |
| 10 | note | std14 gaps (superscripts, Euro, 0x80-0x9F set) | Fixed: 31 extra WinAnsi entries per font from the AFM files |
| 11 | note | tests weak: fuzz target skipped subset; fontTools test unexecuted | Partly fixed: xtask fuzz ttf now runs subset, embedding check, map_text; new regression tests. Still open: committed fontTools subset check needs a CI hook (manual oracle only) |

Verdict before fixes: not acceptable for untrusted input (finding 1). After fixes: findings 1-8 and 10 closed with regression tests and the PoC fonts rejected; a short re-verification by a reviewer is still advisable before REQ-004 is closed.

## Review 3: DOCX, XLSX and CSV writers (2026-11-22, independent agent, read-only)

Method: read all sources; XSD validation of every part against ISO 29500 transitional schemas; python-docx and openpyxl round-trips; LibreOffice Writer rendering; injection and resource probes.

| # | Severity | Finding | Disposition |
|---|---|---|---|
| D1 | blocking | ordered lists did not restart | Fixed: startOverride per w:num |
| D2 | blocking | a section without header/footer inherited the previous one | Fixed: empty part written when any section has one |
| D3 | should-fix | paragraph and run styles shared an id | Fixed: TSP_ / TSC_ prefixes |
| D4 | should-fix | style names equal ignoring case | Fixed: numeric suffix on collision |
| D5 | should-fix | updateFields prompt in Word | Accepted by design (cached values are stale otherwise); to document for customers |
| D6 | should-fix | part or body ending in a bare table | Fixed: trailing paragraph |
| D7 | should-fix | widowControl switched off by default | Fixed: element only when requested |
| D8 | should-fix | no fonts in docDefaults, header/footer distance 0, no page size cap | Partly fixed: header/footer distance follows the margin; fonts come with tokens (F3.4 follow-up); page cap not yet added |
| D9-D12 | note | CR in text, bookmark rules, empty run role, capability matrix claimed images | Fixed (images now Rejected for DOCX until written) |
| X1 | blocking | defined names Excel repairs (_xlnm., R1C1) | Fixed |
| X2 | should-fix | number format syntax | Fixed: quotes, brackets, sections checked |
| X3 | should-fix | sheet-name rules (apostrophes, History, UTF-16 length, case fold) | Fixed |
| X4 | should-fix | formula whitelist bypass with a space before the parenthesis | Fixed |
| X5 | should-fix | no formula grammar, semicolons, depth | Partly fixed: semicolons rejected, depth 64, edge operators rejected; full grammar not done |
| X6 | should-fix | quadratic formula handling | Fixed: ordered map and set; counts capped by max_cells; 20,000-formula tests |
| X7 | note | unbounded number length | Fixed: 40 characters |
| C1 | should-fix | visible apostrophe in CSV | Documented; option to turn off |
| C2 | should-fix | control characters in CSV | Fixed: rejected |
| C3-C4 | note | empty row, size check after a huge row | Open (notes) |
| T | test quality | well_formed helper weak; tests do not use XSD or independent readers | Open: add XSD and python-docx/openpyxl checks as a gate (needs the schema files; currently found under a skills directory, not committed) |

Verdicts before fixes: DOCX no, XLSX no, CSV yes with caveats. After fixes the blocking items are closed with regression tests (REQ-049, REQ-053).

## Review 4: page layout (crates/layout), commit 37a277dfa

Independent reviewer, attack-based, PoCs outside the repository. Findings and dispositions:

- B1 body page field kept a stale width after the real label was placed: FIXED (placeholder sized to widest digits, real label measured at placement, later items shifted).
- B2 trailing and section-final page breaks left blank pages: FIXED (break is pending; an empty section gives no page).
- B3 oversize table row split was superlinear (80000 words: 22 s): FIXED (shared cells, prefix heights, lazy fragments; 0.19 s release).
- S1 memory and time grew before limits were charged: FIXED (text and line charges; default text cap stays loose, small limits fail fast).
- S2 heading stranded before an unsplittable widow/orphan block: FIXED.
- S3 long keep-with-next chain stranded last heading: FIXED (best effort when the chain is taller than a page, stated in REQ-056).
- S4 short row cut because a repeated header took space: FIXED (repeat suppressed on that page).
- S5 substituted-glyph count depended on location: FIXED (counted per drawn occurrence).
- S6 cell strokes left the content box: FIXED (inset by half the rule width; invariants include stroke).
- N3 repeated header items flagged `repeated`; N4 empty link target Invalid; N5 marker width over all markers; N9 chrome size in header/footer tables and theme bounds: FIXED.
- N1, N2, N6 (Std14 ascent/descent hard-coded), N7, N8: not changed. N8 hostile geometry swept clean.
- Open limits (in REQ text): shared table borders draw twice; anchors in headers and footers are not recorded; wrap breaks per character not per grapheme cluster; default text cap loose.

A short re-verification by a fresh reviewer is advisable before REQ-055/056/058/061 are treated as closed for tagged PDF work.

## Review 5: render_pdf and table of contents (commit 542a61c9a)

Independent reviewer; structure checked by own parser plus gs, pdfinfo, pdftotext, pdffonts; 3300 random TOC documents and a 1500-seed layout fuzz found no invariant violation; output identical across debug/release, time zone and locale. Dispositions:

- F1 wrapped headings gained a space at every break: FIXED (TextItem.space_after; titles exact against IR text).
- F2 link-only heading dropped from TOC/outline: FIXED (keyed by IR block; invisible-text headings skipped everywhere, including the destination).
- F3 no /PageLabels: FIXED (runs from Page.label; absent when no restart).
- F4 TrueType re-parsed per text item: FIXED (glyph lookup cache; debug 14.9 s to 2.4 s writer part on 5000 headings; small gain in release).
- F5 reserved folio-toc- prefix: FIXED (rejected for user anchors).
- F6a bookmark title cut at 4096 bytes; F6b destination and bookmark counts use max_cells; F6c calendar-correct dates shared by IR and writer; F6d page size cap 200 in in IR: FIXED. F6d link naming NOT FIXED (FolioError carries static text); `bad_links()` lists offending links instead.
- N1 pass limit wording and fixed-point driver test; N2 clickable gap and indent clamp; N4 /Lang: FIXED.
- Test quality: TrueType tests in layout and pdf now fail without Liberation unless FOLIO_ALLOW_MISSING_FONT=1; font crate tests still skip (open). Destination x/y and annotation Rects now checked.
- N3 loose default text cap: open, documented.

## Review 6: tagged PDF (commit f0ead1cc4)

Independent reviewer with its own PDF parser and validator; no blocking defect. Structure (MCIDs, ParentTree, OBJR, table/list/TOC shapes, paint order) validated in all scenarios including 130-page and 5000-heading TOCs, 60k paragraphs and 20k-row tables; output identical across runs and debug/release. No third-party PDF/UA validator exists on this VM, so no PDF/UA conformance is claimed. Dispositions:

- 1 structure limits reused input limits: FIXED (element cap 4 x max_cells, depth max_depth + 8).
- 2 DisplayDocTitle without a title: FIXED (written only with a title).
- 3 restore() inside an open marked sequence: FIXED (refused).
- 4 marks without a structure tree: FIXED (rejected at build).
- 5 empty /K: FIXED (omitted).
- 6 arrays over 8191 elements: FIXED (grouping into Div/Part/TBody/Span, split L, number and name trees with /Kids and /Limits, page tree grouping). Large lists become several L elements (open).
- 7 header/footer links: kept as bare Link elements in one trailing Div, now tested.
- 8 heading level skips are input properties; stated in REQ-066.
- 9 BDC tags are standard types; no RoleMap needed; noted.
- Test gaps filled (12 tests); circular count replaced.
- Open: XMP/PDF-UA identification (F5.7); no real validator; pages over 8191 marked-content ids rejected.

## Review 7: images (commit 20bd1f790)

Independent reviewer with PIL, pdfimages, pdftoppm and gs as oracles; about 55k mutants with no panic; PNG passthrough matrix (all colour types and depths, palette, tRNS, split IDAT) and JPEG (baseline, progressive, Adobe CMYK Decode) rendered correctly; output identical across debug and release. No blocking defect. Findings sent for fixing:

- S1 16-bit gray/RGB tRNS colour key ignored by poppler and gs (compare high byte only): route to the alpha path.
- S2 decompression amplification in the alpha path (249 KB PNG to 256 MB PDF, 11.7 s, 1 GB): expanded-size cap checked from the header.
- S3 JPEG end-marker rule rejected trailers over 30 bytes and accepted scanless files: walk the marker structure, cut at EOI, require a scan.
- S4 explicit width and height failed when natural size rounded to zero: explicit sizes return first; absurd densities ignored.
- S5 layout and writer disagreed on pHYs after IDAT: one rule in both parsers.
- N1-N8: palette index check, tRNS key masking, zlib trailing bytes cut, keep-with-next with a page-sized image documented, alt text length bound, image id owner check, hash once per run, degenerate size rejected.
- Test quality: REQ-072 tests circular (no decode back), REQ-074 sweeps broke CRCs so mutants never reached the decoder: fixed with decode-back tests, CRC-repairing sweeps and real multi-chunk fixtures.

Dispositions (build agent's report, gate re-run by the session): S1-S5 and N1-N8 fixed with regression tests. S2 cap is max_entry_bytes/16 from the IHDR (8000x8000 RGBA rejected in 27 ms); a passthrough (non-alpha) bomb is still bounded only by max_entry_bytes (about 4 s for an 8000x8000 RGB file). S3 uses one shared jpeg_end() that walks markers and cuts trailers. N2 chosen as reject (stricter than libpng). 16-bit key images now go through a soft mask; poppler and gs render the keyed pixel transparent. Test-quality gaps closed with decode-back tests, CRC-repairing sweeps and Pillow fixtures. Manual oracles: pdftoppm and gs agree. Open: YCCK (Adobe transform 2) rendering unverified; no ICC; interlaced PNG, GIF, SVG unsupported.

## Review 8: DEFLATE/zlib encoder (commit bfbf23c6e)

Independent reviewer with its own strict DEFLATE validator, CPython zlib, gzip, pigz, unzip, and an independent dynamic-programming check of the length-limited Huffman code; about 5000 inputs around window and block boundaries, hash-colliding triples, single-symbol and skewed histograms, 1 MiB and 8 MiB adversarial inputs (slowest 2.9x zlib 6, no 10x case), extreme Limits grid, cost-model instrumentation (estimated bits equal emitted bits in 2578 blocks), debug/release byte equality. No correctness defect and no blocking finding. Notes, all addressed in the follow-up commit:

- zlib_compress made a second full copy of its output: FIXED (header and trailer written into one vector; REQ-078 wording corrected).
- Tests looser than REQ numbers: FIXED (pinned lengths, 2 percent ratio guard on 7 generated inputs, release-only timing bound, test that binds the 15-bit limit, exhaustive-optimum check of the limiter).
- Fuzz kind produced single-block inputs only: FIXED (grown 40 to 160 KB mutants; about 6 s added).
- Encoder and decoder share length/distance tables: FIXED (RFC 1951 values typed in tests; 288-symbol fixed code lengths).
- PDF plane and stream, and ZIP entry, failed instead of storing when deflate would break a cap: FIXED (stored fallback).
- Open: nothing in the repository forces release-mode test runs (the gate script is a session helper, not committed); compression of crafted colliding-triple input is 10 percent larger than zlib 6 (within the 1.15 bound); XLSX not opened in LibreOffice Calc (not usable on this VM).

## Review 9: PDF/A structure, XMP, generated sRGB profile, PDF/UA identification (commit 0cb2a873d)

Independent reviewer with its own PDF and ICC parsers, lxml and xmllint, fontTools and littleCMS; veraPDF, qpdf, mutool and exiftool are not installed, so no PDF/A or PDF/UA validator ran and every clause statement is from the reviewers' and author's knowledge of the standards. Confirmed independently: pdfa=None output byte-identical to the pre-F5.7 commit for 16 option combinations; structure, xref, lengths, filters, metadata stream, output intent, fonts (every /W entry equals the embedded hmtx advance), ICC profile parse and littleCMS conversion within one 8-bit level, determinism. Findings and dispositions:

- S1 string limit covered only Info: FIXED (every emitted string against 32767 bytes and every name against 127; link /Contents cut under pdfa).
- S2 carriage return disagreement between Info and XMP: FIXED (character reference; test parser now normalises line ends like XML 1.0; masking removed).
- S3 pdfuaid:part written by default while known failures exist: FIXED (opt-in; when on, title, language, first heading H1, no skipped heading level, tables need a header cell are enforced; the checked and unchecked conditions are listed in REQ-088).
- S4 non-standard structure types and long names in the low-level API: FIXED (documented standard list; others refused under pdfa).
- N2 output intent name claimed the registered profile: FIXED (distinct name, RegistryName dropped, profile description text matches). N3 metadata checked before heavy work: FIXED. N4 year 0000: FIXED in the IR (also affects DOCX and XLSX dates). N5, N6: noted as unverified in REQ-085.
- Open: no validator; CR covered only by the test's own XML parser; standard-types list and clause details from memory; link /Contents cap can be lifted by raising max_name_bytes (then refused, not cut); nested-table TH counts for the outer table.

## Review 10: per-column table widths and alignment (commit 45a7e38bf)

Independent reviewer with a geometry checker, python-docx and LibreOffice; 9000 random documents, and byte identity of tables without column specs on 7500 files, both clean. DOCX widths read back by python-docx ([936, 4000, 2552, 1872] twips on the reviewer's sample, the oracle TRACE cites for REQ-096) and by LibreOffice agreed with the grid. No blocking defect. Findings and dispositions:

- 1 validate did not enforce a minimum column width, and DOCX wrote a 0-twip `w:gridCol` for `[Fixed(100 EMU), Auto]`: FIXED. `validate` applies a theme-independent floor of 3 pt (`MIN_COLUMN_EMU`) to every resolved column (`Invalid("table column is narrower than 3 pt")`; `[Fixed(100), Auto]` and `[Percent(9999), Auto]` now fail in validate, layout and DOCX with that message); the theme-dependent rule (two paddings plus the body size) stays in layout only; the DOCX writer also refuses a column that rounds to 0 twips (a guard the floor makes unreachable through `render_docx`, tested directly in a unit test).
- 2 adapter percentage scaling could leave the sum above 100 % (`scaled.max(1)`): FIXED. Largest-remainder allocation to exactly 100 %, the excess from columns held at 0.01 % taken off the widest columns; more than 10000 percentage columns fall back to equal columns with a note. Tested with 99.99 % plus 200 x 0.01 % and 3 x 50 %.
- 3 adapter `Pt(700)` and `Pt(300)` + `Pct(50)` on 468 pt failed the whole conversion (a regression from before column specs): FIXED. Every column scaled by the same ratio with a note (a lone `Pt` wider than the text is clamped to it); a single `Pct(100.01)` is scaled like several (it used to be `Invalid`).
- 4 DOCX table width and section text width could differ by a twip on pages that are not whole twips: FIXED. The text width is the content width in EMU rounded once to twips (what tables resolve against) and the right margin takes the rounding; pages of whole twips are unchanged. Tested on width 635 x 11905 + 300, margin 635 x 1417 + 400.
- 5 REVIEW-LOG entry and VERIFICATION rows: this entry, and rows for REQ-085 to REQ-097.
- 6 `Cell.align` in a sheet is ignored: REPORTED, not refused. Feature::ColumnLayout is now reported for a sheet cell that sets `align`, so `check_target` for XLSX and CSV returns a degraded note; validation accepts it (REQ-093).
- 7 test quality: FIXED. REQ-095 is a random test over sections of different sizes, orientations and margins with header and footer tables, checking every cell rectangle and text line against an independent resolver and alignment rule (399 of 400 documents laid out, 1 refused, 16561 cells and 18349 lines checked); a cross-consumer test compares layout and DOCX widths for random specs on pages of any raw EMU size; the no-spec DOCX bytes are pinned by SHA-256 computed on the pre-F5.9 commit (278957e02, built from `git archive`); adapter tests for items 2 and 3.
- Deliberate consequence of 4: a table without specs on a page that is not a whole number of twips is now one twip wider or narrower than before (it follows the text area); whole-twip pages are byte-identical to the pre-F5.9 output.
- Open: tool-typeset truncates body cells with an ellipsis where folio wraps them, so long tables stay taller (REQ-097 notes); the pixel difference of the long tables did not improve with widths alone; rules, indent roles and total or subtotal rules are the next task.

## Review 11: HTML backend (commit dc105bf52)

Independent reviewer with its own tag-balance and id checker (Python html.parser), a copy of the crate with internals exposed, and 27 mutants of the html and ir sources; 6000 generated documents (3681 rendered, 3000 saved and parsed) with hostile text, titles, authors, theme role names and link targets; base64 against Python on every remainder; unit conversion at the i64 extremes; 225 Auto/Percent/Fixed width combinations against the IR column resolver. No browser, HTML conformance validator or CSS parser ran, so no validity claim is made beyond tag balance, nesting, unique ids, brace balance and forbidden tokens. No blocking defect, no injection found. Findings and dispositions:

- 1 tables in a later section were resolved against the first section's width (a Fixed 600 pt column in an 11 in section overflowed a body capped at the first section's 432 pt): FIXED. Every section is its own container with its own max-width, a section whose page differs gets its own class, print lets the page margin decide; tested with 8 in and 11 in sections. From CSS 2.1 reasoning, not a browser.
- 2 duplicate ids and unreachable heading links: FIXED. The first anchor in document order keeps its id, repeats are suffixed `~2`, `~3` (the name encoding never produces `~`), `#h-<digits>` reaches the body heading, any other fragment maps to the anchor id.
- 3 REQ-098 meta order wording: FIXED (charset first, then the policy), asserted by a test.
- 4 allocation wording overstated: REWORDED (the returned string and body buffer never pass the cap; the transient peak can be a small multiple). Copies not reduced.
- 5 mutation survivors (supplementary-plane noncharacters, image room check before encoding, CMYK magenta and yellow): tests added; the room check now has its own error message, and that message is the only evidence it ran first.
- 6 the fuzz oracle passed five broken renderers: FIXED. An attribute-aware checker (own module in xtask) and a generator with hostile roles, links, anchors and both image types; each of the five mutations now fails `cargo xtask fuzz` at the first iterations.
- Open: no browser rendering of the output; footnotes, rowspan, italic, nested lists and list continuation are not in the IR so not rendered; the old engine's Masthead, Note, Spacer, Footer, Timeline and row-kind classes need IR or adapter work; images are embedded as-is so large images make large files.

## Review 12: formatting core and table row roles (commit 5ffbeadb7)

Independent reviewer on exports of the commit and of dc83792d6; own justification fuzz (399 seeds, about 3000 lines), own row-split geometry cases, schema-order script for DOCX, pdffonts/pdftotext/pdftoppm, python-docx and LibreOffice, and 16 mutants. No high-severity defect. The seven pinned no-feature digests were reproduced on dc83792d6 (so taken before the change); every justified line ended on the right margin.

- 1 HTML applied paragraph settings (indent, leading, space before) to inline runs: FIXED in cb17b62f5. Paragraph declarations are a separate `p.r-<role>` rule; REQ-124 extended across layout, DOCX and HTML.
- 2 `theme_features` skipped list items, so italic, font and paragraph-format notes were dropped for list text: FIXED. It walks list items and slots.
- 3 empty `/Artifact BMC EMC` pairs for invisible cells: FIXED. Nothing is wrapped for a rectangle that draws nothing; tagging still creates the cell element (test counts 24 cells).
- 4 rule-room check applied to PDF only: FIXED. Applied to DOCX and HTML through `check_target_themed`; the DOCX double-border mapping is documented in REQ-121.
- 5 HTML row-style specificity beat cell roles: FIXED. Row styles use `:where(tr.rr-*) td`.
- 6 REQ-115 over-claimed bounds: FIXED. Upper bounds added (720 pt on spaces, gaps and text sizes; chrome rule weights above 0 up to 72 pt) and the requirement reworded.
- 7 tool-typeset adapter failed validation for a subtotal or total cell spanning the rule column: FIXED. The cell is split at the rule column with one note per table (REQ-125).
- 8 two surviving mutants (`any` for `all` in the split-row top rule; `width < 0` for `width <= 0` in cell indent): FIXED with tests; both now killed.
- Open: Word, PDF/A and PDF/UA validators not available; XLSX and CSV bytes not pinned.

## Review 13: page chrome, cover, blanks and DOCX images (commit cb17b62f5)

Independent reviewer on an export of the commit; own DOCX image oracle (python-docx 1.2, LibreOffice), about 9000 truncated or mutated PNG and JPEG headers (no panic), rasterised blank-width measurement, 15 mutants. No blocker.

- 1 a cover section after a section with a first-page header showed that header in DOCX (a section with titlePg and no `first` reference inherits the previous one): FIXED. A section with `different_first_page` always writes a first-header part, empty when it has none (a document with no headers or footers at all still writes nothing); test with two sections. The page-chrome DOCX pin was re-pinned once (introduced in cb17b62f5, no consumer); REQ-112 pins unchanged.
- 2 LibreOffice draws long blanks short (457.5 pt at 468 pt, about total/64): REQ-130 reworded; Word unverified.
- 3 image dedup by length instead of SHA-256 survived: test with two equal-length different files added.
- 4 decorative image with alt text kept `descr` (mutant survived): test pins an empty `descr`.
- 5 DOCX and HTML write slots that wrap or overlap where layout refuses: DOCUMENTED in REQ-126 (only layout can measure text).
- 6 NUMPAGES counts the cover, so cover plus restarted numbering reads "Page 1 of 4": DOCUMENTED in REQ-127; SECTIONPAGES is an open item.
- 7 cover break is a `w:br` paragraph; Word may leave an empty line on the next page: DOCUMENTED (REQ-130); `pageBreakBefore` would change pinned bytes, so deferred.
- 8 newline, tab and CR in alt text were written raw in an attribute: FIXED (`escape_attr_into`, also used for relationship targets and role style names).
- Open: Word not available; compat adapter split read but its tests need the sibling crate; no browser check of HTML.

## Review 14: paragraph boxes and per-side margins (commit ceb762c43)

Independent reviewer on an export of the commit; full workspace tests, hostile margins (negative, i64 extremes, text area below minimum), 3000 boxed paragraphs, a 4000-word boxed paragraph, a keep_lines box taller than a page, and 15 of 25 planned mutants. No blocker; no panic, overflow or pin change.

- 1 a boxed paragraph whose line fits unboxed failed with `Unsupported("content taller than the page body")` when the box padding made it too tall: FIXED. `Invalid("a paragraph box with its padding is taller than the page body")`; test added.
- 2 widow/orphan control in a merged box acted on the whole box: FIXED. `Blk::spans` records each paragraph's minimums; a cut inside a paragraph leaves that paragraph's own minimums on both sides.
- 3 three surviving mutants (tail widow rule, keep-with-next in the merge, `vpad` with one inset): FIXED with `crates/layout/tests/boxes_pagination.rs` (7 tests); each mutant now fails a test.
- 4 HTML collapses margins inside a box (larger value) where layout adds them: DOCUMENTED in REQ-138.
- Not run: mutants M16 to M25 (CSS order, `also` dropped, `prev.after` kept and similar); result of M15 not recorded. Mixed margin and no-margin sections and landscape were covered only by the binder test.
- Open: Word, PDF/A and PDF/UA validators not available.

## Review 15: XLSX print setup, date cells, formula functions (commit 7487b2405)

Independent reviewer on an export of the commit; full workspace tests, schema-order and defined-name inspection of the written XML, date serial and rejection cases, hostile print-setup bounds, a byte comparison of an XLSX with none of the new features against 9ad8e95f5 (identical), and 27 mutants (24 killed, 2 survived, 8 not counted for harness errors). No blocker; no panic, overflow or pin change.

- 1 `print.paper` silently dropped when `landscape_fit_width` is set: FIXED. `paperSize` is written on the landscape `pageSetup`; REQ-150 reworded; test added.
- 2 two surviving mutants (top plus bottom margin bound; `fit` with `landscape_fit_width`): FIXED with tests; both now killed.
- 3 the 255 formula-string cap counted Unicode scalars, Excel counts UTF-16 units: FIXED (`len_utf16`); REQ-149 reworded; test with astral characters.
- 4 a date in a role with its own number format takes that format: DOCUMENTED (REQ-151), no validation added.
- 5 dates align left as text in flow targets and right in XLSX: DOCUMENTED (REQ-152).
- Note: the reviewer ran Python in isolated mode, which hides the user-site openpyxl, so it read the XML directly; the openpyxl read-back (paper size, print area, dates, formulas) was run by the build agent and re-run after the fixes.
- Open: Excel and LibreOffice not available here; schema order was checked against ECMA-376 and by test only. No XLSX or CSV bytes pinned in `baseline.rs`.

## Review 16: formula verifier (commit cd96bdecb)

Independent reviewer on an export of the commit; about 150 formulas checked against documented Excel behaviour, cycle, range, chain and budget probes through the public API, whitelist coupling in both directions, a fuzz and rules check, and 32 mutants (28 killed, 1 killed by hang, 4 survived, all four now covered). No panic, no overflow, no rule broken, no pin change.

- 1 Excel-written caches (0.30000000000000004 for 0.1+0.2, 3.3000000000000003 for 1.1*3) were flagged as wrong: FIXED. A decimal cache with more than 15 significant digits is compared at 15 digits; `Mismatch::comparison` says which rule applied; REQ-159/160 reworded.
- 2 `Num::div` returned 1 for 1E38/1.2E38 when both mantissas were near the type's limit: FIXED by thinning both operands (flagged inexact); cross-check test added.
- 3 the work budget did not charge by text length (300 COUNTIF formulas over 32,000-character text cells ran over three minutes): FIXED. Cell reads, range clones, COUNTIF text comparison and text results are charged per 64 bytes; text coercion refuses early.
- 4 numeric text: spaces only are trimmed; "5%" and "1,000" stay `#VALUE!` (DOCUMENTED); underflow and hard-error policy written into REQ-159.
- 5 `max_depth` clamped to 512 in the parser; stack figures documented on `CalcLimits`; duplicate sheet names resolve to the first sheet (DOCUMENTED).
- 6 four surviving mutants (reversed column range, per-cell charge, left-error-first, Date cache) now killed by tests; the concat-cap test is bounded.
- 7 the 820,000-mutant fuzz figure was not reproducible: replaced by a rerun (123,000 mutants of 41 seeds, seed 3, no panic).
- Open: Excel unavailable; `"a"+1/0` reports the left error first (unconfirmed against Excel); a 16 or 17 digit cache that differs only past the 15th digit is accepted.

## Review 17: facade (commit 9a03802bc)

Independent reviewer on an export of the commit; `cargo test -p tool-folio`, clippy, xtask all, an offline consumer build against a vendored copy, probes with empty, ragged, duplicate-name, oversized and tiny-limit inputs (typed errors, no panic), and 29 mutants (15 killed, 14 survived, each a test gap). No blocker; backends and baseline pins untouched.

- 1 REQ-166 was proved only for default options and default-theme PDF and HTML notes: FIXED. The facade is compared with the direct backend call (bytes and notes) for non-default limits, all three `FontChoice` values, `PdfOptions`, a `StyleMap`, `csv_sheet: 1` and an alternative theme (`Theme::formal()` alone does not change DOCX bytes, so the old theme check was vacuous); each option is asserted to change the bytes. Notes are compared for all five targets; a flow document in PDF never degrades, so its notes are empty by the capability matrix.
- 2 `Options.limits` overriding `pdf.limits` was untested: FIXED (tiny `pdf.limits` alone is Ok; tiny `Options.limits` gives `Fonts(Limit)` for Tinos and `Backend{Pdf, Limit}` for Std14).
- 3 limit pass-through to fonts, DOCX, XLSX and CSV: FIXED (an 8-byte limit gives `Backend{target, Limit}` for each target).
- 4 `Error::Fonts` was never constructed in a test: FIXED, with Display and `source()` checks.
- 5 CONSUMING.md "Last promoted" was stale after batch 3: FIXED (batch 3, `3d4be79f26`, 2026-12-14; the facade waits for batch 4; calc is supported since batch 3).
- 6 recipe lock count (16 `tool-folio*` crates plus the consumer) and the proof wording: FIXED; the git clone and checkout steps were not run against any canonical pin, and the text says so.
- 7 `Error`, `BodyKind` and `FontChoice` are now `#[non_exhaustive]` (matches need a wildcard arm); `Options` is to be built with `..Options::default()`; the `lib.rs` doctest is compile-checked; the `tinos` re-export is kept and documented; the builder agent added re-exports (`FieldKind`, `BreakKind`, `Image`, `ImageFormat`, `Margins`, `RuleWeight`, `Slots`, `PrintSetup`, `Ink`, `CellStyle`) so a TOC or break can be built from the one dependency.
- 8 REQ-165 claimed "no clock, environment or unordered collection": REWORDED to what is proved (repeated renders of the same call give equal artifacts); the absence of those reads is not proved.
- Open: the git checkout steps of the recipe wait for a canonical commit with the facade; "offline" rests on cargo's flag; no hostile deeply nested flow document was tried at the facade; Word unavailable.

## Review 18: custody series, integrated on the facade (commit c71700743)

Independent reviewer on an export of the commit; full workspace tests, clippy, xtask all, hostile PDF inputs (truncation at every offset, about 4,200 single-byte substitutions, circular /Kids, duplicate pages, wrong /Count, huge object numbers, /Length lies, deep outlines, merges of 1,000 to 9,990 parts, a 207 MB object-bomb file, chained merges), DOCX and PDF read-back with poppler, Ghostscript and python-docx, and 40 mutants (24 killed, 1 ill-formed, 5 test gaps, 4 reachable only with a forged file, 1 near-equivalent, 5 more gaps listed below). No panic, hang or pin change.

- 1 merge had no aggregate size bound (the bomb file reached about 700 MB before refusal): FIXED. `check_parts` refuses when the parts together exceed `max_file_bytes`, before parsing (`Limit("input PDF size")`).
- 2 forged-file gaps: FIXED. Negative `ParentTreeNextKey`, a parent-tree key at or past the next key, unsorted parent-tree keys, a first-page box that is not `[0 0 w h]` of numbers (a Ref would have dangled in the outline destination), unsorted or out-of-range page-label keys and a bad `/St`, `/Count` on every page-tree node, and duplicate pages are each refused; each has a forged test (a real PDF patched at equal length with the trailer `/ID` recomputed).
- 3 the trailer `/ID` is an unkeyed SHA-256 of the body: DOCUMENTED. It detects accidental damage only and is not authentication; the structural parse is the gate (REQ-180, doc comments, CONSUMING.md).
- 4 an empty section that restarts page numbers started a new part but not new labels ("Page 3 of 2"): FIXED with `Section::starts_part()`; test A (2 pages), empty restarting B, C (2 pages) reads Page 1 of 4 to Page 4 of 4.
- 5 DOCX `SECTIONPAGES` counts per Word section: a DOCX loss note is added when a part total is used and a part spans several sections. HTML dropped `PageRef` and left "Tab 3 page " with trailing space: trailing whitespace before the dropped reference is trimmed. DOCX cached values stay "1" until Word updates fields: DOCUMENTED.
- 6 `EdgeSide::Outer` takes recto or verso from the page index inside the part's own file, so after a merge a part that follows an odd-length part gets the wrong side: DOCUMENTED (pad each part to an even page count before merging when Outer is used); no layout option, because a starting-page field would break `EdgeBand` literals. Merge chain depth: 255 merges, the 256th gives `Limit("outline depth")`.
- 7 test gaps: label offsets across a merge, the output-size boundary, the four DOCX header/footer slots for `updateFields`, page-tree grouping above 8,191 pages (8,200 parts, then merged again), part title and part count limits, and a vacuous band assertion in `tests/facade.rs` (now the exact fill operands).
- TRACE rows for REQ-179 and REQ-181 said pypdf 6.13: reworded (custody ran pypdf; project-source confirmed with poppler and Ghostscript).
- Answers to custody: the page reference shows the page label (keep; plain text in PDF, a possible link later); per-section DOCX counting accepted with the loss note; the band stays at the trim edge (no bleed); no font de-duplication yet; keep the `partN:` prefix and the `/XYZ 0 top` bookmark target.
- Open: Word, PDF/A and PDF/UA validators and pypdf are not available here; termination under a truly oscillating layout rests on the 8-pass cap (no oscillating document could be built); the new tests were not mutation-tested after the fixes; Outer parity after a merge needs a layout option later.

## Review 19: determinism and golden gates (commit d4978c3fd)

Independent reviewer on an export of the commit; table and dump tampering (every change failed with a clear message), five injected nondeterminism bugs in the facade, host variation (timezone, locale, working directory, CPU pinning, thread count, empty environment), full gates in debug and release, and 20 mutants of the gate code (14 killed, 4 survived, 2 probes). No high finding.

- 1 `run()` in both gates had no test, so dropping the repeat check, ignoring the table comparison, always taking the `--bless` branch and skipping the golden comparison survived: FIXED. `run_with` takes an injectable sample source; tests cover a matching, corrupted, missing and malformed table, a flaky source, `--print` writing nothing, a plain golden run creating nothing and `--bless` writing. The four named mutants were not re-run after the fix.
- 2 no test compared the committed goldens with a fresh render: FIXED (`the_committed_goldens_match_a_fresh_render`; the REQ-189 trace row cites it).
- 3 `cargo xtask all` checks debug only: DOCUMENTED, with a printed note and a runbook (`cargo run --release -p tool-folio-xtask -- all` plus `cargo test --workspace --release`); a release-only change to XLSX bytes passed in debug and failed in release.
- 4 the corpus covered default options only: FIXED with a second tier (REQ-190): PDF/A-2b, PDF/A-3b with PDF/UA, standard-14 fonts, tagging and compression off with metadata, the formal theme, DOCX and XLSX store and fast levels, XLSX styles and print setup, CSV bom, neutralise off and sheet 1, a JPEG, a PDF/A plus PDF/UA merge, and more block and inline kinds. The table grew from 12 to 26 rows; goldens from 7 to 10. The 12 old rows are unchanged. Still not covered (README): `EdgeSide::Right`, `Std14WithTinos`, other missing-glyph policies, XLSX conditional formats, validation and names, non-Latin text, other themes, 32-bit and big-endian hosts.
- 5 `--print` ignored a failed repeat check: FIXED (it refuses). 6 `--bless` and `--print` with `all`: FIXED (rejected). 7 golden files keyed by name only: FIXED (relative path). 8 a flaky PDF part surfaced as a merge parse error: FIXED (parts are rendered twice before merging; message says "two renders differ").
- 9 layout goldens use standard-14 fonts, pinned PDFs use Tinos: DOCUMENTED. 10 HAZARDS H-03 read as if the cross-host check existed: REWORDED. 11 the table did not record the toolchain: FIXED (comment line: rustc 1.95.0, x86_64-unknown-linux-gnu, stable, 64-bit little-endian; the second-host recipe says to record `rustc -vV` and the triple).
- Open: REQ-003's two-host claim is still unverified (no second host); no PDF validator; the pins prove consistency, not correctness (a wrong but stable output would be pinned).

## Re-baseline 2026-12-21: PDF page-reference links (REQ-194, 195)

Operator approved the re-baseline in session on 2026-12-21. A resolved `Inline::PageRef` now carries a named GoTo link to its anchor, so any document with a PageRef writes a link annotation. Changed pins: `determinism.tsv` rows `flow-binder pdf` (43940 to 44627 bytes) and `merge-pdf pdf-merge` (251383 to 252141 bytes); golden `corpus/flow-binder.layout.txt` (two label lines change role from Paragraph to Link, two `link ... named` lines added; coordinates, widths and page breaks identical). The other 24 rows and all other goldens are unchanged. The new rows were produced by `cargo xtask determinism --print` and `cargo xtask golden --bless` and checked by diff against the old table (exactly two rows). Not independently reviewed yet; it goes into the next review with the XLSX recalculate and hidden-sheet commit. Open: no PDF/A or PDF/UA validator, and no viewer was used to follow a click; the structures were read with poppler and Ghostscript.

## Review 20: XLSX recalculate and hidden sheets, PDF page-reference links, accounting fixes (commits 03c68b32b, 32c2b0a4d, 43b8e606c)

Independent reviewer on an export of 43b8e606c: pristine gates (906 tests, clippy, xtask all, fmt), hostile anchor names (parentheses, backslash, non-ASCII, space, NUL, `))((`, 3000 characters) in plain, PDF/A-2b and PDF/UA output and across a four-part merge with shared names, header and footer PageRefs, XLSX with hidden sheets, odd sheet names, defined names and print areas read back with openpyxl, `ColWidth::percent` at every boundary, 23 mutants. No High finding; 21 mutants killed.

- 1 `ColWidth::percent` rounding direction unpinned (`round` to `floor` survived): FIXED (`percent_rounds_half_away_from_zero_to_the_hundredth`).
- 2 escaping of `\`, `(`, `)` in the link `/D` string and in the merge rename unpinned (dropping the backslash escape survived): FIXED (two tests asserting the raw bytes, plain and PDF/A-2b with UA, single part and merge).
- 3 `ColWidth::percent(100.004)` is refused as over 100: LEFT, matches REQ-197.
- 4 REQ-198 said space-only while the code refuses any whitespace: REWORDED, with tab and no-break-space tests.
- 5 REQ-195 covered the merge for PDF/A-2b only: an A-3b merge case added; the writer offers no PDF/A-1b.
- 6 a PageRef to an anchor inside the header or footer is an unknown anchor, and a PageRef cannot target another merged part: DOCUMENTED in CONSUMING.md (the first was observed by the reviewer and not tested by the fix).
- Open: no Word, LibreOffice (installed but cannot load any xlsx here), PDF/A or PDF/UA validator; no viewer was used to follow a link; the reader fuzz is stopped by the trailer checksum, so forged files with a recomputed `/ID` were not tried on the link paths; release profile and second host not run by the reviewer.

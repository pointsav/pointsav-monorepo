# tool-flatfile-core

The zero-dependency bottom of the flat-file tools. It holds what every flat-file tool needs and nothing else: the error type, a strict CSV reader and writer, spans and edits, the file tree with its confinement checks, the walk, a std-only SHA-256, and the size cap and UTF-8 check that decoder entry points share.

Moved without a byte changed out of `tool-precedent-core` (`error`, `csv`, `span`, `tree`, `walk`) and `tool-precedent-code` (`sha256`). `tool-precedent-core` re-exports the moved modules, so every existing path keeps working. Only `fuzz.rs` is new: the generic part of core's fuzz module (`MAX_INPUT_BYTES`, `text`, `text_capped`, `csv`).

Status: the move was the first change; the second brought the crate to the Foundry Rust Profile (lint table, clippy pedantic with no unwrap, expect, panic or indexing outside tests, all four NIST SHA-256 vectors). The behaviour is unchanged: the golden CLI baseline and every test are identical.

Change after the 2026-12-22 audit: `Root::write_atomic` now uses the same writer as `csv::write_file_atomic`. A rewrite keeps the file's permissions (before, a mode 600 file came back as 664) and the new content is synced to disk before the rename. The stamp check is a guard against a changed read, not a lock.

No dependencies. Apache-2.0.

## Fuzzing

`fuzz/` is a standalone `cargo-fuzz` crate with its own `[workspace]`, so it is not part of the root workspace. It needs a nightly toolchain and `cargo install cargo-fuzz`. Run it from this folder:

```
cd fuzz
cargo +nightly fuzz run csv_reader -- -max_total_time=120 -max_len=4096
```

Targets: `csv_reader` (the strict CSV parse on any bytes), `text_cap` (the size cap and UTF-8 check with a derived cap), `sha256` (checked against a separate plain SHA-256 written in the target), `span_edit` (span validation, `apply_edit`, `remap_span` with values near `usize::MAX`), `tree_resolve` (`Root::resolve` on random relative paths in a temporary tree with symlinks inside, outside and dangling; the resolved path must stay inside the root).

What was run (2026-12-23): each target once for 120 seconds, on the nightly toolchain, with no crash. That is a smoke test. It does not prove the absence of faults. No long run, no sanitizer other than the libFuzzer default (AddressSanitizer), and no corpus kept between runs. `tree_resolve` leaves one folder `flatfile-fuzz-resolve-<pid>` in the temporary directory per process.

# tool-flatfile-core

The zero-dependency bottom of the flat-file tools. It holds what every flat-file tool needs and nothing else: the error type, a strict CSV reader and writer, spans and edits, the file tree with its confinement checks, the walk, a std-only SHA-256, and the size cap and UTF-8 check that decoder entry points share.

Moved without a byte changed out of `tool-precedent-core` (`error`, `csv`, `span`, `tree`, `walk`) and `tool-precedent-code` (`sha256`). `tool-precedent-core` re-exports the moved modules, so every existing path keeps working. Only `fuzz.rs` is new: the generic part of core's fuzz module (`MAX_INPUT_BYTES`, `text`, `text_capped`, `csv`).

Status: the move was the first change; the second brought the crate to the Foundry Rust Profile (lint table, clippy pedantic with no unwrap, expect, panic or indexing outside tests, all four NIST SHA-256 vectors). The behaviour is unchanged: the golden CLI baseline and every test are identical.

No dependencies. Apache-2.0.

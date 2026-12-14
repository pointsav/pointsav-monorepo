# Provenance of the vendored Tinos faces

Source repository: github.com/google/fonts
Commit: 46d8a043641ec6f446cddf39749c0b8d0dc71467
Path: apache/tinos
Version: 1.23 (name table, version string "Version 1.23")
Designer: Steve Matteson
Copyright (font name table): "Digitized data copyright (c) 2010-2012 Google Corporation."
Licence: Apache License, Version 2.0 (text in `fonts/LICENSE-Apache-2.0.txt`)
Embedding permission: OS/2 `fsType` 0 (installable embedding) in all four faces
Design: 2048 units per em, 2573 glyphs, 2303 mapped characters in each face

## Files and SHA-256

| File | SHA-256 |
|---|---|
| fonts/Tinos-Regular.ttf | 1061395ac6775f3cea27dc9ef3d7a3b9cc34c2b4a2d97aa649411294d5165990 |
| fonts/Tinos-Bold.ttf | 6a0afe87068ba5ddeb6a9bb7b9d0dc41666966c044767df69de3efb7e33f5af8 |
| fonts/Tinos-Italic.ttf | 751c979043c9641dad389ab9c680c2c9ffb0a0c7352153f48b9ebd958e8963d8 |
| fonts/Tinos-BoldItalic.ttf | 52c4d87a988eb1f1c25e1fcb97970d456a2fb252e0fa2116e2b4bb33e7824bda |
| fonts/LICENSE-Apache-2.0.txt (downloaded `LICENSE.txt`) | cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30 |
| METADATA.pb (upstream, not copied; recorded for provenance) | 7775f23a70886b39c015db7f08f19f0a2f67b0c2d0872b18180b57a8040ddfc4 |

## How verified

1. The files were fetched from the pinned commit by the maintainer session and
   copied here unchanged; each SHA-256 was recomputed with `sha256sum` on copy
   and equals the table above.
2. fontTools (python3 -I) re-read the four faces: units per em, glyph count,
   mapped characters, `fsType` and the version and copyright strings agree
   with the facts above.
3. `crates/fonts-tinos/tests/data.rs` pins the same hashes against the embedded
   bytes with the workspace's own SHA-256 (`tool-folio-codec`).
4. Cross-check (one time, not in tests): the advance widths of Tinos Regular
   and Bold for U+0020 to U+007E and U+00A0 to U+00FF equal those of
   Liberation Serif Regular and Bold on the build host. No Times New Roman
   file was available, so equality with Times New Roman itself is a design
   claim of the Tinos project, not something checked here.

## Licence finding

google/fonts moved Tinos to the SIL Open Font Licence on 2026-04-29, and
v1.340 is OFL. This crate deliberately pins the earlier Apache-2.0 v1.23 by
operator decision of 2026-12-01. The advance widths of Regular agree with
v1.340 on every shared character (finding reported to this task; not
re-measured here, as v1.340 is not vendored).

## NOTICE

The font files in `fonts/` are Tinos, version 1.23, designed by Steve
Matteson. Digitized data copyright (c) 2010-2012 Google Corporation. They are
licensed under the Apache License, Version 2.0, a copy of which is in
`fonts/LICENSE-Apache-2.0.txt`, and are redistributed here unmodified. Tinos is
used as a metric-compatible stand-in for Times New Roman; it is not Times New
Roman and no claim of identity with it is made.
